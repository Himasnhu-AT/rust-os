//! Feeds arbitrary bytes to the DNS response parser and the resolver.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = net::dns::parse_response(data, 0x1234, b"example.com");
    let mut r = net::dns::Resolver::new(3);
    if r.start(b"example.com", 0).is_ok() {
        let _ = r.handle(data);
    }
});
