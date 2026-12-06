//! Feeds arbitrary bytes to the app manifest parser. Anything accepted must be in canonical form:
//! its re-encoding is byte-identical, and a manifest never grants itself more than it asked for.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(m) = manifest::Manifest::parse(data) {
        assert_eq!(m.to_text().as_bytes(), data);
        assert!(m.caps().covers(&m.grant(m.caps()).granted));
        assert!(m.grant(&manifest::CapSet::empty()).granted.is_empty());
    }
});
