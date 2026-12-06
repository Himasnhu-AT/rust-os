//! Feeds arbitrary DHCP messages to the codec and to a client in the Selecting state.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = net::dhcp::parse(data);
    let mut c = net::dhcp::Client::new([0x52, 0x54, 0, 0x12, 0x34, 0x56], 7);
    let mut out = [0u8; 400];
    let _ = c.poll(0, &mut out);
    let _ = c.handle(1, data);
    let _ = c.poll(100_000, &mut out);
});
