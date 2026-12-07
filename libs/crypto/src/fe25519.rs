//! Arithmetic in GF(2^255 - 19) with five 51-bit limbs, shared by X25519 and Ed25519.
//!
//! Every operation is straight-line code on 64/128-bit integers (no branches or indexes that
//! depend on values), so it is safe for secrets. Limbs of a value returned by `mul`, `square`,
//! `add`, `sub` and `neg` are below 2^52, which keeps the u128 sums in `mul` far from overflow.

const MASK: u64 = (1 << 51) - 1;

#[derive(Clone, Copy)]
pub(crate) struct Fe(pub(crate) [u64; 5]);

impl Fe {
    pub(crate) const ZERO: Fe = Fe([0; 5]);
    pub(crate) const ONE: Fe = Fe([1, 0, 0, 0, 0]);

    /// Load 32 little-endian bytes; the top bit (bit 255) is ignored. Values in [p, 2^255) are
    /// accepted and reduce modulo p.
    pub(crate) fn from_bytes(b: &[u8; 32]) -> Fe {
        let w = |i: usize| -> u64 {
            u64::from_le_bytes([
                b[i],
                b[i + 1],
                b[i + 2],
                b[i + 3],
                b[i + 4],
                b[i + 5],
                b[i + 6],
                b[i + 7],
            ])
        };
        Fe([
            w(0) & MASK,
            (w(6) >> 3) & MASK,
            (w(12) >> 6) & MASK,
            (w(19) >> 1) & MASK,
            (w(24) >> 12) & MASK,
        ])
    }

    fn carry(self) -> Fe {
        let mut h = self.0;
        let mut c = h[0] >> 51;
        h[0] &= MASK;
        h[1] += c;
        c = h[1] >> 51;
        h[1] &= MASK;
        h[2] += c;
        c = h[2] >> 51;
        h[2] &= MASK;
        h[3] += c;
        c = h[3] >> 51;
        h[3] &= MASK;
        h[4] += c;
        c = h[4] >> 51;
        h[4] &= MASK;
        h[0] += c * 19;
        c = h[0] >> 51;
        h[0] &= MASK;
        h[1] += c;
        Fe(h)
    }

    /// Fully reduced canonical 32-byte little-endian encoding.
    pub(crate) fn to_bytes(self) -> [u8; 32] {
        let mut h = self.carry().carry().0;
        // q = 1 iff h >= p (h + 19 reaches 2^255).
        let mut q = (h[0] + 19) >> 51;
        q = (h[1] + q) >> 51;
        q = (h[2] + q) >> 51;
        q = (h[3] + q) >> 51;
        q = (h[4] + q) >> 51;
        h[0] += 19 * q;
        let mut c = h[0] >> 51;
        h[0] &= MASK;
        h[1] += c;
        c = h[1] >> 51;
        h[1] &= MASK;
        h[2] += c;
        c = h[2] >> 51;
        h[2] &= MASK;
        h[3] += c;
        c = h[3] >> 51;
        h[3] &= MASK;
        h[4] += c;
        h[4] &= MASK;
        let mut out = [0u8; 32];
        let w0 = h[0] | (h[1] << 51);
        let w1 = (h[1] >> 13) | (h[2] << 38);
        let w2 = (h[2] >> 26) | (h[3] << 25);
        let w3 = (h[3] >> 39) | (h[4] << 12);
        out[0..8].copy_from_slice(&w0.to_le_bytes());
        out[8..16].copy_from_slice(&w1.to_le_bytes());
        out[16..24].copy_from_slice(&w2.to_le_bytes());
        out[24..32].copy_from_slice(&w3.to_le_bytes());
        out
    }

    pub(crate) fn add(self, o: Fe) -> Fe {
        let (a, b) = (self.0, o.0);
        Fe([
            a[0] + b[0],
            a[1] + b[1],
            a[2] + b[2],
            a[3] + b[3],
            a[4] + b[4],
        ])
        .carry()
    }

    pub(crate) fn sub(self, o: Fe) -> Fe {
        // Add 2p first so no limb underflows (limbs of o are below 2^52 < 2p's limbs).
        let (a, b) = (self.0, o.0);
        Fe([
            a[0] + 0xf_ffff_ffff_ffda - b[0],
            a[1] + 0xf_ffff_ffff_fffe - b[1],
            a[2] + 0xf_ffff_ffff_fffe - b[2],
            a[3] + 0xf_ffff_ffff_fffe - b[3],
            a[4] + 0xf_ffff_ffff_fffe - b[4],
        ])
        .carry()
    }

    pub(crate) fn neg(self) -> Fe {
        Fe::ZERO.sub(self)
    }

