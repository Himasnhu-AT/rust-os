//! Feeds arbitrary Ethernet frames to a fresh (unconfigured) stack, then runs its timers. Every
//! frame it sends back must parse. The configured-state paths are covered by libs/net/tests/fuzz.rs.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut s = net::Stack::new([0x52, 0x54, 0, 0x12, 0x34, 0x56], 1);
    s.rx(0, data, &mut |_| {});
    s.poll(10, &mut |f| {
        assert!(net::eth::parse(f).is_ok());
    });
    while s.take_event().is_some() {}
});
