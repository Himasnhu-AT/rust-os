//! Ethernet II framing.
use crate::{Error, Mac};

pub const HEADER_LEN: usize = 14;
/// Largest frame without VLAN tag or FCS.
pub const MAX_FRAME: usize = 1514;
pub const ETHERTYPE_IPV4: u16 = 0x0800;
pub const ETHERTYPE_ARP: u16 = 0x0806;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub dst: Mac,
    pub src: Mac,
    pub ethertype: u16,
}

pub fn is_multicast(mac: &Mac) -> bool {
    mac[0] & 1 != 0
}

/// Splits a frame. Rejects: shorter than the header, a group (multicast/broadcast) source address,
/// 802.3 length fields (< 0x0600) and VLAN-tagged frames (not supported, not silently stripped).
pub fn parse(frame: &[u8]) -> Result<(Header, &[u8]), Error> {
    if frame.len() < HEADER_LEN {
        return Err(Error::Truncated);
    }
    let dst: Mac = frame[0..6].try_into().map_err(|_| Error::Truncated)?;
    let src: Mac = frame[6..12].try_into().map_err(|_| Error::Truncated)?;
    let ethertype = u16::from_be_bytes([frame[12], frame[13]]);
    if is_multicast(&src) {
        return Err(Error::BadAddress);
    }
    if ethertype < 0x0600 || ethertype == 0x8100 || ethertype == 0x88a8 {
        return Err(Error::Unsupported);
    }
    Ok((
        Header {
            dst,
            src,
            ethertype,
        },
        &frame[HEADER_LEN..],
    ))
}

/// Writes the header at the start of `buf`.
pub fn emit(buf: &mut [u8], h: &Header) -> Result<(), Error> {
    if buf.len() < HEADER_LEN {
        return Err(Error::NoSpace);
    }
    buf[0..6].copy_from_slice(&h.dst);
    buf[6..12].copy_from_slice(&h.src);
    buf[12..14].copy_from_slice(&h.ethertype.to_be_bytes());
    Ok(())
}
