//! Feeds arbitrary bytes to the TCP segment parser and, as segments, to a live engine with an open
//! listener and an established connection.
#![no_main]
use libfuzzer_sys::fuzz_target;
use net::tcp::{Config, LO_STORAGE, Storage, Tcp};

fn leak(n: usize) -> &'static mut [u8] {
    Box::leak(vec![0u8; n].into_boxed_slice())
}

fuzz_target!(|data: &[u8]| {
    let (a, b) = ([10, 0, 0, 1], [10, 0, 0, 2]);
    let _ = net::tcp_wire::parse(data, a, b);
    let st = Storage {
        rx: std::array::from_fn(|_| leak(2048)),
        tx: std::array::from_fn(|_| leak(2048)),
        lo: leak(LO_STORAGE),
    };
    let seed: [u8; 32] = std::array::from_fn(|i| (i as u8).wrapping_mul(37).wrapping_add(11));
    let mut t = Tcp::new(Config::default(), st, seed).unwrap();
    t.set_local_ip(b);
    if let Ok(l) = t.open() {
        let _ = t.bind(l, [0; 4], 80);
        let _ = t.listen(l, 2);
    }
    let mut out = |s: net::Ipv4, d: net::Ipv4, seg: &[u8]| {
        assert!(net::tcp_wire::parse(seg, s, d).is_ok());
        Ok(())
    };
    // the input is a sequence of segments: a length byte, then that many bytes
    let mut rest = data;
    let mut now = 0;
    while let [n, tail @ ..] = rest {
        let n = usize::from(*n).min(tail.len());
        let _ = t.rx_segment(now, a, b, &tail[..n], &mut out);
        rest = &tail[n..];
        now += 100;
        t.poll(now, &mut out);
    }
});
