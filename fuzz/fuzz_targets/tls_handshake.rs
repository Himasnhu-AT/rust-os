#![no_main]
//! Handshake message parsers on arbitrary bytes: never panic, never read out of bounds.
use libfuzzer_sys::fuzz_target;
use tls::CipherSuite;
use tls::handshake;

fuzz_target!(|data: &[u8]| {
    let offered = [CipherSuite::Chacha20Poly1305Sha256, CipherSuite::Aes128GcmSha256];
    let _ = handshake::split_message(data, 1 << 14);
    let _ = handshake::parse_server_hello(data, &[2; 32], &offered);
    let _ = handshake::parse_encrypted_extensions(data);
    if let Ok(list) = handshake::parse_certificate(data) {
        let n = list.iter().count();
        assert_eq!(n, list.len());
    }
    let _ = handshake::parse_certificate_verify(data);
    let _ = handshake::parse_finished(data, 32);
    let _ = handshake::parse_new_session_ticket(data);
    let _ = handshake::parse_key_update(data);
    let _ = tls::alert::parse(data);
});
