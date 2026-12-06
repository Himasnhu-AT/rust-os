#![allow(dead_code, clippy::too_many_arguments)]
//! Builders for the packets a peer would send, used by the integration tests. They are written
//! against the RFCs byte by byte (not with the crate's parsers) where that matters for strictness.
pub mod slirp;
pub mod world;
use net::{Ipv4, Mac, checksum, eth, ipv4, udp};

pub const US: Mac = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
pub const GW_MAC: Mac = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x02];
pub const SRV_MAC: Mac = GW_MAC;
pub const GW: Ipv4 = [10, 0, 2, 2];
pub const DNS: Ipv4 = [10, 0, 2, 3];
pub const IP: Ipv4 = [10, 0, 2, 15];
pub const MASK: Ipv4 = [255, 255, 255, 0];

pub fn eth_frame(dst: Mac, src: Mac, ty: u16, payload: &[u8]) -> Vec<u8> {
    let mut f = vec![0; 14];
    eth::emit(
        &mut f,
        &eth::Header {
            dst,
            src,
            ethertype: ty,
        },
    )
    .unwrap();
    f.extend_from_slice(payload);
    f
}

pub fn ip_packet(src: Ipv4, dst: Ipv4, proto: u8, ttl: u8, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0; 20];
    ipv4::emit(
        &mut p,
        &ipv4::Header {
            src,
            dst,
            proto,
            ttl,
            id: 7,
        },
        payload.len(),
    )
    .unwrap();
    p.extend_from_slice(payload);
    p
}

/// Recomputes the IPv4 header checksum after a test edited the header.
pub fn fix_ip_checksum(p: &mut [u8]) {
    p[10] = 0;
    p[11] = 0;
    let c = checksum::checksum(&p[..20]);
    p[10..12].copy_from_slice(&c.to_be_bytes());
}

pub fn udp_datagram(src: Ipv4, dst: Ipv4, sp: u16, dp: u16, data: &[u8]) -> Vec<u8> {
    let mut b = vec![0; 8 + data.len()];
    udp::emit(
        &mut b,
        src,
        dst,
        &udp::Header {
            src_port: sp,
            dst_port: dp,
        },
        data,
    )
    .unwrap();
    b
}

pub fn udp_frame(
    dmac: Mac,
    smac: Mac,
    src: Ipv4,
    dst: Ipv4,
    sp: u16,
    dp: u16,
    data: &[u8],
) -> Vec<u8> {
    let u = udp_datagram(src, dst, sp, dp, data);
    eth_frame(
        dmac,
        smac,
        eth::ETHERTYPE_IPV4,
        &ip_packet(src, dst, ipv4::PROTO_UDP, 64, &u),
    )
}

pub fn arp_frame(op: u16, sha: Mac, spa: Ipv4, tha: Mac, tpa: Ipv4) -> Vec<u8> {
    let mut b = vec![0; 28];
    net::arp::emit(
        &mut b,
        &net::arp::Packet {
            op,
            sha,
            spa,
            tha,
            tpa,
        },
    )
    .unwrap();
    let dst = if op == 1 { net::MAC_BROADCAST } else { tha };
    eth_frame(dst, sha, eth::ETHERTYPE_ARP, &b)
}

pub fn icmp_echo_frame(
    dmac: Mac,
    smac: Mac,
    src: Ipv4,
    dst: Ipv4,
    reply: bool,
    id: u16,
    seq: u16,
    data: &[u8],
) -> Vec<u8> {
    let mut m = vec![0; 8 + data.len()];
    net::icmp::emit(
        &mut m,
        &net::icmp::Echo {
            reply,
            id,
            seq,
            data,
        },
    )
    .unwrap();
    eth_frame(
        dmac,
        smac,
        eth::ETHERTYPE_IPV4,
        &ip_packet(src, dst, ipv4::PROTO_ICMP, 64, &m),
    )
}

/// A DHCP server reply built byte by byte, laid out like QEMU slirp's (options, END, zero padding).
pub struct Reply {
    pub ty: u8,
    pub xid: u32,
    pub yiaddr: Ipv4,
    pub chaddr: Mac,
    pub opts: Vec<(u8, Vec<u8>)>,
    pub pad: usize,
}

