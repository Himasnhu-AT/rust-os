//! GHASH (NIST SP 800-38D section 6.4): bitwise carry-less multiply in GF(2^128), 128 masked
//! iterations per block, no table and no secret-dependent branch.

/// GHASH state keyed with the hash subkey `h`.
#[derive(Clone)]
pub(crate) struct Ghash {
    h: u128,
    y: u128,
}

fn mulx(x: u128, h: u128) -> u128 {
    let mut z = 0u128;
    let mut v = h;
    for i in 0..128 {
        let bit = (x >> (127 - i)) & 1;
        z ^= v & 0u128.wrapping_sub(bit);
        let lsb = v & 1;
        v = (v >> 1) ^ ((0xe1u128 << 120) & 0u128.wrapping_sub(lsb));
    }
    z
}

impl Ghash {
    pub(crate) fn new(h: &[u8; 16]) -> Self {
        Ghash {
            h: u128::from_be_bytes(*h),
            y: 0,
        }
    }

    /// Absorb `data`, zero padded to a multiple of 16 bytes.
    pub(crate) fn update_padded(&mut self, data: &[u8]) {
        for c in data.chunks(16) {
            let mut b = [0u8; 16];
            b[..c.len()].copy_from_slice(c);
            self.y = mulx(self.y ^ u128::from_be_bytes(b), self.h);
        }
    }

    /// Absorb the final length block (lengths in bits) and return the digest.
    pub(crate) fn finish(mut self, aad_len: u64, ct_len: u64) -> [u8; 16] {
        let block =
            (u128::from(aad_len.wrapping_mul(8)) << 64) | u128::from(ct_len.wrapping_mul(8));
        self.y = mulx(self.y ^ block, self.h);
        self.y.to_be_bytes()
    }
}
