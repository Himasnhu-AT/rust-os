//! ChaCha20 (RFC 8439) and a key-erasure random generator built on it.
//!
//! The generator is only as good as the seed it is given: the kernel seeds it from a hardware
//! entropy source (virtio-rng) and refuses to start TCP when there is none. This module does not
//! know where the seed came from and never invents one.

/// One ChaCha20 block (RFC 8439 section 2.3): 64 bytes of key stream for `counter`.
pub fn block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut init = [0u32; 16];
    init[0] = 0x6170_7865;
    init[1] = 0x3320_646e;
    init[2] = 0x7962_2d32;
    init[3] = 0x6b20_6574;
    for (i, w) in key.chunks_exact(4).enumerate() {
        init[4 + i] = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
    }
    init[12] = counter;
    for (i, w) in nonce.chunks_exact(4).enumerate() {
        init[13 + i] = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
    }
    let mut x = init;
    for _ in 0..10 {
        quarter(&mut x, 0, 4, 8, 12);
        quarter(&mut x, 1, 5, 9, 13);
        quarter(&mut x, 2, 6, 10, 14);
        quarter(&mut x, 3, 7, 11, 15);
        quarter(&mut x, 0, 5, 10, 15);
        quarter(&mut x, 1, 6, 11, 12);
        quarter(&mut x, 2, 7, 8, 13);
        quarter(&mut x, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        out[i * 4..i * 4 + 4].copy_from_slice(&x[i].wrapping_add(init[i]).to_le_bytes());
    }
    out
}

fn quarter(x: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    x[a] = x[a].wrapping_add(x[b]);
    x[d] = (x[d] ^ x[a]).rotate_left(16);
    x[c] = x[c].wrapping_add(x[d]);
    x[b] = (x[b] ^ x[c]).rotate_left(12);
    x[a] = x[a].wrapping_add(x[b]);
    x[d] = (x[d] ^ x[a]).rotate_left(8);
    x[c] = x[c].wrapping_add(x[d]);
    x[b] = (x[b] ^ x[c]).rotate_left(7);
}

/// Fast-key-erasure generator: every refill computes one block, uses the first half as the next
/// key and hands out the second half, so a later compromise of the state does not reveal output
/// that was already given out.
pub struct ChaCha20Rng {
    key: [u8; 32],
    buf: [u8; 32],
    pos: usize,
}

impl ChaCha20Rng {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        ChaCha20Rng {
            key: seed,
            buf: [0; 32],
            pos: 32,
        }
    }

    fn refill(&mut self) {
        let b = block(&self.key, 0, &[0; 12]);
        self.key.copy_from_slice(&b[..32]);
        self.buf.copy_from_slice(&b[32..]);
        self.pos = 0;
    }

    pub fn fill(&mut self, out: &mut [u8]) {
        for o in out {
            if self.pos == self.buf.len() {
                self.refill();
            }
            *o = self.buf[self.pos];
            self.pos += 1;
        }
    }

    pub fn next_u32(&mut self) -> u32 {
        let mut b = [0u8; 4];
        self.fill(&mut b);
        u32::from_le_bytes(b)
    }
}

/// Most bytes one entropy request may ask for (the syscall refuses more, explicitly).
pub const MAX_REQUEST: usize = 256;

/// Why the entropy pool refused a request or a seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntropyError {
    /// No hardware seed was ever installed (no virtio-rng, or it failed its health check). There is
    /// no fallback: the caller must treat this as "not supported".
    NoSource,
    /// The seed failed [`seed_looks_random`].
    UnhealthySeed,
    /// A request for zero bytes or for more than [`MAX_REQUEST`].
    BadLength,
}

/// The kernel's random-byte pool for user programs: empty until a hardware seed is installed, and
/// then a [`ChaCha20Rng`]. It never invents a seed (no timer, no counter).
pub struct EntropyPool {
    rng: Option<ChaCha20Rng>,
}

impl EntropyPool {
    pub const fn unseeded() -> Self {
        EntropyPool { rng: None }
    }

    pub fn is_seeded(&self) -> bool {
        self.rng.is_some()
    }

    /// Installs the hardware seed. A healthy seed given to an already seeded pool is ignored: the
    /// first one stays (reseeding is not implemented, and replacing would not add entropy).
    pub fn seed(&mut self, seed: [u8; 32]) -> Result<(), EntropyError> {
        if !seed_looks_random(&seed) {
            return Err(EntropyError::UnhealthySeed);
        }
        if self.rng.is_none() {
            self.rng = Some(ChaCha20Rng::from_seed(seed));
        }
        Ok(())
    }

    /// Fills `out` with random bytes. Fails without writing anything when unseeded or when the
    /// length is 0 or above [`MAX_REQUEST`].
    pub fn fill(&mut self, out: &mut [u8]) -> Result<(), EntropyError> {
        if out.is_empty() || out.len() > MAX_REQUEST {
            return Err(EntropyError::BadLength);
        }
        self.rng.as_mut().ok_or(EntropyError::NoSource)?.fill(out);
        Ok(())
    }
}

/// Minimal health check for a seed from a hardware source: a seed that is all one byte value, or
/// has fewer than 8 distinct byte values, is a stuck or absent device, not entropy.
pub fn seed_looks_random(seed: &[u8; 32]) -> bool {
    let mut seen = [false; 256];
    let mut distinct = 0;
    for &b in seed {
        if !seen[usize::from(b)] {
            seen[usize::from(b)] = true;
            distinct += 1;
        }
    }
    distinct >= 8
}
