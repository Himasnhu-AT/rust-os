//! ICMP echo (ping). Every other ICMP type is reported as `Unsupported`.
use crate::{Error, checksum};

pub const HEADER_LEN: usize = 8;
const TYPE_ECHO_REPLY: u8 = 0;
const TYPE_ECHO_REQUEST: u8 = 8;
/// Largest echo payload we build (keeps the packet within a 1500-byte MTU with IPv4 + ICMP headers).
pub const MAX_ECHO_DATA: usize = 1472;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Echo<'a> {
    pub reply: bool,
    pub id: u16,
    pub seq: u16,
    pub data: &'a [u8],
}

/// Parses an ICMP message that must be an echo request or reply with code 0 and a valid checksum.
pub fn parse(msg: &[u8]) -> Result<Echo<'_>, Error> {
    if msg.len() < HEADER_LEN {
        return Err(Error::Truncated);
    }
    let reply = match (msg[0], msg[1]) {
        (TYPE_ECHO_REQUEST, 0) => false,
        (TYPE_ECHO_REPLY, 0) => true,
        (TYPE_ECHO_REQUEST | TYPE_ECHO_REPLY, _) => return Err(Error::BadField),
        _ => return Err(Error::Unsupported),
    };
    if checksum::checksum(msg) != 0 {
        return Err(Error::BadChecksum);
    }
    Ok(Echo {
        reply,
        id: u16::from_be_bytes([msg[4], msg[5]]),
        seq: u16::from_be_bytes([msg[6], msg[7]]),
        data: &msg[HEADER_LEN..],
    })
}

/// Writes an echo message into `buf`; returns its length.
pub fn emit(buf: &mut [u8], e: &Echo<'_>) -> Result<usize, Error> {
    if e.data.len() > MAX_ECHO_DATA {
        return Err(Error::BadLength);
    }
    let n = HEADER_LEN + e.data.len();
    let out = buf.get_mut(..n).ok_or(Error::NoSpace)?;
    out[0] = if e.reply {
        TYPE_ECHO_REPLY
    } else {
        TYPE_ECHO_REQUEST
    };
    out[1] = 0;
    out[2..4].copy_from_slice(&[0, 0]);
    out[4..6].copy_from_slice(&e.id.to_be_bytes());
    out[6..8].copy_from_slice(&e.seq.to_be_bytes());
    out[HEADER_LEN..].copy_from_slice(e.data);
    let c = checksum::checksum(out);
    out[2..4].copy_from_slice(&c.to_be_bytes());
    Ok(n)
}
