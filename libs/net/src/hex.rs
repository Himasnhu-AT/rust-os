//! Strict hexadecimal decoding for command-line values (certificate pins, trust anchors).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HexError {
    /// An odd number of digits.
    OddLength,
    /// A character that is not 0-9, a-f or A-F (no separators, no `0x`, no spaces).
    BadDigit,
    /// The decoded bytes do not fit the output buffer (nothing is truncated).
    TooLong,
}

fn nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Decodes `s` into the start of `out` and returns the number of bytes written.
pub fn decode(s: &str, out: &mut [u8]) -> Result<usize, HexError> {
    let b = s.as_bytes();
    if !b.len().is_multiple_of(2) {
        return Err(HexError::OddLength);
    }
    if b.len() / 2 > out.len() {
        // report the digit error first when there is one, so the message names the real problem
        if !b.iter().all(|&c| nibble(c).is_some()) {
            return Err(HexError::BadDigit);
        }
        return Err(HexError::TooLong);
    }
    for (o, p) in out.iter_mut().zip(b.chunks_exact(2)) {
        let (Some(h), Some(l)) = (nibble(p[0]), nibble(p[1])) else {
            return Err(HexError::BadDigit);
        };
        *o = h << 4 | l;
    }
    Ok(b.len() / 2)
}

/// Decodes exactly 32 bytes (a SHA-256 value or an Ed25519 key): 64 digits, no more, no fewer.
pub fn decode32(s: &str) -> Result<[u8; 32], HexError> {
    let mut out = [0u8; 32];
    if s.len() != 64 {
        return Err(if !s.len().is_multiple_of(2) {
            HexError::OddLength
        } else if s.len() > 64 {
            HexError::TooLong
        } else {
            HexError::BadDigit
        });
    }
    decode(s, &mut out)?;
    Ok(out)
}
