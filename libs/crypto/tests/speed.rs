//! Throughput report (not a test of correctness): `cargo test -p crypto --test speed -- --ignored --nocapture`.
use crypto::aes_gcm::AesGcm;
use crypto::chacha20poly1305::ChaCha20Poly1305;
use crypto::sha2::Sha256;
use crypto::{ed25519, x25519};
use std::time::Instant;

fn mbps(bytes: usize, f: impl FnOnce()) -> f64 {
    let t = Instant::now();
    f();
    bytes as f64 / t.elapsed().as_secs_f64() / 1e6
}

#[test]
#[ignore = "timing report"]
fn speed() {
    let mut buf = vec![0u8; 1 << 20];
    let n = [0u8; 12];
    println!(
        "sha256        {:8.1} MB/s",
        mbps(buf.len(), || {
            std::hint::black_box(Sha256::digest(&buf));
        })
    );
    let c = ChaCha20Poly1305::new(&[1; 32]);
    let l = buf.len();
    println!(
        "chacha20poly  {:8.1} MB/s",
        mbps(l, || {
            c.seal(&n, b"", &mut buf).unwrap();
        })
    );
    let g = AesGcm::new_128(&[1; 16]);
    println!(
        "aes128-gcm    {:8.2} MB/s",
        mbps(l / 16, || {
            g.seal(&n, b"", &mut buf[..l / 16]).unwrap();
        })
    );
    let t = Instant::now();
    for _ in 0..20 {
        std::hint::black_box(x25519::x25519_base(&[7; 32]));
    }
    println!(
        "x25519        {:8.1} us/op",
        t.elapsed().as_secs_f64() / 20.0 * 1e6
    );
    let sk = [3u8; 32];
    let t = Instant::now();
    let sig = ed25519::sign(&sk, b"msg");
    println!(
        "ed25519 sign  {:8.1} us/op",
        t.elapsed().as_secs_f64() * 1e6
    );
    let pk = ed25519::public_key(&sk);
    let t = Instant::now();
    ed25519::verify(&pk, b"msg", &sig).unwrap();
    println!(
        "ed25519 verify{:8.1} us/op",
        t.elapsed().as_secs_f64() * 1e6
    );
}
