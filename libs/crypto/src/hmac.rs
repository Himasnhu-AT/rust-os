//! HMAC (RFC 2104, FIPS 198-1) over any [`Hash`].

use crate::{Hash, ct};

/// A keyed HMAC computation. `Clone` after keying lets one key serve many messages (HKDF-Expand).
#[derive(Clone)]
pub struct Hmac<H: Hash> {
    inner: H,
    outer: H,
}

/// Largest hash block this crate has (SHA-384 and SHA-512).
const MAX_BLOCK: usize = 128;

impl<H: Hash> Hmac<H> {
    /// Key the MAC. Keys longer than the block size are hashed first; any length is allowed.
    pub fn new(key: &[u8]) -> Self {
        let mut k = [0u8; MAX_BLOCK];
        if key.len() > H::BLOCK_LEN {
            let d = H::digest(key);
            k[..H::OUTPUT_LEN].copy_from_slice(d.as_ref());
        } else {
            k[..key.len()].copy_from_slice(key);
        }
        let mut ipad = [0x36u8; MAX_BLOCK];
        let mut opad = [0x5cu8; MAX_BLOCK];
        for i in 0..H::BLOCK_LEN {
            ipad[i] ^= k[i];
            opad[i] ^= k[i];
        }
        let mut inner = H::new();
        inner.update(&ipad[..H::BLOCK_LEN]);
        let mut outer = H::new();
        outer.update(&opad[..H::BLOCK_LEN]);
        ct::wipe(&mut k);
        ct::wipe(&mut ipad);
        ct::wipe(&mut opad);
        Hmac { inner, outer }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    pub fn finalize(self) -> H::Output {
        let inner = self.inner.finalize();
        let mut outer = self.outer;
        outer.update(inner.as_ref());
        outer.finalize()
    }

    /// Constant-time check of `tag` against the MAC of everything absorbed. A tag of the wrong
    /// length is simply not equal (truncated tags are not accepted).
    pub fn verify(self, tag: &[u8]) -> bool {
        let m = self.finalize();
        ct::eq(m.as_ref(), tag)
    }

    /// One-shot MAC.
    pub fn mac(key: &[u8], data: &[u8]) -> H::Output {
        let mut h = Self::new(key);
        h.update(data);
        h.finalize()
    }
}
