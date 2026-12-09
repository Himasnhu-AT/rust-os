//! Poly1305 one-time authenticator (RFC 8439 section 2.5), 26-bit limbs. Only multiplications and
//! masks touch the key and the accumulator: constant time.
//!
//! A key must never authenticate two messages.

/// Streaming Poly1305.
#[derive(Clone)]
pub struct Poly1305 {
    r: [u32; 5],
    h: [u32; 5],
    pad: [u32; 4],
    buf: [u8; 16],
    buf_len: usize,
}

#[inline(always)]
fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

impl Poly1305 {
    /// Start with the 32-byte one-time key `r || s`.
    pub fn new(key: &[u8; 32]) -> Self {
        let r = [
            le32(&key[0..4]) & 0x3ff_ffff,
            (le32(&key[3..7]) >> 2) & 0x3ff_ff03,
            (le32(&key[6..10]) >> 4) & 0x3ff_c0ff,
            (le32(&key[9..13]) >> 6) & 0x3f0_3fff,
            (le32(&key[12..16]) >> 8) & 0x00f_ffff,
        ];
        let pad = [
            le32(&key[16..20]),
            le32(&key[20..24]),
            le32(&key[24..28]),
            le32(&key[28..32]),
        ];
        Poly1305 {
            r,
            h: [0; 5],
            pad,
            buf: [0; 16],
            buf_len: 0,
        }
    }

    fn block(&mut self, m: &[u8; 16], hibit: u32) {
        let [r0, r1, r2, r3, r4] = self.r.map(u64::from);
        let (s1, s2, s3, s4) = (r1 * 5, r2 * 5, r3 * 5, r4 * 5);
        let h = &mut self.h;
        let h0 = u64::from(h[0] + (le32(&m[0..4]) & 0x3ff_ffff));
        let h1 = u64::from(h[1] + ((le32(&m[3..7]) >> 2) & 0x3ff_ffff));
        let h2 = u64::from(h[2] + ((le32(&m[6..10]) >> 4) & 0x3ff_ffff));
        let h3 = u64::from(h[3] + ((le32(&m[9..13]) >> 6) & 0x3ff_ffff));
        let h4 = u64::from(h[4] + ((le32(&m[12..16]) >> 8) | hibit));

        let d0 = h0 * r0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1;
        let mut d1 = h0 * r1 + h1 * r0 + h2 * s4 + h3 * s3 + h4 * s2;
        let mut d2 = h0 * r2 + h1 * r1 + h2 * r0 + h3 * s4 + h4 * s3;
        let mut d3 = h0 * r3 + h1 * r2 + h2 * r1 + h3 * r0 + h4 * s4;
        let mut d4 = h0 * r4 + h1 * r3 + h2 * r2 + h3 * r1 + h4 * r0;

        const M: u64 = 0x3ff_ffff;
        let mut c = d0 >> 26;
        let mut n0 = d0 & M;
        d1 += c;
        c = d1 >> 26;
        let mut n1 = d1 & M;
        d2 += c;
        c = d2 >> 26;
        let n2 = d2 & M;
        d3 += c;
        c = d3 >> 26;
        let n3 = d3 & M;
        d4 += c;
        c = d4 >> 26;
        let n4 = d4 & M;
        n0 += c * 5;
        c = n0 >> 26;
        n0 &= M;
        n1 += c;
        h[0] = n0 as u32;
        h[1] = n1 as u32;
        h[2] = n2 as u32;
        h[3] = n3 as u32;
        h[4] = n4 as u32;
    }

    pub fn update(&mut self, mut data: &[u8]) {
        if self.buf_len > 0 {
            let take = (16 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len < 16 {
                return;
            }
            let b = self.buf;
            self.block(&b, 1 << 24);
            self.buf_len = 0;
        }
        let mut chunks = data.chunks_exact(16);
        for c in &mut chunks {
            let mut b = [0u8; 16];
            b.copy_from_slice(c);
            self.block(&b, 1 << 24);
        }
        let rest = chunks.remainder();
        self.buf[..rest.len()].copy_from_slice(rest);
        self.buf_len = rest.len();
    }

    /// Absorb `data` then zero bytes up to the next multiple of 16 (the AEAD construction).
    pub(crate) fn update_padded(&mut self, data: &[u8]) {
        self.update(data);
        if self.buf_len > 0 {
            let zeros = [0u8; 16];
            let n = 16 - self.buf_len;
            self.update(&zeros[..n]);
        }
    }

    /// Finish and return the 16-byte tag.
    pub fn finalize(mut self) -> [u8; 16] {
        if self.buf_len > 0 {
            let mut b = [0u8; 16];
            b[..self.buf_len].copy_from_slice(&self.buf[..self.buf_len]);
            b[self.buf_len] = 1;
            self.block(&b, 0);
        }
        let [mut h0, mut h1, mut h2, mut h3, mut h4] = self.h;
        const M: u32 = 0x3ff_ffff;
        let mut c = h1 >> 26;
        h1 &= M;
        h2 += c;
        c = h2 >> 26;
        h2 &= M;
        h3 += c;
        c = h3 >> 26;
        h3 &= M;
        h4 += c;
        c = h4 >> 26;
        h4 &= M;
        h0 += c * 5;
        c = h0 >> 26;
        h0 &= M;
        h1 += c;

        // g = h + 5 - 2^130; keep g if no borrow (h >= p), selected by mask.
        let mut g0 = h0 + 5;
        c = g0 >> 26;
        g0 &= M;
        let mut g1 = h1 + c;
        c = g1 >> 26;
        g1 &= M;
        let mut g2 = h2 + c;
        c = g2 >> 26;
        g2 &= M;
        let mut g3 = h3 + c;
        c = g3 >> 26;
        g3 &= M;
        let g4 = (h4 + c).wrapping_sub(1 << 26);
        let mask = (g4 >> 31).wrapping_sub(1);
        let nmask = !mask;
        h0 = (h0 & nmask) | (g0 & mask);
        h1 = (h1 & nmask) | (g1 & mask);
        h2 = (h2 & nmask) | (g2 & mask);
        h3 = (h3 & nmask) | (g3 & mask);
        h4 = (h4 & nmask) | ((g4 & M) & mask);

        let w0 = h0 | (h1 << 26);
        let w1 = (h1 >> 6) | (h2 << 20);
        let w2 = (h2 >> 12) | (h3 << 14);
        let w3 = (h3 >> 18) | (h4 << 8);
        let mut f = u64::from(w0) + u64::from(self.pad[0]);
        let mut out = [0u8; 16];
        out[0..4].copy_from_slice(&(f as u32).to_le_bytes());
        f = u64::from(w1) + u64::from(self.pad[1]) + (f >> 32);
        out[4..8].copy_from_slice(&(f as u32).to_le_bytes());
        f = u64::from(w2) + u64::from(self.pad[2]) + (f >> 32);
        out[8..12].copy_from_slice(&(f as u32).to_le_bytes());
        f = u64::from(w3) + u64::from(self.pad[3]) + (f >> 32);
        out[12..16].copy_from_slice(&(f as u32).to_le_bytes());
        out
    }

    /// One-shot MAC.
    pub fn mac(key: &[u8; 32], data: &[u8]) -> [u8; 16] {
        let mut p = Self::new(key);
        p.update(data);
        p.finalize()
    }
}
