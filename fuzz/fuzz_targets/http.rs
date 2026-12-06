//! Feeds arbitrary bytes to the URL and HTTP response-head parsers.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(Some(h)) = net::http::Head::parse(data) {
        assert!(h.len <= data.len());
    }
    if let Ok(s) = std::str::from_utf8(data)
        && let Ok(u) = net::http::Url::parse(s)
    {
        let mut b = [0u8; 2048];
        let _ = u.request("fuzz", &mut b);
    }
});
