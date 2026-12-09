//! AES and AES-GCM: FIPS 197, McGrew-Viega (the GCM spec's test cases), oracle table, tamper tests.
mod common;
use common::*;
use crypto::Error;
use crypto::aes::Aes;
use crypto::aes_gcm::AesGcm;

#[test]
fn fips197_block_vectors() {
    let pt: [u8; 16] = arr("00112233445566778899aabbccddeeff");
    let k128: [u8; 16] = core::array::from_fn(|i| i as u8);
    let mut b = pt;
    Aes::new_128(&k128).encrypt_block(&mut b);
    assert_eq!(b.to_vec(), hex("69c4e0d86a7b0430d8cdb78070b4c55a"));
    let k256: [u8; 32] = core::array::from_fn(|i| i as u8);
    let mut b = pt;
    Aes::new_256(&k256).encrypt_block(&mut b);
    assert_eq!(b.to_vec(), hex("8ea2b7ca516745bfeafc49904b496089"));
}

#[test]
fn key_expansion_appendix_a1() {
    // FIPS 197 A.1: key 2b7e1516..., plaintext of the B example (3243f6a8...) gives 3925841d...
    let k: [u8; 16] = arr("2b7e151628aed2a6abf7158809cf4f3c");
    let mut b: [u8; 16] = arr("3243f6a8885a308d313198a2e0370734");
    Aes::new_128(&k).encrypt_block(&mut b);
    assert_eq!(b.to_vec(), hex("3925841d02dc09fbdc118597196a0b32"));
}

const P60: &str = "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39";
const P64: &str = "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255";
const A20: &str = "feedfacedeadbeeffeedfacedeadbeefabaddad2";
const IV6: &str = "9313225df88406e555909c5aff5269aa6a7a9538534f7da1e4c303d2a318a728c3c0c95156809539fcf0e2429a6b525416aedbf5a0de6a57a637b39b";

struct Case {
    key: &'static str,
    iv: &'static str,
    aad: &'static str,
    pt: &'static str,
    ct_prefix: &'static str,
    tag: &'static str,
}

fn gcm_for(key: &[u8]) -> AesGcm {
    match key.len() {
        16 => AesGcm::new_128(&arr_from(key)),
        32 => AesGcm::new_256(&arr_from(key)),
        n => panic!("key length {n}"),
    }
}
fn arr_from<const N: usize>(k: &[u8]) -> [u8; N] {
    let mut a = [0u8; N];
    a.copy_from_slice(k);
    a
}

const K128: &str = "feffe9928665731c6d6a8f9467308308";
const K256: &str = "feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308";

/// NIST / McGrew-Viega test cases 1 to 6 (AES-128) and 13 to 18 (AES-256). Cases 7 to 12 are
/// AES-192, which this crate does not implement.
fn cases() -> Vec<Case> {
    vec![
        Case {
            key: "00000000000000000000000000000000",
            iv: "000000000000000000000000",
            aad: "",
            pt: "",
            ct_prefix: "",
            tag: "58e2fccefa7e3061367f1d57a4e7455a",
        },
        Case {
            key: "00000000000000000000000000000000",
            iv: "000000000000000000000000",
            aad: "",
            pt: "00000000000000000000000000000000",
            ct_prefix: "0388dace60b6a392f328c2b971b2fe78",
            tag: "ab6e47d42cec13bdf53a67b21257bddf",
        },
        Case {
            key: K128,
            iv: "cafebabefacedbaddecaf888",
            aad: "",
            pt: P64,
            ct_prefix: "42831ec2217774244b7221b784d0d49c",
            tag: "4d5c2af327cd64a62cf35abd2ba6fab4",
        },
        Case {
            key: K128,
            iv: "cafebabefacedbaddecaf888",
            aad: A20,
            pt: P60,
            ct_prefix: "42831ec2217774244b7221b784d0d49c",
            tag: "5bc94fbc3221a5db94fae95ae7121a47",
        },
        Case {
            key: K128,
            iv: "cafebabefacedbad",
            aad: A20,
            pt: P60,
            ct_prefix: "61353b4c2806934a777ff51fa22a4755",
            tag: "3612d2e79e3b0785561be14aaca2fccb",
        },
        Case {
            key: K128,
            iv: IV6,
            aad: A20,
            pt: P60,
            ct_prefix: "8ce24998625615b603a033aca13fb894",
            tag: "619cc5aefffe0bfa462af43c1699d050",
        },
        Case {
            key: "0000000000000000000000000000000000000000000000000000000000000000",
            iv: "000000000000000000000000",
            aad: "",
            pt: "",
            ct_prefix: "",
            tag: "530f8afbc74536b9a963b4f1c4cb738b",
        },
        Case {
            key: "0000000000000000000000000000000000000000000000000000000000000000",
            iv: "000000000000000000000000",
            aad: "",
            pt: "00000000000000000000000000000000",
            ct_prefix: "cea7403d4d606b6e074ec5d3baf39d18",
            tag: "d0d1c8a799996bf0265b98b5d48ab919",
        },
        Case {
            key: K256,
            iv: "cafebabefacedbaddecaf888",
            aad: "",
            pt: P64,
            ct_prefix: "522dc1f099567d07f47f37a32a84427d",
            tag: "b094dac5d93471bdec1a502270e3cc6c",
        },
        Case {
            key: K256,
            iv: "cafebabefacedbaddecaf888",
            aad: A20,
            pt: P60,
            ct_prefix: "522dc1f099567d07f47f37a32a84427d",
            tag: "76fc6ece0f4e1768cddf8853bb2d551b",
        },
        Case {
            key: K256,
            iv: "cafebabefacedbad",
            aad: A20,
            pt: P60,
            ct_prefix: "c3762df1ca787d32ae47c13bf19844cb",
            tag: "3a337dbf46a792c45e454913fe2ea8f2",
        },
        Case {
            key: K256,
            iv: IV6,
            aad: A20,
            pt: P60,
            ct_prefix: "5a8def2f0c9e53f1f75d7853659e2a20",
            tag: "a44a8266ee1c8eb0c8b5d4cf5ae9f19a",
        },
    ]
}

