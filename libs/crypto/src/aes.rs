//! AES-128 and AES-256, encryption direction only (GCM needs nothing else).
//!
//! No table is indexed by a secret: the S-box is computed as the multiplicative inverse in
//! GF(2^8) (x^254 by a fixed chain of masked multiplications) followed by the affine map. This is
//! slow (a few MB/s) and constant time by construction.

#[inline(always)]
fn xtime(a: u8) -> u8 {
    (a << 1) ^ (0x1bu8 & 0u8.wrapping_sub(a >> 7))
}

/// Multiplication in GF(2^8) modulo x^8 + x^4 + x^3 + x + 1, fixed 8 iterations.
#[inline(always)]
fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0u8;
    for _ in 0..8 {
        r ^= a & 0u8.wrapping_sub(b & 1);
        a = xtime(a);
        b >>= 1;
    }
    r
}

/// The AES S-box of `x`, computed (no lookup).
#[inline(always)]
pub(crate) fn sbox(x: u8) -> u8 {
    // x^254 = (x^127)^2, x^127 = x^(2^7 - 1).
    let mut t = x; // x^(2^1 - 1)
    for _ in 0..6 {
        let s = gmul(t, t);
        t = gmul(s, x); // x^(2^(k+1) - 1)
    }
    let inv = gmul(t, t);
    inv ^ inv.rotate_left(1) ^ inv.rotate_left(2) ^ inv.rotate_left(3) ^ inv.rotate_left(4) ^ 0x63
}

/// An expanded AES key.
#[derive(Clone)]
pub struct Aes {
    round_keys: [[u8; 16]; 15],
    rounds: usize,
}

impl Aes {
    pub fn new_128(key: &[u8; 16]) -> Self {
        Self::expand(key, 4, 10)
    }

    pub fn new_256(key: &[u8; 32]) -> Self {
        Self::expand(key, 8, 14)
    }

    fn expand(key: &[u8], nk: usize, rounds: usize) -> Self {
        let total = 4 * (rounds + 1);
        let mut w = [[0u8; 4]; 60];
        for i in 0..nk {
            w[i].copy_from_slice(&key[4 * i..4 * i + 4]);
        }
        let mut rcon = 1u8;
        for i in nk..total {
            let mut t = w[i - 1];
            if i % nk == 0 {
                t = [sbox(t[1]) ^ rcon, sbox(t[2]), sbox(t[3]), sbox(t[0])];
                rcon = xtime(rcon);
            } else if nk > 6 && i % nk == 4 {
                t = [sbox(t[0]), sbox(t[1]), sbox(t[2]), sbox(t[3])];
            }
            for j in 0..4 {
                w[i][j] = w[i - nk][j] ^ t[j];
            }
        }
        let mut round_keys = [[0u8; 16]; 15];
        for (r, rk) in round_keys.iter_mut().enumerate().take(rounds + 1) {
            for c in 0..4 {
                rk[4 * c..4 * c + 4].copy_from_slice(&w[4 * r + c]);
            }
        }
        Aes { round_keys, rounds }
    }

    /// Encrypt one block in place.
    pub fn encrypt_block(&self, block: &mut [u8; 16]) {
        add_round_key(block, &self.round_keys[0]);
        for r in 1..self.rounds {
            sub_bytes(block);
            shift_rows(block);
            mix_columns(block);
            add_round_key(block, &self.round_keys[r]);
        }
        sub_bytes(block);
        shift_rows(block);
        add_round_key(block, &self.round_keys[self.rounds]);
    }
}

fn add_round_key(s: &mut [u8; 16], k: &[u8; 16]) {
    for i in 0..16 {
        s[i] ^= k[i];
    }
}

fn sub_bytes(s: &mut [u8; 16]) {
    for b in s.iter_mut() {
        *b = sbox(*b);
    }
}

fn shift_rows(s: &mut [u8; 16]) {
    let o = *s;
    for c in 0..4 {
        for r in 0..4 {
            s[4 * c + r] = o[4 * ((c + r) % 4) + r];
        }
    }
}

fn mix_columns(s: &mut [u8; 16]) {
    for c in 0..4 {
        let a = [s[4 * c], s[4 * c + 1], s[4 * c + 2], s[4 * c + 3]];
        let t = a[0] ^ a[1] ^ a[2] ^ a[3];
        s[4 * c] = a[0] ^ t ^ xtime(a[0] ^ a[1]);
        s[4 * c + 1] = a[1] ^ t ^ xtime(a[1] ^ a[2]);
        s[4 * c + 2] = a[2] ^ t ^ xtime(a[2] ^ a[3]);
        s[4 * c + 3] = a[3] ^ t ^ xtime(a[3] ^ a[0]);
    }
}
