//! Ed25519: RFC 8032 vectors, oracle table, strictness tests, constants and scalar arithmetic.
mod common;
use common::*;
use crypto::Error;
use crypto::ed25519::{internals, public_key, sign, verify};

#[test]
fn rfc8032_section_7_1() {
    let cases = [
        (
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
            "",
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        ),
        (
            "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
            "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
            "72",
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        ),
    ];
    for (sk, pk, msg, sig) in cases {
        let (sk, msg) = (arr::<32>(sk), hex(msg));
        assert_eq!(public_key(&sk).to_vec(), hex(pk));
        assert_eq!(sign(&sk, &msg).to_vec(), hex(sig));
        assert_eq!(verify(&arr(pk), &msg, &arr(sig)), Ok(()));
    }
}

#[test]
fn oracle_table() {
    for (i, (sk, pk, msg, sig)) in oracle::ED25519.iter().enumerate() {
        let (sk, pk, msg, sig) = (arr::<32>(sk), arr::<32>(pk), hex(msg), arr::<64>(sig));
        assert_eq!(public_key(&sk), pk, "case {i}");
        assert_eq!(sign(&sk, &msg), sig, "case {i}");
        assert_eq!(verify(&pk, &msg, &sig), Ok(()), "case {i}");
    }
}

fn sample() -> ([u8; 32], [u8; 64], Vec<u8>) {
    let (_, pk, msg, sig) = oracle::ED25519[3];
    (arr(pk), arr(sig), hex(msg))
}

#[test]
fn every_bit_flip_fails() {
    let (pk, sig, msg) = sample();
    assert!(!msg.is_empty());
    for bit in 0..512 {
        let mut s = sig;
        s[bit / 8] ^= 1 << (bit % 8);
        assert!(verify(&pk, &msg, &s).is_err(), "sig bit {bit}");
    }
    for bit in 0..256 {
        let mut p = pk;
        p[bit / 8] ^= 1 << (bit % 8);
        assert!(verify(&p, &msg, &sig).is_err(), "pk bit {bit}");
    }
    for bit in 0..msg.len() * 8 {
        let mut m = msg.clone();
        m[bit / 8] ^= 1 << (bit % 8);
        assert_eq!(
            verify(&pk, &m, &sig),
            Err(Error::BadSignature),
            "msg bit {bit}"
        );
    }
}

const L_BYTES: &str = "edd3f55c1a631258d69cf7a2def9de1400000000000000000000000000000010";

fn add_bytes(a: &[u8], b: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let mut carry = 0u16;
    for i in 0..32 {
        let s = u16::from(a[i]) + u16::from(b[i]) + carry;
        out[i] = s as u8;
        carry = s >> 8;
    }
    assert_eq!(carry, 0);
    out
}

#[test]
fn non_canonical_s_is_rejected() {
    let (pk, sig, msg) = sample();
    assert_eq!(verify(&pk, &msg, &sig), Ok(()));
    // S + L is the same group element but a different encoding: malleability, must be refused.
    let mut mall = sig;
    mall[32..].copy_from_slice(&add_bytes(&sig[32..], &hex(L_BYTES)));
    assert_eq!(verify(&pk, &msg, &mall), Err(Error::NonCanonicalScalar));
    // S = L itself, and S = 2^256 - 1.
    let mut s_l = sig;
    s_l[32..].copy_from_slice(&hex(L_BYTES));
    assert_eq!(verify(&pk, &msg, &s_l), Err(Error::NonCanonicalScalar));
    let mut s_max = sig;
    s_max[32..].fill(0xff);
    assert_eq!(verify(&pk, &msg, &s_max), Err(Error::NonCanonicalScalar));
    // S = L - 1 is canonical (and simply wrong).
    let mut lm1 = hex(L_BYTES);
    lm1[0] -= 1;
    let mut s_ok = sig;
    s_ok[32..].copy_from_slice(&lm1);
    assert_eq!(verify(&pk, &msg, &s_ok), Err(Error::BadSignature));
}

fn small_order_encodings() -> Vec<[u8; 32]> {
    let mut v = vec![
        arr("0100000000000000000000000000000000000000000000000000000000000000"), // identity
        arr("ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f"), // order 2: y = -1
        arr("0000000000000000000000000000000000000000000000000000000000000000"), // order 4: y = 0
        arr("0000000000000000000000000000000000000000000000000000000000000080"), // order 4, other x
        arr("c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a"), // order 8
        arr("26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05"), // order 8
        arr("c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa"), // order 8, other sign
        arr("26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc85"), // order 8, other sign
    ];
    v.dedup();
    v
}