impl Reply {
    pub fn offer(xid: u32) -> Self {
        Self::full(2, xid)
    }
    pub fn ack(xid: u32) -> Self {
        Self::full(5, xid)
    }
    fn full(ty: u8, xid: u32) -> Self {
        Reply {
            ty,
            xid,
            yiaddr: IP,
            chaddr: US,
            opts: vec![
                (53, vec![ty]),
                (54, GW.to_vec()),
                (51, 86400u32.to_be_bytes().to_vec()),
                (1, MASK.to_vec()),
                (3, GW.to_vec()),
                (6, DNS.to_vec()),
            ],
            pad: 20,
        }
    }
    pub fn without(mut self, code: u8) -> Self {
        self.opts.retain(|o| o.0 != code);
        self
    }
    pub fn with(mut self, code: u8, d: &[u8]) -> Self {
        self.opts.push((code, d.to_vec()));
        self
    }
    pub fn set(mut self, code: u8, d: &[u8]) -> Self {
        self.opts.retain(|o| o.0 != code);
        self.opts.push((code, d.to_vec()));
        self
    }
    pub fn bytes(&self) -> Vec<u8> {
        let mut p = vec![0u8; 236];
        p[0] = 2;
        p[1] = 1;
        p[2] = 6;
        p[4..8].copy_from_slice(&self.xid.to_be_bytes());
        p[16..20].copy_from_slice(&self.yiaddr);
        p[28..34].copy_from_slice(&self.chaddr);
        p.extend_from_slice(&[99, 130, 83, 99]);
        for (c, d) in &self.opts {
            p.push(*c);
            p.push(d.len() as u8);
            p.extend_from_slice(d);
        }
        p.push(255);
        p.extend(std::iter::repeat_n(0, self.pad));
        p
    }
    /// As an Ethernet frame the way a server sends it to a client without an address.
    pub fn frame(&self) -> Vec<u8> {
        udp_frame(US, SRV_MAC, GW, self.yiaddr, 67, 68, &self.bytes())
    }
}

/// A DNS response with the given answers (name, type, rdata); question is always `name` A IN.
pub fn dns_response(id: u16, flags: u16, name: &str, answers: &[(&[u8], u16, Vec<u8>)]) -> Vec<u8> {
    let mut m = Vec::new();
    m.extend_from_slice(&id.to_be_bytes());
    m.extend_from_slice(&flags.to_be_bytes());
    m.extend_from_slice(&[0, 1]);
    m.extend_from_slice(&(answers.len() as u16).to_be_bytes());
    m.extend_from_slice(&[0, 0, 0, 0]);
    for l in name.split('.') {
        m.push(l.len() as u8);
        m.extend_from_slice(l.as_bytes());
    }
    m.push(0);
    m.extend_from_slice(&[0, 1, 0, 1]);
    for (n, ty, rd) in answers {
        m.extend_from_slice(n);
        m.extend_from_slice(&ty.to_be_bytes());
        m.extend_from_slice(&[0, 1]);
        m.extend_from_slice(&300u32.to_be_bytes());
        m.extend_from_slice(&(rd.len() as u16).to_be_bytes());
        m.extend_from_slice(rd);
    }
    m
}

/// Pointer to the question name at offset 12.
pub const PTR_Q: &[u8] = &[0xc0, 12];

/// Recomputes the IPv4 and UDP/ICMP checksums of an Ethernet frame when the layout allows it.
pub fn reseal(f: &mut [u8]) {
    if f.len() < 34 || f[12..14] != [8, 0] || f[14] != 0x45 {
        return;
    }
    let total = usize::from(u16::from_be_bytes([f[16], f[17]]));
    if total >= 20 && 14 + total <= f.len() {
        match f[23] {
            17 if total >= 28 => {
                let len = total - 20;
                f[14 + 20 + 4..14 + 20 + 6].copy_from_slice(&(len as u16).to_be_bytes());
                f[14 + 26] = 0;
                f[14 + 27] = 0;
                let src = [f[26], f[27], f[28], f[29]];
                let dst = [f[30], f[31], f[32], f[33]];
                let acc = checksum::pseudo_header(src, dst, 17, len as u16);
                let c = checksum::finish(checksum::add(acc, &f[34..14 + total]));
                f[14 + 26..14 + 28]
                    .copy_from_slice(&(if c == 0 { 0xffff } else { c }).to_be_bytes());
            }
            1 if total >= 28 => {
                f[14 + 22] = 0;
                f[14 + 23] = 0;
                let c = checksum::checksum(&f[34..14 + total]);
                f[14 + 22..14 + 24].copy_from_slice(&c.to_be_bytes());
            }
            _ => {}
        }
    }
    f[24] = 0;
    f[25] = 0;
    let c = checksum::checksum(&f[14..34]);
    f[24..26].copy_from_slice(&c.to_be_bytes());
}
