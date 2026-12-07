//! SHA-2, HMAC and HKDF against FIPS 180, RFC 4231, RFC 5869, RFC 8448 and Python hashlib/hmac.
mod common;
use common::*;
use crypto::hkdf;
use crypto::hmac::Hmac;
use crypto::sha2::{Sha256, Sha384, Sha512};
use crypto::{Error, Hash};

fn hx(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn stream<H: Hash>(data: &[u8], chunk: usize) -> Vec<u8> {
    let mut h = H::new();
    for c in data.chunks(chunk.max(1)) {
        h.update(c);
    }
    h.finalize().as_ref().to_vec()
}

#[test]
fn sha256_known_answers() {
    assert_eq!(
        hx(&Sha256::digest(b"")),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hx(&Sha256::digest(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hx(&Sha256::digest(
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
        )),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

#[test]
fn sha384_known_answers() {
    assert_eq!(
        hx(&Sha384::digest(b"abc")),
        "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"
    );
    assert_eq!(
        hx(&Sha384::digest(b"")),
        "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b"
    );
    assert_eq!(
        hx(&Sha384::digest(b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu")),
        "09330c33f71147e83d192fc782cd1b4753111b173b3b05d22fa08086e3b0f712fcc7c71a557e2db966c3e9fa91746039"
    );
}

#[test]
fn sha512_known_answers() {
    assert_eq!(
        hx(&Sha512::digest(b"abc")),
        "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
    );
    assert_eq!(
        hx(&Sha512::digest(b"")),
        "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
    );
}

#[test]
fn million_a() {
    let data = vec![b'a'; 1_000_000];
    assert_eq!(hx(&Sha256::digest(&data)), py::MILLION_A_SHA256);
    assert_eq!(hx(&Sha384::digest(&data)), py::MILLION_A_SHA384);
    assert_eq!(hx(&Sha512::digest(&data)), py::MILLION_A_SHA512);
    // The FIPS 180 example fed in awkward chunk sizes.
    assert_eq!(hx(&stream::<Sha256>(&data, 997)), py::MILLION_A_SHA256);
    assert_eq!(hx(&stream::<Sha512>(&data, 1)), py::MILLION_A_SHA512);
}

/// Digest of the concatenated digests of messages of length 0..=300: covers every padding case
/// (55/56/63/64 and 111/112/127/128 bytes) against Python hashlib.
#[test]
fn padding_boundaries_all_hashes() {
    fn dod<H: Hash>(chunk_mod: usize) -> Vec<u8> {
        let mut all = Vec::new();
        for i in 0..=300 {
            let m = pattern(i);
            let one = H::digest(&m);
            all.extend_from_slice(one.as_ref());
            assert_eq!(
                stream::<H>(&m, i % chunk_mod + 1),
                one.as_ref(),
                "streaming len {i}"
            );
        }
        H::digest(&all).as_ref().to_vec()
    }
    assert_eq!(hx(&dod::<Sha256>(7)), py::DOD_SHA256);
    assert_eq!(hx(&dod::<Sha384>(13)), py::DOD_SHA384);
    assert_eq!(hx(&dod::<Sha512>(130)), py::DOD_SHA512);
}

#[test]
fn clone_forks_state() {
    let mut a = Sha256::new();
    a.update(b"ab");
    let mut b = a.clone();
    a.update(b"c");
    b.update(b"d");
    assert_eq!(a.finalize(), Sha256::digest(b"abc"));
    assert_eq!(b.finalize(), Sha256::digest(b"abd"));
}

#[test]
fn hmac_rfc4231_and_python() {
    for (i, (k, d, e256, e384, e512)) in py::HMAC.iter().enumerate() {
        let (k, d) = (hex(k), hex(d));
        assert_eq!(hx(&Hmac::<Sha256>::mac(&k, &d)), *e256, "case {i} sha256");
        assert_eq!(hx(&Hmac::<Sha384>::mac(&k, &d)), *e384, "case {i} sha384");
        assert_eq!(hx(&Hmac::<Sha512>::mac(&k, &d)), *e512, "case {i} sha512");
        // streaming and verify
        let mut m = Hmac::<Sha256>::new(&k);
        for c in d.chunks(5) {
            m.update(c);
        }
        assert!(m.clone().verify(&hex(e256)));
        let mut bad = hex(e256);
        bad[0] ^= 1;
        assert!(!m.clone().verify(&bad));
        assert!(
            !m.clone().verify(&hex(e256)[..16]),
            "truncated tags are refused"
        );
        assert!(!m.verify(&[]));
    }
    // RFC 4231 test case 1 and 2, literal values.
    assert_eq!(
        hx(&Hmac::<Sha256>::mac(&[0x0b; 20], b"Hi There")),
        "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
    );
    assert_eq!(
        hx(&Hmac::<Sha512>::mac(&[0x0b; 20], b"Hi There")),
        "87aa7cdea5ef619d4ff0b4241a1d6cb02379f4e2ce4ec2787ad0b30545e17cdedaa833b7d6b8a702038b274eaea3f4e4be9d914eeb61f1702e696c203a126854"
    );
}

#[test]
fn hkdf_rfc5869_and_python() {
    for (i, (ikm, salt, info, l, p256, o256, p384, o384, p512, o512)) in py::HKDF.iter().enumerate()
    {
        let (ikm, salt, info) = (hex(ikm), hex(salt), hex(info));
        let mut out = vec![0u8; *l];
        let prk = hkdf::extract::<Sha256>(&salt, &ikm);
        assert_eq!(hx(&prk), *p256, "case {i}");
        hkdf::expand::<Sha256>(&prk, &info, &mut out).unwrap();
        assert_eq!(hx(&out), *o256, "case {i}");
        let prk = hkdf::extract::<Sha384>(&salt, &ikm);
        assert_eq!(hx(&prk), *p384);
        hkdf::expand::<Sha384>(&prk, &info, &mut out).unwrap();
        assert_eq!(hx(&out), *o384);
        let prk = hkdf::extract::<Sha512>(&salt, &ikm);
        assert_eq!(hx(&prk), *p512);
        hkdf::expand::<Sha512>(&prk, &info, &mut out).unwrap();
        assert_eq!(hx(&out), *o512);
    }
    // RFC 5869 A.1 literally.
    let prk = hkdf::extract::<Sha256>(&hex("000102030405060708090a0b0c"), &[0x0b; 22]);
    assert_eq!(
        hx(&prk),
        "077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5"
    );
    let mut okm = [0u8; 42];
    hkdf::expand::<Sha256>(&prk, &hex("f0f1f2f3f4f5f6f7f8f9"), &mut okm).unwrap();
    assert_eq!(
        hx(&okm),
        "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
    );
}

#[test]
fn hkdf_limits_are_errors() {
    let prk = [7u8; 32];
    let mut max = vec![0u8; 255 * 32];
    assert_eq!(hkdf::expand::<Sha256>(&prk, b"", &mut max), Ok(()));
    let mut over = vec![0u8; 255 * 32 + 1];
    assert_eq!(
        hkdf::expand::<Sha256>(&prk, b"", &mut over),
        Err(Error::OutputTooLong)
    );
    assert!(over.iter().all(|&b| b == 0), "nothing written on error");
    let mut o = [0u8; 8];
    assert_eq!(
        hkdf::expand::<Sha256>(&prk[..31], b"", &mut o),
        Err(Error::BadLength)
    );
    assert_eq!(
        hkdf::expand::<Sha384>(&prk, b"", &mut o),
        Err(Error::BadLength),
        "PRK shorter than SHA-384 output"
    );
    let mut max384 = vec![0u8; 255 * 48];
    assert_eq!(hkdf::expand::<Sha384>(&[1u8; 48], b"", &mut max384), Ok(()));
}

#[test]
fn tls13_expand_label_vectors() {
    // RFC 8448 section 3, "{server} extract secret early" and "derive secret for handshake".
    let early = hkdf::extract::<Sha256>(&[], &[0u8; 32]);
    assert_eq!(
        hx(&early),
        "33ad0a1c607ec03b09e6cd9893680ce210adf300aa1f2660e1b22e10f170f92a"
    );
    let derived = hkdf::derive_secret::<Sha256>(&early, b"derived", &Sha256::digest(b"")).unwrap();
    assert_eq!(
        hx(&derived),
        "6f2615a108c702c5678f54fc9dbab69716c076189c48250cebeac3576c3611ba"
    );
    for (i, (alg, sec, lab, ctx, l, want)) in py::EXPAND_LABEL.iter().enumerate() {
        let (sec, lab, ctx) = (hex(sec), hex(lab), hex(ctx));
        let mut out = vec![0u8; *l];
        match *alg {
            "sha256" => hkdf::expand_label::<Sha256>(&sec, &lab, &ctx, &mut out).unwrap(),
            "sha384" => hkdf::expand_label::<Sha384>(&sec, &lab, &ctx, &mut out).unwrap(),
            _ => unreachable!(),
        }
        assert_eq!(hx(&out), *want, "case {i}");
    }
}

#[test]
fn expand_label_limits() {
    let s = [1u8; 32];
    let mut o = [0u8; 16];
    assert_eq!(
        hkdf::expand_label::<Sha256>(&s, &[b'x'; 250], b"", &mut o),
        Err(Error::InputTooLong)
    );
    assert_eq!(
        hkdf::expand_label::<Sha256>(&s, b"k", &[0; 256], &mut o),
        Err(Error::InputTooLong)
    );
    let mut big = vec![0u8; 65536];
    assert!(hkdf::expand_label::<Sha256>(&s, b"k", b"", &mut big).is_err());
    assert!(hkdf::derive_secret::<Sha256>(&s, b"x", b"").is_ok());
}
