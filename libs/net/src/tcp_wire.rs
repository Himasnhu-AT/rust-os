//! TCP segment header: strict parsing and building (RFC 9293 section 3.1, options per RFC 7323).
//!
//! Anything the stack does not implement is refused with its own error instead of being ignored:
//! reserved bits, ECN bits, the urgent pointer, flag combinations that no state machine produces,
//! malformed options. Unknown options of a valid length (SACK-permitted, timestamps, ...) are
//! skipped, as the standard requires.
use crate::{Error, Ipv4, checksum, ipv4};

pub const HEADER_LEN: usize = 20;
pub const FIN: u8 = 0x01;
pub const SYN: u8 = 0x02;
pub const RST: u8 = 0x04;
pub const PSH: u8 = 0x08;
pub const ACK: u8 = 0x10;
pub const URG: u8 = 0x20;
/// Largest window scale shift (RFC 7323).
pub const MAX_WSCALE: u8 = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Header {
    pub src_port: u16,
    pub dst_port: u16,
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    /// The window field as sent (not yet scaled).
    pub window: u16,
    /// MSS option (SYN only).
    pub mss: Option<u16>,
    /// Window scale option (SYN only).
    pub wscale: Option<u8>,
}

impl Header {
    pub fn has(&self, f: u8) -> bool {
        self.flags & f != 0
    }
}

/// Length of the header `h` is written with: 20 bytes, plus 8 for the SYN options we send.
pub fn header_len(h: &Header) -> usize {
    if h.mss.is_some() || h.wscale.is_some() {
        HEADER_LEN + 8
    } else {
        HEADER_LEN
    }
}

fn parse_options(opts: &[u8], syn: bool) -> Result<(Option<u16>, Option<u8>), Error> {
    let (mut mss, mut ws) = (None, None);
    let mut i = 0;
    while i < opts.len() {
        match opts[i] {
            0 => break, // end of option list
            1 => i += 1,
            kind => {
                let len = usize::from(*opts.get(i + 1).ok_or(Error::BadOption)?);
                if len < 2 || i + len > opts.len() {
                    return Err(Error::BadOption);
                }
                let body = &opts[i + 2..i + len];
                match kind {
                    2 => {
                        if len != 4 || !syn || mss.is_some() {
                            return Err(Error::BadOption);
                        }
                        let v = u16::from_be_bytes([body[0], body[1]]);
                        if v == 0 {
                            return Err(Error::BadOption);
                        }
                        mss = Some(v);
                    }
                    3 => {
                        if len != 3 || !syn || ws.is_some() {
                            return Err(Error::BadOption);
                        }
                        // RFC 7323: a shift above 14 is treated as 14
                        ws = Some(body[0].min(MAX_WSCALE));
                    }
                    _ => {}
                }
                i += len;
            }
        }
    }
    Ok((mss, ws))
}

/// Parses a segment carried in an IPv4 packet from `src` to `dst`. Rejects, each with its own
/// error: truncation, a data offset below 5 or beyond the segment, a bad checksum (mandatory for
/// TCP), port 0, reserved/NS/CWR/ECE bits, URG, and flag combinations no peer may send (no flag
/// at all, SYN with FIN or RST, FIN with RST, FIN or data without ACK).
pub fn parse(seg: &[u8], src: Ipv4, dst: Ipv4) -> Result<(Header, &[u8]), Error> {
    if seg.len() < HEADER_LEN {
        return Err(Error::Truncated);
    }
    let hl = usize::from(seg[12] >> 4) * 4;
    if hl < HEADER_LEN {
        return Err(Error::BadHeaderLen);
    }
    if hl > seg.len() {
        return Err(Error::Truncated);
    }
    let len = u16::try_from(seg.len()).map_err(|_| Error::BadLength)?;
    let acc = checksum::pseudo_header(src, dst, ipv4::PROTO_TCP, len);
    if checksum::finish(checksum::add(acc, seg)) != 0 {
        return Err(Error::BadChecksum);
    }
    if seg[12] & 0x0f != 0 {
        return Err(Error::BadField); // reserved bits and NS
    }
    let flags = seg[13];
    if flags & 0xc0 != 0 || flags & URG != 0 {
        return Err(Error::BadField); // CWR/ECE (no ECN) and URG (no urgent data)
    }
    let (syn, fin, rst, ack) = (
        flags & SYN != 0,
        flags & FIN != 0,
        flags & RST != 0,
        flags & ACK != 0,
    );
    if flags & (FIN | SYN | RST | ACK) == 0
        || (syn && (fin || rst))
        || (fin && rst)
        || (!syn && !rst && !ack)
    {
        return Err(Error::BadField);
    }
    let h = Header {
        src_port: u16::from_be_bytes([seg[0], seg[1]]),
        dst_port: u16::from_be_bytes([seg[2], seg[3]]),
        seq: u32::from_be_bytes([seg[4], seg[5], seg[6], seg[7]]),
        ack: u32::from_be_bytes([seg[8], seg[9], seg[10], seg[11]]),
        flags,
        window: u16::from_be_bytes([seg[14], seg[15]]),
        mss: None,
        wscale: None,
    };
    if h.src_port == 0 || h.dst_port == 0 {
        return Err(Error::BadAddress);
    }
    let (mss, wscale) = parse_options(&seg[HEADER_LEN..hl], syn)?;
    Ok((Header { mss, wscale, ..h }, &seg[hl..]))
}

/// Completes the segment in `buf`: the payload (`payload_len` bytes) must already be at
/// `buf[header_len(h)..]`. Writes the header, options and checksum; returns the segment length.
pub fn finish(
    buf: &mut [u8],
    src: Ipv4,
    dst: Ipv4,
    h: &Header,
    payload_len: usize,
) -> Result<usize, Error> {
    let hl = header_len(h);
    let total = hl + payload_len;
    if total > buf.len() || total > ipv4::MTU - ipv4::HEADER_LEN {
        return Err(Error::NoSpace);
    }
    if (h.mss.is_some() || h.wscale.is_some()) && h.flags & SYN == 0 {
        return Err(Error::BadOption);
    }
    buf[0..2].copy_from_slice(&h.src_port.to_be_bytes());
    buf[2..4].copy_from_slice(&h.dst_port.to_be_bytes());
    buf[4..8].copy_from_slice(&h.seq.to_be_bytes());
    buf[8..12].copy_from_slice(&h.ack.to_be_bytes());
    buf[12] = ((hl / 4) as u8) << 4;
    buf[13] = h.flags;
    buf[14..16].copy_from_slice(&h.window.to_be_bytes());
    buf[16..20].copy_from_slice(&[0, 0, 0, 0]);
    if hl > HEADER_LEN {
        let o = &mut buf[HEADER_LEN..hl];
        o.fill(1); // NOP
        let mut i = 0;
        if let Some(m) = h.mss {
            o[i] = 2;
            o[i + 1] = 4;
            o[i + 2..i + 4].copy_from_slice(&m.to_be_bytes());
            i += 4;
        }
        if let Some(w) = h.wscale {
            // pad to a word boundary with the NOP already in place, then kind, length, shift
            o[i] = 1;
            o[i + 1] = 3;
            o[i + 2] = 3;
            o[i + 3] = w.min(MAX_WSCALE);
            i += 4;
        }
        // bytes beyond `i` stay NOP; an absent MSS leaves four NOPs in front
        let _ = i;
    }
    let acc = checksum::pseudo_header(src, dst, ipv4::PROTO_TCP, total as u16);
    let c = checksum::finish(checksum::add(acc, &buf[..total]));
    buf[16..18].copy_from_slice(&c.to_be_bytes());
    Ok(total)
}
