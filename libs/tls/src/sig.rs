//! Signature verification glue to the crypto crate.

/// Ed25519 verification with the crate's strict verifier: `false` for any failure, including a
/// public key or signature of the wrong length.
pub fn ed25519_verify(public_key: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    let (Ok(pk), Ok(sg)) = (
        <&[u8; 32]>::try_from(public_key),
        <&[u8; 64]>::try_from(sig),
    ) else {
        return false;
    };
    crypto::ed25519::verify(pk, msg, sg).is_ok()
}
