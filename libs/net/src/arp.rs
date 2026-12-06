//! ARP packets and a bounded neighbour cache.
//!
//! Limits (all explicit): 8 entries; a resolved entry lives [`TTL_MS`]; an unresolved one sends
//! at most [`MAX_REQUESTS`] requests [`RETRY_MS`] apart and is then remembered as failed for
//! [`FAIL_MS`], so a dead address is not asked about in a loop; when the cache is full the
//! resolved entry closest to expiry is evicted, and if every slot holds an unresolved entry new
//! lookups fail with `CacheFull`. Entries are created only for addresses we want to talk to or
//! that ask us a question, never from unsolicited replies, so a flood of forged ARP traffic cannot
//! displace the gateway entry for long.
use crate::{Error, Ipv4, Mac};

pub const PACKET_LEN: usize = 28;
pub const OP_REQUEST: u16 = 1;
pub const OP_REPLY: u16 = 2;
pub const CACHE_SIZE: usize = 8;
pub const TTL_MS: u64 = 60_000;
pub const RETRY_MS: u64 = 500;
pub const MAX_REQUESTS: u8 = 3;
pub const FAIL_MS: u64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet {
    pub op: u16,
    pub sha: Mac,
    pub spa: Ipv4,
    pub tha: Mac,
    pub tpa: Ipv4,
}

/// Parses an Ethernet/IPv4 ARP packet (extra trailing bytes, i.e. Ethernet padding, are ignored).
/// Hardware type must be 1, protocol type 0x0800, sizes 6 and 4, operation 1 or 2; the sender
/// hardware address must not be a group address and the sender protocol address must not be
/// multicast or broadcast.
pub fn parse(p: &[u8]) -> Result<Packet, Error> {
    if p.len() < PACKET_LEN {
        return Err(Error::Truncated);
    }
    if p[0..2] != [0, 1] || p[2..4] != [8, 0] || p[4] != 6 || p[5] != 4 {
        return Err(Error::Unsupported);
    }
    let op = u16::from_be_bytes([p[6], p[7]]);
    if op != OP_REQUEST && op != OP_REPLY {
        return Err(Error::Unsupported);
    }
    let pk = Packet {
        op,
        sha: [p[8], p[9], p[10], p[11], p[12], p[13]],
        spa: [p[14], p[15], p[16], p[17]],
        tha: [p[18], p[19], p[20], p[21], p[22], p[23]],
        tpa: [p[24], p[25], p[26], p[27]],
    };
    if pk.sha[0] & 1 != 0 || crate::ipv4::is_multicast(pk.spa) || pk.spa == crate::IP_BROADCAST {
        return Err(Error::BadAddress);
    }
    Ok(pk)
}

pub fn emit(buf: &mut [u8], p: &Packet) -> Result<usize, Error> {
    let b = buf.get_mut(..PACKET_LEN).ok_or(Error::NoSpace)?;
    b[0..8].copy_from_slice(&[0, 1, 8, 0, 6, 4, (p.op >> 8) as u8, p.op as u8]);
    b[8..14].copy_from_slice(&p.sha);
    b[14..18].copy_from_slice(&p.spa);
    b[18..24].copy_from_slice(&p.tha);
    b[24..28].copy_from_slice(&p.tpa);
    Ok(PACKET_LEN)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Free,
    Incomplete { requests: u8, next_at: u64 },
    Resolved { mac: Mac, expires: u64 },
    Failed { until: u64 },
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    ip: Ipv4,
    slot: Slot,
}

/// Result of [`Cache::lookup`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup {
    Hit(Mac),
    /// A request is (or will be) outstanding; call again later.
    Pending,
    /// Resolution failed recently.
    Failed,
}

/// What [`Cache::poll`] wants done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Broadcast an ARP request for this address.
    Request(Ipv4),
    /// This address did not answer after [`MAX_REQUESTS`] requests.
    GaveUp(Ipv4),
}

pub struct Cache {
    e: [Entry; CACHE_SIZE],
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}

impl Cache {
    pub const fn new() -> Self {
        Cache {
            e: [Entry {
                ip: [0; 4],
                slot: Slot::Free,
            }; CACHE_SIZE],
        }
    }

    fn expire(&mut self, now: u64) {
        for e in &mut self.e {
            match e.slot {
                Slot::Resolved { expires, .. } if expires <= now => e.slot = Slot::Free,
                Slot::Failed { until } if until <= now => e.slot = Slot::Free,
                _ => {}
            }
        }
    }

    fn find(&self, ip: Ipv4) -> Option<usize> {
        self.e
            .iter()
            .position(|e| e.slot != Slot::Free && e.ip == ip)
    }

    /// A free slot, or the resolved entry closest to expiry. Never an unresolved one.
    fn victim(&self) -> Option<usize> {
        if let Some(i) = self.e.iter().position(|e| e.slot == Slot::Free) {
            return Some(i);
        }
        self.e
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e.slot {
                Slot::Resolved { expires, .. } => Some((expires, i)),
                Slot::Failed { until } => Some((until, i)),
                _ => None,
            })
            .min()
            .map(|(_, i)| i)
    }

    pub fn lookup(&mut self, ip: Ipv4, now: u64) -> Result<Lookup, Error> {
        self.expire(now);
        if let Some(i) = self.find(ip) {
            return Ok(match self.e[i].slot {
                Slot::Resolved { mac, .. } => Lookup::Hit(mac),
                Slot::Failed { .. } => Lookup::Failed,
                _ => Lookup::Pending,
            });
        }
        let i = self.victim().ok_or(Error::CacheFull)?;
        self.e[i] = Entry {
            ip,
            slot: Slot::Incomplete {
                requests: 0,
                next_at: now,
            },
        };
        Ok(Lookup::Pending)
    }

    /// Records a mapping learned from a reply to our request, or from a peer that asked about us
    /// (`create`). Without `create` only an existing entry is refreshed.
    pub fn learn(&mut self, ip: Ipv4, mac: Mac, now: u64, create: bool) {
        self.expire(now);
        let slot = Slot::Resolved {
            mac,
            expires: now + TTL_MS,
        };
        if let Some(i) = self.find(ip) {
            self.e[i].slot = slot;
        } else if create && let Some(i) = self.victim() {
            self.e[i] = Entry { ip, slot };
        }
    }

    /// Next ARP work item, if any. Call repeatedly until it returns `None`.
    pub fn poll(&mut self, now: u64) -> Option<Due> {
        self.expire(now);
        for e in &mut self.e {
            if let Slot::Incomplete { requests, next_at } = e.slot
                && next_at <= now
            {
                if requests >= MAX_REQUESTS {
                    e.slot = Slot::Failed {
                        until: now + FAIL_MS,
                    };
                    return Some(Due::GaveUp(e.ip));
                }
                e.slot = Slot::Incomplete {
                    requests: requests + 1,
                    next_at: now + RETRY_MS,
                };
                return Some(Due::Request(e.ip));
            }
        }
        None
    }

    /// Forgets everything (the interface address changed).
    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// Number of non-free entries (for tests and diagnostics).
    pub fn len(&self) -> usize {
        self.e.iter().filter(|e| e.slot != Slot::Free).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
