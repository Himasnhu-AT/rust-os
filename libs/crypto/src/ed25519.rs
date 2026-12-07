//! Ed25519 (RFC 8032 section 5.1), pure variant, with strict verification.
//!
//! Verification rejects: a signature scalar S that is not below the group order L (malleability),
//! a public key or R that is not a canonical encoding of a point on the curve (y >= p, x = 0 with
//! the sign bit set, no square root), and a public key or R of small order (order dividing 8,
//! checked as [8]P = identity). It then checks the cofactorless equation [S]B = R + [k]A by
//! computing [S]B - [k]A and comparing its encoding with the bytes of R. Everything verification
//! touches is public, but the code is the same constant-time code that signing uses.
//!
//! Signing is deterministic (RFC 8032). The scalar multiplications are fixed 256-iteration
//! double-and-add loops with mask selection, and the scalar arithmetic modulo L is bit-serial
//! with masks: no branch or index depends on the secret. This is slow (milliseconds).

use crate::fe25519::Fe;
use crate::sha2::Sha512;
use crate::{Error, ct};

const D: Fe = Fe([
    929955233495203,
    466365720129213,
    1662059464998953,
    2033849074728123,
    1442794654840575,
]);
const D2: Fe = Fe([
    1859910466990425,
    932731440258426,
    1072319116312658,
    1815898335770999,
    633789495995903,
]);
const SQRT_M1: Fe = Fe([
    1718705420411056,
    234908883556509,
    2233514472574048,
    2117202627021982,
    765476049583133,
]);
const BX: Fe = Fe([
    1738742601995546,
    1146398526822698,
    2070867633025821,
    562264141797630,
    587772402128613,
]);
const BY: Fe = Fe([
    1801439850948184,
    1351079888211148,
    450359962737049,
    900719925474099,
    1801439850948198,
]);

/// The group order L = 2^252 + 27742317777372353535851937790883648493, little-endian limbs.
const L: [u64; 4] = [
    0x5812_631a_5cf5_d3ed,
    0x14de_f9de_a2f7_9cd6,
    0,
    0x1000_0000_0000_0000,
];

/// A point in extended homogeneous coordinates (x = X/Z, y = Y/Z, xy = T/Z).
#[derive(Clone, Copy)]
pub(crate) struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl Point {
    pub(crate) const IDENTITY: Point = Point {
        x: Fe::ZERO,
        y: Fe::ONE,
        z: Fe::ONE,
        t: Fe::ZERO,
    };

    pub(crate) fn base() -> Point {
        Point {
            x: BX,
            y: BY,
            z: Fe::ONE,
            t: BX.mul(BY),
        }
    }

    /// Unified addition (add-2008-hwcd-3); complete on edwards25519, so it also doubles.
    pub(crate) fn add(&self, o: &Point) -> Point {
        let a = self.y.sub(self.x).mul(o.y.sub(o.x));
        let b = self.y.add(self.x).mul(o.y.add(o.x));
        let c = self.t.mul(D2).mul(o.t);
        let d = self.z.add(self.z).mul(o.z);
        let e = b.sub(a);
        let f = d.sub(c);
        let g = d.add(c);
        let h = b.add(a);
        Point {
            x: e.mul(f),
            y: g.mul(h),
            z: f.mul(g),
            t: e.mul(h),
        }
    }

    pub(crate) fn neg(&self) -> Point {
        Point {
            x: self.x.neg(),
            y: self.y,
            z: self.z,
            t: self.t.neg(),
        }
    }

    fn select(a: &Point, b: &Point, pick: u64) -> Point {
        Point {
            x: Fe::select(a.x, b.x, pick),
            y: Fe::select(a.y, b.y, pick),
            z: Fe::select(a.z, b.z, pick),
            t: Fe::select(a.t, b.t, pick),
        }
    }

    /// [k]P for a 256-bit little-endian scalar, always 256 doublings and additions.
    pub(crate) fn mul(&self, k: &[u8; 32]) -> Point {
        let mut acc = Point::IDENTITY;
        for i in (0..256).rev() {
            acc = acc.add(&acc);
            let sum = acc.add(self);
            acc = Point::select(&acc, &sum, u64::from((k[i / 8] >> (i % 8)) & 1));
        }
        acc
    }

    pub(crate) fn encode(&self) -> [u8; 32] {
        let zi = self.z.invert();
        let x = self.x.mul(zi);
        let y = self.y.mul(zi);
        let mut b = y.to_bytes();
        b[31] |= (x.is_odd() as u8) << 7;
        b
    }

    pub(crate) fn is_identity(&self) -> bool {
        // X = 0 and Y = Z (Z is never 0 for points built here).
        (self.x.is_zero() & self.y.ct_eq(self.z)) == 1
    }

    /// True when the point has order dividing 8.
    pub(crate) fn is_small_order(&self) -> bool {
        let p2 = self.add(self);
        let p4 = p2.add(&p2);
        let p8 = p4.add(&p4);
        p8.is_identity()
    }

    /// Strict decoding (RFC 8032 section 5.1.3 plus canonical y).
    pub(crate) fn decode(b: &[u8; 32]) -> Result<Point, Error> {
        let sign = u64::from(b[31] >> 7);
        let mut yb = *b;
        yb[31] &= 0x7f;
        let y = Fe::from_bytes(&yb);
        if y.to_bytes() != yb {
            return Err(Error::InvalidEncoding); // y >= p
        }
        let y2 = y.square();
        let u = y2.sub(Fe::ONE);
        let v = D.mul(y2).add(Fe::ONE);
        let v3 = v.square().mul(v);
        let v7 = v3.square().mul(v);
        let mut x = u.mul(v3).mul(u.mul(v7).pow22523());
        let vxx = v.mul(x.square());
        if vxx.ct_eq(u) == 1 {
            // x is a root already
        } else if vxx.ct_eq(u.neg()) == 1 {
            x = x.mul(SQRT_M1);
        } else {
            return Err(Error::InvalidEncoding); // not on the curve
        }
        if x.is_zero() == 1 && sign == 1 {
            return Err(Error::InvalidEncoding);
        }
        if x.is_odd() != sign {
            x = x.neg();
        }
        Ok(Point {
            x,
            y,
            z: Fe::ONE,
            t: x.mul(y),
        })
    }
}

