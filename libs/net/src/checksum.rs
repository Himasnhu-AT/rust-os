//! RFC 1071 Internet checksum.

/// Adds `data` (as big-endian 16-bit words, an odd last byte padded with zero) to `acc`.
/// The accumulator is a u32: it cannot overflow for inputs up to 65535 bytes, the IPv4 maximum.
pub fn add(acc: u32, data: &[u8]) -> u32 {
    let mut s = acc;
    let mut it = data.chunks_exact(2);
    for w in &mut it {
        s += u32::from(u16::from_be_bytes([w[0], w[1]]));
    }
    if let [b] = it.remainder() {
        s += u32::from(*b) << 8;
    }
    s
}

/// Folds carries and complements.
pub fn finish(acc: u32) -> u16 {
    let mut s = acc;
    while s > 0xffff {
        s = (s & 0xffff) + (s >> 16);
    }
    !(s as u16)
}

/// Checksum of one contiguous buffer.
pub fn checksum(data: &[u8]) -> u16 {
    finish(add(0, data))
}

/// Sum of the IPv4 pseudo-header used by UDP (and TCP).
pub fn pseudo_header(src: crate::Ipv4, dst: crate::Ipv4, proto: u8, len: u16) -> u32 {
    let mut s = add(0, &src);
    s = add(s, &dst);
    s += u32::from(proto);
    s + u32::from(len)
}
