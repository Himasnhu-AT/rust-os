//! X25519 Diffie-Hellman (RFC 7748 section 5). Montgomery ladder with mask-based swaps: no
//! branch or memory index depends on the scalar.

use crate::Error;
use crate::fe25519::Fe;

/// The u-coordinate of the base point (9).
pub const BASEPOINT: [u8; 32] = {
    let mut b = [0u8; 32];
    b[0] = 9;
    b
};

fn ladder(scalar: &[u8; 32], u: &[u8; 32]) -> [u8; 32] {
    let mut k = *scalar;
    k[0] &= 248;
    k[31] &= 127;
    k[31] |= 64;
    let x1 = Fe::from_bytes(u); // masks bit 255 and reduces non-canonical values
    let mut x2 = Fe::ONE;
    let mut z2 = Fe::ZERO;
    let mut x3 = x1;
    let mut z3 = Fe::ONE;
    let mut swap = 0u64;
    for t in (0..255).rev() {
        let kt = u64::from((k[t / 8] >> (t % 8)) & 1);
        swap ^= kt;
        Fe::cswap(&mut x2, &mut x3, swap);
        Fe::cswap(&mut z2, &mut z3, swap);
        swap = kt;
        let a = x2.add(z2);
        let aa = a.square();
        let b = x2.sub(z2);
        let bb = b.square();
        let e = aa.sub(bb);
        let c = x3.add(z3);
        let d = x3.sub(z3);
        let da = d.mul(a);
        let cb = c.mul(b);
        x3 = da.add(cb).square();
        z3 = x1.mul(da.sub(cb).square());
        x2 = aa.mul(bb);
        z2 = e.mul(aa.add(e.mul_small(121665)));
    }
    Fe::cswap(&mut x2, &mut x3, swap);
    Fe::cswap(&mut z2, &mut z3, swap);
    crate::ct::wipe(&mut k);
    x2.mul(z2.invert()).to_bytes()
}

/// X25519(scalar, u). Returns `Error::ZeroSharedSecret` when the result is all zero (the peer's
/// `u` has small order), as RFC 7748 section 6.1 says to check; the check does not branch before
/// the whole result is known. The top bit of `u` is ignored and non-canonical `u` is reduced, as
/// the RFC requires.
pub fn x25519(scalar: &[u8; 32], u: &[u8; 32]) -> Result<[u8; 32], Error> {
    let out = ladder(scalar, u);
    let mut acc = 0u8;
    for b in out {
        acc |= b;
    }
    if core::hint::black_box(acc) == 0 {
        return Err(Error::ZeroSharedSecret);
    }
    Ok(out)
}

/// The public key for `scalar`: X25519(scalar, 9).
pub fn x25519_base(scalar: &[u8; 32]) -> [u8; 32] {
    ladder(scalar, &BASEPOINT)
}