    pub(crate) fn mul(self, o: Fe) -> Fe {
        let a = self.0.map(u128::from);
        let b = o.0.map(u128::from);
        let b19 = [b[0] * 19, b[1] * 19, b[2] * 19, b[3] * 19, b[4] * 19];
        let r0 = a[0] * b[0] + a[1] * b19[4] + a[2] * b19[3] + a[3] * b19[2] + a[4] * b19[1];
        let r1 = a[0] * b[1] + a[1] * b[0] + a[2] * b19[4] + a[3] * b19[3] + a[4] * b19[2];
        let r2 = a[0] * b[2] + a[1] * b[1] + a[2] * b[0] + a[3] * b19[4] + a[4] * b19[3];
        let r3 = a[0] * b[3] + a[1] * b[2] + a[2] * b[1] + a[3] * b[0] + a[4] * b19[4];
        let r4 = a[0] * b[4] + a[1] * b[3] + a[2] * b[2] + a[3] * b[1] + a[4] * b[0];
        Fe::reduce_wide([r0, r1, r2, r3, r4])
    }

    pub(crate) fn square(self) -> Fe {
        self.mul(self)
    }

    fn reduce_wide(r: [u128; 5]) -> Fe {
        let m = u128::from(MASK);
        let mut c = r[0] >> 51;
        let mut h0 = (r[0] & m) as u64;
        let r1 = r[1] + c;
        c = r1 >> 51;
        let h1 = (r1 & m) as u64;
        let r2 = r[2] + c;
        c = r2 >> 51;
        let h2 = (r2 & m) as u64;
        let r3 = r[3] + c;
        c = r3 >> 51;
        let h3 = (r3 & m) as u64;
        let r4 = r[4] + c;
        c = r4 >> 51;
        let h4 = (r4 & m) as u64;
        h0 += (c as u64) * 19;
        let c0 = h0 >> 51;
        h0 &= MASK;
        Fe([h0, h1 + c0, h2, h3, h4])
    }

    /// Multiply by a small constant (below 2^32).
    pub(crate) fn mul_small(self, k: u32) -> Fe {
        let k = u128::from(k);
        let a = self.0.map(u128::from);
        Fe::reduce_wide([a[0] * k, a[1] * k, a[2] * k, a[3] * k, a[4] * k])
    }

    fn sqn(self, n: u32) -> Fe {
        let mut x = self;
        for _ in 0..n {
            x = x.square();
        }
        x
    }

    /// Returns (z^(2^250 - 1), z^11), the shared prefix of the two fixed exponent chains.
    fn pow_250(self) -> (Fe, Fe) {
        let z = self;
        let z2 = z.square();
        let z9 = z2.square().square().mul(z);
        let z11 = z9.mul(z2);
        let z_5_0 = z11.square().mul(z9);
        let z_10_0 = z_5_0.sqn(5).mul(z_5_0);
        let z_20_0 = z_10_0.sqn(10).mul(z_10_0);
        let z_40_0 = z_20_0.sqn(20).mul(z_20_0);
        let z_50_0 = z_40_0.sqn(10).mul(z_10_0);
        let z_100_0 = z_50_0.sqn(50).mul(z_50_0);
        let z_200_0 = z_100_0.sqn(100).mul(z_100_0);
        let z_250_0 = z_200_0.sqn(50).mul(z_50_0);
        (z_250_0, z11)
    }

    /// z^(p-2) = 1/z (and 0 for 0).
    pub(crate) fn invert(self) -> Fe {
        let (z_250_0, z11) = self.pow_250();
        z_250_0.sqn(5).mul(z11)
    }

    /// z^((p-5)/8) = z^(2^252 - 3), used for square roots.
    pub(crate) fn pow22523(self) -> Fe {
        let (z_250_0, _) = self.pow_250();
        z_250_0.sqn(2).mul(self)
    }

    /// Swap `a` and `b` when `swap` is 1, leave them when 0, without branching.
    pub(crate) fn cswap(a: &mut Fe, b: &mut Fe, swap: u64) {
        let m = 0u64.wrapping_sub(swap & 1);
        for i in 0..5 {
            let t = m & (a.0[i] ^ b.0[i]);
            a.0[i] ^= t;
            b.0[i] ^= t;
        }
    }

    /// `b` if `pick` is 1, `a` if 0.
    pub(crate) fn select(a: Fe, b: Fe, pick: u64) -> Fe {
        let m = 0u64.wrapping_sub(pick & 1);
        let mut r = a;
        for i in 0..5 {
            r.0[i] ^= m & (a.0[i] ^ b.0[i]);
        }
        r
    }

    /// 1 if the canonical encoding is odd ("negative"), else 0.
    pub(crate) fn is_odd(self) -> u64 {
        u64::from(self.to_bytes()[0] & 1)
    }

    /// 1 if the value is zero modulo p.
    pub(crate) fn is_zero(self) -> u64 {
        let b = self.to_bytes();
        let mut acc = 0u8;
        for x in b {
            acc |= x;
        }
        u64::from((u16::from(acc).wrapping_sub(1) >> 8) as u8 & 1)
    }

    /// 1 if both are equal modulo p.
    pub(crate) fn ct_eq(self, o: Fe) -> u64 {
        self.sub(o).is_zero()
    }
}