// ---- scalars modulo L (four 64-bit limbs, always reduced below L) ----

type Sc = [u64; 4];

/// x - L when x >= L, else x. Requires x < 2L.
fn cond_sub_l(x: Sc) -> Sc {
    let mut t = [0u64; 4];
    let mut borrow = 0u64;
    for i in 0..4 {
        let (a, b1) = x[i].overflowing_sub(L[i]);
        let (a, b2) = a.overflowing_sub(borrow);
        t[i] = a;
        borrow = u64::from(b1 | b2);
    }
    // borrow = 1: x < L, keep x.
    let m = ct::mask64(borrow);
    [
        (x[0] & m) | (t[0] & !m),
        (x[1] & m) | (t[1] & !m),
        (x[2] & m) | (t[2] & !m),
        (x[3] & m) | (t[3] & !m),
    ]
}

fn sc_add(a: Sc, b: Sc) -> Sc {
    let mut r = [0u64; 4];
    let mut carry = 0u64;
    for i in 0..4 {
        let (s, c1) = a[i].overflowing_add(b[i]);
        let (s, c2) = s.overflowing_add(carry);
        r[i] = s;
        carry = u64::from(c1 | c2);
    }
    cond_sub_l(r)
}

fn sc_select(a: Sc, b: Sc, pick: u64) -> Sc {
    let m = ct::mask64(pick);
    [
        (b[0] & m) | (a[0] & !m),
        (b[1] & m) | (a[1] & !m),
        (b[2] & m) | (a[2] & !m),
        (b[3] & m) | (a[3] & !m),
    ]
}

/// a * b mod L for reduced a, b.
fn sc_mul(a: Sc, b: Sc) -> Sc {
    let mut acc = [0u64; 4];
    for i in (0..256).rev() {
        acc = sc_add(acc, acc);
        let sum = sc_add(acc, a);
        acc = sc_select(acc, sum, (b[i / 64] >> (i % 64)) & 1);
    }
    acc
}

/// Reduce a little-endian integer of at most 64 bytes modulo L.
fn sc_reduce(bytes: &[u8]) -> Sc {
    debug_assert!(bytes.len() <= 64);
    let mut acc = [0u64; 4];
    for i in (0..bytes.len() * 8).rev() {
        let bit = u64::from((bytes[i / 8] >> (i % 8)) & 1);
        // acc = 2 * acc + bit, below 2L
        let mut r = [0u64; 4];
        let mut carry = bit;
        for j in 0..4 {
            r[j] = (acc[j] << 1) | carry;
            carry = acc[j] >> 63;
        }
        acc = cond_sub_l(r);
    }
    acc
}

fn sc_to_bytes(s: Sc) -> [u8; 32] {
    let mut o = [0u8; 32];
    for i in 0..4 {
        o[8 * i..8 * i + 8].copy_from_slice(&s[i].to_le_bytes());
    }
    o
}

fn sc_from_bytes(b: &[u8; 32]) -> Sc {
    let mut s = [0u64; 4];
    for i in 0..4 {
        s[i] = u64::from_le_bytes([
            b[8 * i],
            b[8 * i + 1],
            b[8 * i + 2],
            b[8 * i + 3],
            b[8 * i + 4],
            b[8 * i + 5],
            b[8 * i + 6],
            b[8 * i + 7],
        ]);
    }
    s
}

/// True when the 32-byte little-endian integer is below L.
fn is_canonical_scalar(b: &[u8; 32]) -> bool {
    let s = sc_from_bytes(b);
    let mut borrow = 0u64;
    for i in 0..4 {
        let (a, b1) = s[i].overflowing_sub(L[i]);
        let (_, b2) = a.overflowing_sub(borrow);
        borrow = u64::from(b1 | b2);
    }
    borrow == 1
}