#[test]
fn nist_test_cases_seal_and_open() {
    for (n, c) in cases().iter().enumerate() {
        let (key, iv, aad, pt) = (hex(c.key), hex(c.iv), hex(c.aad), hex(c.pt));
        let g = gcm_for(&key);
        let mut buf = pt.clone();
        let tag = g.seal_iv(&iv, &aad, &mut buf).unwrap();
        assert_eq!(tag.to_vec(), hex(c.tag), "case index {n}: tag");
        assert!(
            buf.starts_with(&hex(c.ct_prefix)),
            "case index {n}: ciphertext"
        );
        g.open_iv(&iv, &aad, &mut buf, &tag).unwrap();
        assert_eq!(buf, pt);
    }
}

#[test]
fn oracle_tables() {
    for (table, ks) in [(oracle::GCM128, 16), (oracle::GCM256, 32)] {
        for (i, (k, n, a, pt, ct, tag)) in table.iter().enumerate() {
            let key = hex(k);
            assert_eq!(key.len(), ks);
            let g = gcm_for(&key);
            let (n, a, pt, ct, tag) = (arr::<12>(n), hex(a), hex(pt), hex(ct), arr::<16>(tag));
            let mut buf = pt.clone();
            assert_eq!(g.seal(&n, &a, &mut buf).unwrap(), tag, "key {ks} case {i}");
            assert_eq!(buf, ct);
            g.open(&n, &a, &mut buf, &tag).unwrap();
            assert_eq!(buf, pt);
        }
    }
}

#[test]
fn tamper_every_bit() {
    let g = AesGcm::new_128(&arr("feffe9928665731c6d6a8f9467308308"));
    let nonce: [u8; 12] = arr("cafebabefacedbaddecaf888");
    flip_everything(&g, &nonce, &hex(A20), &hex(P60));
    flip_everything(&g, &nonce, &[], &[]);
    let g = AesGcm::new_256(&arr(K256));
    flip_everything(&g, &nonce, b"hdr", &[0x55; 33]);
}

#[test]
fn bad_iv_and_wrong_key() {
    let g = AesGcm::new_128(&[1; 16]);
    let mut b = [0u8; 4];
    assert_eq!(g.seal_iv(&[], b"", &mut b), Err(Error::BadLength));
    let tag = g.seal_iv(&[9; 12], b"", &mut b).unwrap();
    assert_eq!(
        AesGcm::new_128(&[2; 16]).open_iv(&[9; 12], b"", &mut b, &tag),
        Err(Error::AuthFailed)
    );
    // A different IV length with the same leading bytes is a different IV.
    assert_eq!(
        g.open_iv(&[9; 13], b"", &mut b, &tag),
        Err(Error::AuthFailed)
    );
}
