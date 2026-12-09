//! Constant-time helpers.

use core::hint::black_box;

/// True when `a` and `b` have the same length and contents. The time depends on the lengths
/// (which are public) but not on where the first difference is.
pub fn eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut acc = 0u8;
    for (x, y) in a.iter().zip(b) {
        acc |= x ^ y;
    }
    black_box(acc) == 0
}

/// All-ones when the low bit of `bit` is 1, zero when it is 0.
#[inline(always)]
pub(crate) fn mask64(bit: u64) -> u64 {
    0u64.wrapping_sub(bit & 1)
}

/// Overwrite `buf` with zeros in a way the optimiser is asked not to remove.
pub fn wipe(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        *b = 0;
    }
    black_box(buf);
}
