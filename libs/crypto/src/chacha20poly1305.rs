//! ChaCha20-Poly1305 AEAD (RFC 8439 section 2.8), in place with a detached tag.

use crate::chacha20;
use crate::poly1305::Poly1305;
use crate::{Aead, Error, ct};

/// Largest plaintext: 2^38 - 64 bytes (RFC 8439 section 2.8: the block counter must not wrap).
pub const MAX_MESSAGE: u64 = (1 << 38) - 64;

/// A ChaCha20-Poly1305 key. Every nonce must be used at most once per key.
#[derive(Clone)]
pub struct ChaCha20Poly1305 {
    key: [u8; 32],
}

impl ChaCha20Poly1305 {
    pub fn new(key: &[u8; 32]) -> Self {
        ChaCha20Poly1305 { key: *key }
    }

    fn tag(&self, nonce: &[u8; 12], aad: &[u8], ct: &[u8]) -> [u8; 16] {
        let block0 = chacha20::block(&self.key, 0, nonce);
        let mut otk = [0u8; 32];
        otk.copy_from_slice(&block0[..32]);
        let mut p = Poly1305::new(&otk);
        ct::wipe(&mut otk);
        p.update_padded(aad);
        p.update_padded(ct);
        p.update(&(aad.len() as u64).to_le_bytes());
        p.update(&(ct.len() as u64).to_le_bytes());
        p.finalize()
    }

    fn check(len: usize) -> Result<(), Error> {
        if len as u64 > MAX_MESSAGE {
            return Err(Error::InputTooLong);
        }
        Ok(())
    }

    /// Encrypt `buf` in place; returns the tag. Errors with `InputTooLong` above [`MAX_MESSAGE`]
    /// (`buf` is then unchanged).
    pub fn seal(&self, nonce: &[u8; 12], aad: &[u8], buf: &mut [u8]) -> Result<[u8; 16], Error> {
        Self::check(buf.len())?;
        if !chacha20::xor_stream(&self.key, 1, nonce, buf) {
            return Err(Error::InputTooLong);
        }
        Ok(self.tag(nonce, aad, buf))
    }

    /// Authenticate `buf` (ciphertext) and `aad`; decrypt in place only if the tag matches.
    /// On `Err` `buf` is unchanged.
    pub fn open(
        &self,
        nonce: &[u8; 12],
        aad: &[u8],
        buf: &mut [u8],
        tag: &[u8; 16],
    ) -> Result<(), Error> {
        Self::check(buf.len())?;
        let expected = self.tag(nonce, aad, buf);
        if !ct::eq(&expected, tag) {
            return Err(Error::AuthFailed);
        }
        if !chacha20::xor_stream(&self.key, 1, nonce, buf) {
            return Err(Error::InputTooLong);
        }
        Ok(())
    }
}

impl Aead for ChaCha20Poly1305 {
    fn seal(&self, nonce: &[u8; 12], aad: &[u8], buf: &mut [u8]) -> Result<[u8; 16], Error> {
        ChaCha20Poly1305::seal(self, nonce, aad, buf)
    }
    fn open(
        &self,
        nonce: &[u8; 12],
        aad: &[u8],
        buf: &mut [u8],
        tag: &[u8; 16],
    ) -> Result<(), Error> {
        ChaCha20Poly1305::open(self, nonce, aad, buf, tag)
    }
}
