//! ChaCha20, Poly1305 and the AEAD: RFC 8439 vectors, oracle tables, tamper tests.
mod common;
use common::*;
use crypto::Error;
use crypto::chacha20;
use crypto::chacha20poly1305::ChaCha20Poly1305;
use crypto::poly1305::Poly1305;

const RFC_PT: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";

fn rfc() -> (ChaCha20Poly1305, [u8; 12], Vec<u8>) {
    let key: [u8; 32] = arr("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
    (
        ChaCha20Poly1305::new(&key),
        arr("070000004041424344454647"),
        hex("50515253c0c1c2c3c4c5c6c7"),
    )
}

#[test]
fn rfc8439_aead_2_8_2() {
    let (c, nonce, aad) = rfc();
    let mut buf = RFC_PT.to_vec();
    let tag = c.seal(&nonce, &aad, &mut buf).unwrap();
    assert_eq!(tag.to_vec(), hex("1ae10b594f09e26a7e902ecbd0600691"));
    assert_eq!(&buf[..16], &hex("d31a8d34648e60db7b86afbc53ef7ec2")[..]);
    c.open(&nonce, &aad, &mut buf, &tag).unwrap();
    assert_eq!(buf, RFC_PT);
}

#[test]
fn rfc8439_poly1305_2_5_2() {
    let key: [u8; 32] = arr("85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b");
    assert_eq!(
        Poly1305::mac(&key, b"Cryptographic Forum Research Group").to_vec(),
        hex("a8061dc1305136c6c22b8baf0c0127a9")
    );
}

#[test]
fn rfc8439_poly1305_key_generation_2_6_2() {
    let key: [u8; 32] = arr("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
    let b = chacha20::block(&key, 0, &arr("000000000001020304050607"));
    assert_eq!(
        b[..32].to_vec(),
        hex("8ad5a08b905f81cc815040274ab29471a833b637e3fd0da508dbb8e2fdd1a646")
    );
}

#[test]
fn chacha20_block_rfc8439_2_3_2() {
    let key: [u8; 32] = core::array::from_fn(|i| i as u8);
    let b = chacha20::block(&key, 1, &arr("000000090000004a00000000"));
    assert_eq!(&b[..16], &hex("10f1e7e4d13b5915500fdd1fa32071c4")[..]);
}

#[test]
fn chacha20_openssl_keystream() {
    for (key, ctr, nonce, ks) in py::CHACHA20 {
        let (key, nonce, ks) = (arr::<32>(key), arr::<12>(nonce), hex(ks));
        let mut z = vec![0u8; 128];
        assert!(chacha20::xor_stream(&key, *ctr, &nonce, &mut z));
        assert_eq!(z, ks);
    }
}

#[test]
fn chacha20_counter_wrap_is_refused() {
    let key = [3u8; 32];
    let n = [0u8; 12];
    let mut d = [0u8; 64];
    assert!(
        chacha20::xor_stream(&key, u32::MAX, &n, &mut d),
        "one block at the last counter is fine"
    );
    let mut e = [9u8; 65];
    assert!(!chacha20::xor_stream(&key, u32::MAX, &n, &mut e));
    assert_eq!(e, [9u8; 65], "refused without touching the data");
}

#[test]
fn poly1305_tables_and_streaming() {
    for (i, (k, m, t)) in py::POLY1305.iter().enumerate() {
        let (k, m, t) = (arr::<32>(k), hex(m), hex(t));
        assert_eq!(Poly1305::mac(&k, &m).to_vec(), t, "case {i}");
        for split in 0..=m.len() {
            let mut p = Poly1305::new(&k);
            p.update(&m[..split]);
            p.update(&m[split..]);
            assert_eq!(p.finalize().to_vec(), t, "case {i} split {split}");
        }
    }
}

#[test]
fn aead_oracle_table() {
    for (i, (k, n, a, pt, ct, tag)) in oracle::CHACHA_AEAD.iter().enumerate() {
        let c = ChaCha20Poly1305::new(&arr(k));
        let (n, a, pt, ct, tag) = (arr::<12>(n), hex(a), hex(pt), hex(ct), arr::<16>(tag));
        let mut buf = pt.clone();
        assert_eq!(c.seal(&n, &a, &mut buf).unwrap(), tag, "case {i}");
        assert_eq!(buf, ct);
        c.open(&n, &a, &mut buf, &tag).unwrap();
        assert_eq!(buf, pt);
    }
}

#[test]
fn tamper_every_bit() {
    let (c, nonce, aad) = rfc();
    flip_everything(&c, &nonce, &aad, RFC_PT);
    flip_everything(&c, &nonce, &[], b"");
    flip_everything(&c, &nonce, b"x", &[0u8; 65]);
}

#[test]
fn wrong_key_fails() {
    let (c, nonce, aad) = rfc();
    let mut buf = RFC_PT.to_vec();
    let tag = c.seal(&nonce, &aad, &mut buf).unwrap();
    let c2 = ChaCha20Poly1305::new(&[0u8; 32]);
    assert_eq!(
        c2.open(&nonce, &aad, &mut buf, &tag),
        Err(Error::AuthFailed)
    );
}

#[test]
fn roundtrip_all_small_lengths() {
    let c = ChaCha20Poly1305::new(&[0x42; 32]);
    for l in 0..=200usize {
        let pt: Vec<u8> = (0..l).map(|i| (i * 7) as u8).collect();
        let mut b = pt.clone();
        let tag = c.seal(&[l as u8; 12], b"aad", &mut b).unwrap();
        if l > 0 {
            assert_ne!(b, pt);
        }
        c.open(&[l as u8; 12], b"aad", &mut b, &tag).unwrap();
        assert_eq!(b, pt);
    }
}