#[test]
fn small_order_points_are_recognised() {
    for (i, e) in small_order_encodings().iter().enumerate() {
        assert_eq!(
            internals::is_small_order_encoding(e),
            Ok(true),
            "encoding {i}"
        );
    }
    // The base point and a real public key are not small order.
    assert_eq!(
        internals::is_small_order_encoding(&arr(
            "5866666666666666666666666666666666666666666666666666666666666666"
        )),
        Ok(false)
    );
    assert_eq!(internals::is_small_order_encoding(&sample().0), Ok(false));
}

#[test]
fn small_order_public_key_or_r_is_rejected() {
    let (pk, sig, msg) = sample();
    for (i, e) in small_order_encodings().iter().enumerate() {
        // small-order public key
        assert_eq!(verify(e, &msg, &sig), Err(Error::SmallOrderPoint), "pk {i}");
        // small-order R with the real key
        let mut s = sig;
        s[..32].copy_from_slice(e);
        assert_eq!(verify(&pk, &msg, &s), Err(Error::SmallOrderPoint), "R {i}");
    }
    // The classic forgery: identity key, R = identity, S = 0 verifies under a lax verifier.
    let mut forged = [0u8; 64];
    forged[0] = 1;
    assert_eq!(
        verify(&small_order_encodings()[0], b"anything", &forged),
        Err(Error::SmallOrderPoint)
    );
}

#[test]
fn non_canonical_and_invalid_encodings_are_rejected() {
    let mut p_enc = [0xffu8; 32];
    p_enc[0] = 0xed;
    p_enc[31] = 0x7f; // y = p (would reduce to 0)
    let mut p1_enc = p_enc;
    p1_enc[0] = 0xee; // y = p + 1 (would reduce to the identity)
    let mut all_ff = [0xffu8; 32];
    all_ff[31] = 0xff;
    let identity_neg =
        arr::<32>("0100000000000000000000000000000000000000000000000000000000000080"); // x = 0 with sign bit
    let minus_one_neg =
        arr::<32>("ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"); // y = -1, x = 0, sign bit
    for (i, e) in [p_enc, p1_enc, all_ff, identity_neg, minus_one_neg]
        .iter()
        .enumerate()
    {
        assert_eq!(
            internals::is_small_order_encoding(e),
            Err(Error::InvalidEncoding),
            "encoding {i}"
        );
        let (pk, sig, msg) = sample();
        assert_eq!(verify(e, &msg, &sig), Err(Error::InvalidEncoding), "pk {i}");
        let mut s = sig;
        s[..32].copy_from_slice(e);
        assert_eq!(verify(&pk, &msg, &s), Err(Error::InvalidEncoding), "R {i}");
    }
    // Some small y values are not on the curve (no square root of x^2); the loop fails if none is.
    let mut off_curve = 0;
    for y in 2u8..40 {
        let mut e = [0u8; 32];
        e[0] = y;
        if internals::is_small_order_encoding(&e) == Err(Error::InvalidEncoding) {
            off_curve += 1;
        }
    }
    assert!(
        off_curve > 5,
        "expected roughly half of small y to be off the curve, got {off_curve}"
    );
}

#[test]
fn constants_are_recomputed() {
    assert!(internals::d_recomputed_matches(), "d = -121665/121666");
    assert!(internals::d2_is_twice_d());
    assert!(internals::sqrt_m1_squares_to_minus_one());
    assert!(internals::base_on_curve());
    assert_eq!(
        internals::base_encoding().to_vec(),
        hex("5866666666666666666666666666666666666666666666666666666666666666")
    );
    assert!(internals::l_times_base_is_identity(), "[L]B = identity");
    assert_eq!(
        internals::d_bytes().to_vec(),
        hex("a3785913ca4deb75abd841414d0a700098e879777940c78c73fe6f2bee6c0352")
    );
    assert_eq!(
        internals::sqrt_m1_bytes().to_vec(),
        hex("b0a00e4a271beec478e42fad0618432fa7d7fb3d99004d2b0bdfc14f8024832b")
    );
}

#[test]
fn scalar_arithmetic_matches_python() {
    for (i, (inp, want)) in sc::SC_REDUCE.iter().enumerate() {
        assert_eq!(
            internals::reduce_mod_l(&hex(inp)).to_vec(),
            hex(want),
            "reduce {i}"
        );
    }
    for (i, (a, b, want)) in sc::SC_MUL.iter().enumerate() {
        assert_eq!(
            internals::mul_mod_l(&arr(a), &arr(b)).to_vec(),
            hex(want),
            "mul {i}"
        );
    }
}

#[test]
fn sign_verify_roundtrip_many_lengths() {
    let sk = [0x5au8; 32];
    let pk = public_key(&sk);
    for l in [0usize, 1, 63, 64, 65, 127, 128, 129, 500] {
        let msg: Vec<u8> = (0..l).map(|i| i as u8).collect();
        let sig = sign(&sk, &msg);
        assert_eq!(sign(&sk, &msg), sig, "deterministic");
        assert_eq!(verify(&pk, &msg, &sig), Ok(()));
    }
}
