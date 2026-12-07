//! HKDF (RFC 5869) and the TLS 1.3 key-schedule helpers (RFC 8446 section 7.1).

use crate::hmac::Hmac;
use crate::{Error, Hash};

/// HKDF-Extract. An empty `salt` means a string of `H::OUTPUT_LEN` zero bytes, as the RFC says
/// (HMAC pads the key with zeros, so the empty key is the same thing).
pub fn extract<H: Hash>(salt: &[u8], ikm: &[u8]) -> H::Output {
    Hmac::<H>::mac(salt, ikm)
}

/// HKDF-Expand: fill `okm` from the pseudo-random key `prk` and `info`.
///
/// Errors: `BadLength` if `prk` is shorter than the hash output (the RFC requires at least that),
/// `OutputTooLong` if `okm` is longer than 255 hash blocks.
pub fn expand<H: Hash>(prk: &[u8], info: &[u8], okm: &mut [u8]) -> Result<(), Error> {
    if prk.len() < H::OUTPUT_LEN {
        return Err(Error::BadLength);
    }
    if okm.len() > 255 * H::OUTPUT_LEN {
        return Err(Error::OutputTooLong);
    }
    let keyed = Hmac::<H>::new(prk);
    let mut prev = H::zero_output();
    let mut counter = 1u8;
    for chunk in okm.chunks_mut(H::OUTPUT_LEN) {
        let mut m = keyed.clone();
        if counter > 1 {
            m.update(prev.as_ref());
        }
        m.update(info);
        m.update(&[counter]);
        prev = m.finalize();
        chunk.copy_from_slice(&prev.as_ref()[..chunk.len()]);
        counter = counter.wrapping_add(1);
    }
    Ok(())
}

const PREFIX: &[u8] = b"tls13 ";

/// TLS 1.3 `HKDF-Expand-Label(secret, label, context, length)` with `length = out.len()`.
/// `label` is given without the `"tls13 "` prefix. Errors: `InputTooLong` when the label is over
/// 249 bytes, the context over 255 bytes or the output over 65535 bytes.
pub fn expand_label<H: Hash>(
    secret: &[u8],
    label: &[u8],
    context: &[u8],
    out: &mut [u8],
) -> Result<(), Error> {
    if label.len() + PREFIX.len() > 255 || context.len() > 255 || out.len() > 0xffff {
        return Err(Error::InputTooLong);
    }
    // struct { uint16 length; opaque label<7..255>; opaque context<0..255>; } HkdfLabel
    let mut info = [0u8; 2 + 1 + 255 + 1 + 255];
    let mut n = 0;
    info[n..n + 2].copy_from_slice(&(out.len() as u16).to_be_bytes());
    n += 2;
    info[n] = (PREFIX.len() + label.len()) as u8;
    n += 1;
    info[n..n + PREFIX.len()].copy_from_slice(PREFIX);
    n += PREFIX.len();
    info[n..n + label.len()].copy_from_slice(label);
    n += label.len();
    info[n] = context.len() as u8;
    n += 1;
    info[n..n + context.len()].copy_from_slice(context);
    n += context.len();
    expand::<H>(secret, &info[..n], out)
}

/// TLS 1.3 `Derive-Secret(secret, label, messages)`: `transcript_hash` is already
/// `Hash(messages)`; the result is `H::OUTPUT_LEN` bytes.
pub fn derive_secret<H: Hash>(
    secret: &[u8],
    label: &[u8],
    transcript_hash: &[u8],
) -> Result<H::Output, Error> {
    let mut out = H::zero_output();
    expand_label::<H>(secret, label, transcript_hash, out.as_mut())?;
    Ok(out)
}
