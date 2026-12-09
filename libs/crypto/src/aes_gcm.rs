//! AES-GCM (NIST SP 800-38D) with 128- and 256-bit keys, in place, detached tag.
//!
//! AES and GHASH are table-free and constant time (see [`crate::aes`]); they are slow.
//! Tags are always 16 bytes (no truncation). Nonce reuse under one key is catastrophic and is the
//! caller's responsibility.

use crate::aes::Aes;
use crate::ghash::Ghash;
use crate::{Aead, Error, ct};

/// Largest plaintext: 2^36 - 32 bytes (SP 800-38D: the 32-bit counter must not wrap).
pub const MAX_MESSAGE: u64 = (1 << 36) - 32;
/// Longest IV accepted (length is encoded in 64 bits; this keeps arithmetic far from overflow).
pub const MAX_IV: usize = 1 << 28;

/// An AES-GCM key.
#[derive(Clone)]
pub struct AesGcm {
    aes: Aes,
    h: [u8; 16],
}

fn inc32(block: &mut [u8; 16]) {
    let c = u32::from_be_bytes([block[12], block[13], block[14], block[15]]).wrapping_add(1);
    block[12..].copy_from_slice(&c.to_be_bytes());
}

impl AesGcm {
    pub fn new_128(key: &[u8; 16]) -> Self {
        Self::with(Aes::new_128(key))
    }

    pub fn new_256(key: &[u8; 32]) -> Self {
        Self::with(Aes::new_256(key))
    }

    fn with(aes: Aes) -> Self {
        let mut h = [0u8; 16];
        aes.encrypt_block(&mut h);
        AesGcm { aes, h }
    }

    fn j0(&self, iv: &[u8]) -> Result<[u8; 16], Error> {
        if iv.is_empty() || iv.len() > MAX_IV {
            return Err(Error::BadLength);
        }
        if iv.len() == 12 {
            let mut j = [0u8; 16];
            j[..12].copy_from_slice(iv);
            j[15] = 1;
            return Ok(j);
        }
        let mut g = Ghash::new(&self.h);
        g.update_padded(iv);
        Ok(g.finish(0, iv.len() as u64))
    }

    fn ctr_xor(&self, j0: &[u8; 16], buf: &mut [u8]) {
        let mut ctr = *j0;
        for chunk in buf.chunks_mut(16) {
            inc32(&mut ctr);
            let mut ks = ctr;
            self.aes.encrypt_block(&mut ks);
            for (b, k) in chunk.iter_mut().zip(ks) {
                *b ^= k;
            }
        }
    }

    fn tag(&self, j0: &[u8; 16], aad: &[u8], ct: &[u8]) -> [u8; 16] {
        let mut g = Ghash::new(&self.h);
        g.update_padded(aad);
        g.update_padded(ct);
        let mut t = g.finish(aad.len() as u64, ct.len() as u64);
        let mut mask = *j0;
        self.aes.encrypt_block(&mut mask);
        for (a, b) in t.iter_mut().zip(mask) {
            *a ^= b;
        }
        t
    }

    /// Encrypt with an IV of any non-empty length (12 bytes is the only length TLS uses; others
    /// exist for the NIST test cases and go through the GHASH derivation of J0).
    pub fn seal_iv(&self, iv: &[u8], aad: &[u8], buf: &mut [u8]) -> Result<[u8; 16], Error> {
        if buf.len() as u64 > MAX_MESSAGE {
            return Err(Error::InputTooLong);
        }
        let j0 = self.j0(iv)?;
        self.ctr_xor(&j0, buf);
        Ok(self.tag(&j0, aad, buf))
    }

    /// Verify, then decrypt in place; `buf` is untouched on error.
    pub fn open_iv(
        &self,
        iv: &[u8],
        aad: &[u8],
        buf: &mut [u8],
        tag: &[u8; 16],
    ) -> Result<(), Error> {
        if buf.len() as u64 > MAX_MESSAGE {
            return Err(Error::InputTooLong);
        }
        let j0 = self.j0(iv)?;
        let expected = self.tag(&j0, aad, buf);
        if !ct::eq(&expected, tag) {
            return Err(Error::AuthFailed);
        }
        self.ctr_xor(&j0, buf);
        Ok(())
    }

    /// Encrypt with a 12-byte nonce.
    pub fn seal(&self, nonce: &[u8; 12], aad: &[u8], buf: &mut [u8]) -> Result<[u8; 16], Error> {
        self.seal_iv(nonce, aad, buf)
    }

    /// Verify, then decrypt in place, with a 12-byte nonce.
    pub fn open(
        &self,
        nonce: &[u8; 12],
        aad: &[u8],
        buf: &mut [u8],
        tag: &[u8; 16],
    ) -> Result<(), Error> {
        self.open_iv(nonce, aad, buf, tag)
    }
}

impl Aead for AesGcm {
    fn seal(&self, nonce: &[u8; 12], aad: &[u8], buf: &mut [u8]) -> Result<[u8; 16], Error> {
        AesGcm::seal(self, nonce, aad, buf)
    }
    fn open(
        &self,
        nonce: &[u8; 12],
        aad: &[u8],
        buf: &mut [u8],
        tag: &[u8; 16],
    ) -> Result<(), Error> {
        AesGcm::open(self, nonce, aad, buf, tag)
    }
}
