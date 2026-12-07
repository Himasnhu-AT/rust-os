//! X25519: RFC 7748 vectors, oracle table, low-order points.
mod common;
use common::*;
use crypto::Error;
use crypto::x25519::{BASEPOINT, x25519, x25519_base};

#[test]
fn rfc7748_5_2() {
    assert_eq!(
        x25519(
            &arr("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4"),
            &arr("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c")
        )
        .unwrap()
        .to_vec(),
        hex("c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552")
    );
    assert_eq!(
        x25519(
            &arr("4b66e9d4d1b4673c5ad22691957d6af5c11b6421e0ea01d42ca4169e7918ba0d"),
            &arr("e5210f12786811d3f4b7959d0538ae2c31dbe7106fc03c3efc4cd549c715a493")
        )
        .unwrap()
        .to_vec(),
        hex("95cbde9476e8907d7aade45cb4b873f88b595a68799fa152e6f8f7647aac7957")
    );
}

/// RFC 7748 5.2: k = u = 9, then repeatedly (k, u) = (X25519(k, u), k).
fn iterate(n: u32) -> [u8; 32] {
    let mut k = BASEPOINT;
    let mut u = BASEPOINT;
    for _ in 0..n {
        let nk = x25519(&k, &u).unwrap();
        u = k;
        k = nk;
    }
    k
}

#[test]
fn rfc7748_iterated_1_and_1000() {
    assert_eq!(
        iterate(1).to_vec(),
        hex("422c8e7a6227d7bca1350b3e2bb7279f7897b87bb6854b783c60e80311ae3079")
    );
    assert_eq!(
        iterate(1000).to_vec(),
        hex("684cf59ba83309552800ef566f2f4d3c1c3887c49360e3875f2eb94d99532c51")
    );
}

#[test]
fn rfc7748_6_1_diffie_hellman() {
    let a: [u8; 32] = arr("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let b: [u8; 32] = arr("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
    let ap = x25519_base(&a);
    let bp = x25519_base(&b);
    assert_eq!(
        ap.to_vec(),
        hex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a")
    );
    assert_eq!(
        bp.to_vec(),
        hex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f")
    );
    let s1 = x25519(&a, &bp).unwrap();
    let s2 = x25519(&b, &ap).unwrap();
    assert_eq!(s1, s2);
    assert_eq!(
        s1.to_vec(),
        hex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742")
    );
}

#[test]
fn oracle_table() {
    for (i, (k, u, want)) in oracle::X25519.iter().enumerate() {
        assert_eq!(
            x25519(&arr(k), &arr(u)).unwrap().to_vec(),
            hex(want),
            "case {i}"
        );
    }
    for (i, (k, want)) in oracle::X25519_BASE.iter().enumerate() {
        assert_eq!(x25519_base(&arr(k)).to_vec(), hex(want), "base case {i}");
        assert_eq!(x25519(&arr(k), &BASEPOINT).unwrap(), x25519_base(&arr(k)));
    }
}

#[test]
fn top_bit_ignored_and_noncanonical_u_reduced() {
    let k: [u8; 32] = arr("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4");
    let mut u9 = BASEPOINT;
    let want = x25519(&k, &u9).unwrap();
    u9[31] |= 0x80;
    assert_eq!(x25519(&k, &u9).unwrap(), want, "bit 255 is masked");
    // u = p + 9 = 2^255 - 10: non-canonical encoding of 9.
    let mut nc = [0xffu8; 32];
    nc[0] = 0xf6;
    nc[31] = 0x7f;
    assert_eq!(x25519(&k, &nc).unwrap(), want, "non-canonical u is reduced");
}

fn low_order_points() -> Vec<[u8; 32]> {
    let p_minus_1 = {
        let mut b = [0xffu8; 32];
        b[0] = 0xec;
        b[31] = 0x7f;
        b
    };
    let p = {
        let mut b = p_minus_1;
        b[0] = 0xed;
        b
    };
    let p_plus_1 = {
        let mut b = p_minus_1;
        b[0] = 0xee;
        b
    };
    let mut one = [0u8; 32];
    one[0] = 1;
    vec![
        [0u8; 32],
        one,
        p_minus_1,
        p,
        p_plus_1,
        arr("e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800"),
        arr("5f9c95bca3508c24b1d0b1559c83ef5b04445cc4581c8e86d8224eddd09f1157"),
    ]
}

/// Each point of order dividing 8 must make X25519 fail for every scalar: the test fails if one of
/// the constants is wrong (a wrong constant would simply succeed).
#[test]
fn low_order_points_are_rejected() {
    let scalars: [[u8; 32]; 4] = [
        arr("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4"),
        arr("4b66e9d4d1b4673c5ad22691957d6af5c11b6421e0ea01d42ca4169e7918ba0d"),
        [0xff; 32],
        [0u8; 32],
    ];
    for (i, pt) in low_order_points().iter().enumerate() {
        for k in &scalars {
            assert_eq!(
                x25519(k, pt),
                Err(Error::ZeroSharedSecret),
                "low-order point {i}"
            );
            let mut hi = *pt;
            hi[31] |= 0x80;
            assert_eq!(
                x25519(k, &hi),
                Err(Error::ZeroSharedSecret),
                "low-order point {i} with bit 255"
            );
        }
    }
}

#[test]
#[ignore = "1,000,000 iterations (RFC 7748 5.2); run with --ignored"]
fn rfc7748_iterated_million() {
    // Expected values from an independent implementation (x25519-dalek), which also reproduces
    // the 1 and 1000 iteration values of the RFC.
    assert_eq!(iterate(1).to_vec(), hex(oracle::X25519_ITER[0]));
    assert_eq!(iterate(1000).to_vec(), hex(oracle::X25519_ITER[1]));
    assert_eq!(iterate(1_000_000).to_vec(), hex(oracle::X25519_ITER[2]));
}