fn expand_seed(seed: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    let h = Sha512::digest(seed);
    let mut a = [0u8; 32];
    a.copy_from_slice(&h[..32]);
    a[0] &= 248;
    a[31] &= 127;
    a[31] |= 64;
    let mut prefix = [0u8; 32];
    prefix.copy_from_slice(&h[32..]);
    (a, prefix)
}

/// The public key for a 32-byte secret seed.
pub fn public_key(seed: &[u8; 32]) -> [u8; 32] {
    let (mut a, mut prefix) = expand_seed(seed);
    let pk = Point::base().mul(&a).encode();
    ct::wipe(&mut a);
    ct::wipe(&mut prefix);
    pk
}

/// Sign `msg` (RFC 8032 section 5.1.6). Deterministic.
pub fn sign(seed: &[u8; 32], msg: &[u8]) -> [u8; 64] {
    let (mut a, mut prefix) = expand_seed(seed);
    let pk = Point::base().mul(&a).encode();
    let mut hr = Sha512::new();
    hr.update(&prefix);
    hr.update(msg);
    let r = sc_reduce(&hr.finalize());
    let r_bytes = sc_to_bytes(r);
    let big_r = Point::base().mul(&r_bytes).encode();
    let mut hk = Sha512::new();
    hk.update(&big_r);
    hk.update(&pk);
    hk.update(msg);
    let k = sc_reduce(&hk.finalize());
    let s = sc_add(r, sc_mul(k, sc_reduce(&a)));
    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&big_r);
    sig[32..].copy_from_slice(&sc_to_bytes(s));
    ct::wipe(&mut a);
    ct::wipe(&mut prefix);
    sig
}

/// Strict verification; see the module documentation for exactly what is rejected.
pub fn verify(pk: &[u8; 32], msg: &[u8], sig: &[u8; 64]) -> Result<(), Error> {
    let mut r_bytes = [0u8; 32];
    r_bytes.copy_from_slice(&sig[..32]);
    let mut s_bytes = [0u8; 32];
    s_bytes.copy_from_slice(&sig[32..]);
    if !is_canonical_scalar(&s_bytes) {
        return Err(Error::NonCanonicalScalar);
    }
    let a = Point::decode(pk)?;
    if a.is_small_order() {
        return Err(Error::SmallOrderPoint);
    }
    let r = Point::decode(&r_bytes)?;
    if r.is_small_order() {
        return Err(Error::SmallOrderPoint);
    }
    let mut hk = Sha512::new();
    hk.update(&r_bytes);
    hk.update(pk);
    hk.update(msg);
    let k = sc_to_bytes(sc_reduce(&hk.finalize()));
    let sb = Point::base().mul(&s_bytes);
    let ka = a.mul(&k);
    let check = sb.add(&ka.neg()).encode();
    if check == r_bytes {
        Ok(())
    } else {
        Err(Error::BadSignature)
    }
}

/// Internals exposed for the constant-recomputation tests.
#[doc(hidden)]
pub mod internals {
    use super::*;

    pub fn d_bytes() -> [u8; 32] {
        D.to_bytes()
    }
    pub fn sqrt_m1_bytes() -> [u8; 32] {
        SQRT_M1.to_bytes()
    }
    pub fn base_encoding() -> [u8; 32] {
        Point::base().encode()
    }
    /// True when [L]B is the identity.
    pub fn l_times_base_is_identity() -> bool {
        Point::base()
            .mul(&super::sc_to_bytes(super::L))
            .is_identity()
    }
    /// True when the base point satisfies -x^2 + y^2 = 1 + d x^2 y^2.
    pub fn base_on_curve() -> bool {
        let (x2, y2) = (BX.square(), BY.square());
        y2.sub(x2).ct_eq(Fe::ONE.add(D.mul(x2).mul(y2))) == 1
    }
    pub fn d2_is_twice_d() -> bool {
        D2.ct_eq(D.add(D)) == 1
    }
    pub fn sqrt_m1_squares_to_minus_one() -> bool {
        SQRT_M1.square().ct_eq(Fe::ONE.neg()) == 1
    }
    /// -121665 / 121666 recomputed with the field inversion.
    pub fn d_recomputed_matches() -> bool {
        let n = Fe::ONE.mul_small(121665).neg();
        let den = Fe::ONE.mul_small(121666);
        n.mul(den.invert()).ct_eq(D) == 1
    }
    /// [8]P is the identity for the given encoding.
    pub fn is_small_order_encoding(b: &[u8; 32]) -> Result<bool, crate::Error> {
        Ok(Point::decode(b)?.is_small_order())
    }
    pub fn reduce_mod_l(bytes: &[u8]) -> [u8; 32] {
        super::sc_to_bytes(super::sc_reduce(bytes))
    }
    pub fn mul_mod_l(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] {
        super::sc_to_bytes(super::sc_mul(super::sc_reduce(a), super::sc_reduce(b)))
    }
}
