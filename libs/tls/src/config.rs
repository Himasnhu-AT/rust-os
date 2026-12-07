//! Client configuration.

use crate::CipherSuite;

/// How the server is authenticated. There is deliberately no default.
#[derive(Debug, Clone, Copy)]
pub enum VerifyPolicy<'a> {
    /// Full verification: the chain must lead to one of `anchors` (DER certificates; each one is
    /// trusted as a signer and a leaf byte-identical to an anchor is trusted directly), every
    /// signature in it must be Ed25519, the leaf must match the host name, and the CertificateVerify
    /// signature must be Ed25519. A server with an ECDSA or RSA certificate fails with
    /// `UnsupportedCertificateAlgorithm` (we do not implement those verifiers, and the roadmap
    /// forbids hand-rolled ones without differential tests).
    Verify {
        anchors: &'a [&'a [u8]],
        time: TimeSource,
    },
    /// Authenticates by the SHA-256 of the leaf certificate DER. The leaf must be an Ed25519
    /// certificate and its CertificateVerify must verify: a pin without the signature check would
    /// authenticate nothing, because the certificate is public and an active attacker could replay
    /// it with a Finished MAC computed from its own key exchange. Host name and validity are not
    /// checked (the pin is the identity).
    PinSha256 { fingerprint: [u8; 32] },
    /// **No authentication at all.** Any certificate, any signature scheme and any host name is
    /// accepted: a man in the middle is undetectable. Provides confidentiality against passive
    /// observers only. Opt-in; there is no `Default`.
    InsecureNoAuthentication,
}

/// Where the engine gets the time for certificate validity checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSource {
    /// Seconds since 1970-01-01T00:00:00Z from a clock the caller trusts.
    Unix(u64),
    /// The caller has no trusted wall clock. Validity periods are **not** checked; this is named
    /// loudly because an expired certificate is then accepted.
    NoTrustedClockSkipValidity,
}

/// Client configuration.
#[derive(Debug, Clone, Copy)]
pub struct Config<'a> {
    /// DNS name sent as SNI and matched against the certificate (unless the policy skips it).
    pub server_name: &'a str,
    /// Cipher suites to offer, in preference order. Must not be empty.
    pub suites: &'a [CipherSuite],
    pub policy: VerifyPolicy<'a>,
}

/// Signature schemes (RFC 8446 section 4.2.3).
pub const SIG_ED25519: u16 = 0x0807;
pub const SIG_ECDSA_SECP256R1_SHA256: u16 = 0x0403;
pub const SIG_ECDSA_SECP384R1_SHA384: u16 = 0x0503;
pub const SIG_RSA_PSS_RSAE_SHA256: u16 = 0x0804;
pub const SIG_RSA_PSS_RSAE_SHA384: u16 = 0x0805;

/// Schemes offered under the verifying policies: only what we can verify.
pub const SIG_ALGS_VERIFIED: &[u16] = &[SIG_ED25519];
/// Schemes offered under the insecure policy so that servers with common certificates can
/// complete the handshake. None of them is verified there.
pub const SIG_ALGS_INSECURE: &[u16] = &[
    SIG_ED25519,
    SIG_ECDSA_SECP256R1_SHA256,
    SIG_ECDSA_SECP384R1_SHA384,
    SIG_RSA_PSS_RSAE_SHA256,
    SIG_RSA_PSS_RSAE_SHA384,
];
