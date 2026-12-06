//! Shared by the render tests: a minimal PNG writer to look at renders.
#![allow(dead_code)]
use gfx::Canvas;
use std::io::Write;

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *t = c;
    }
    !data.iter().fold(!0u32, |c, &b| {
        table[((c ^ b as u32) & 255) as usize] ^ (c >> 8)
    })
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend(data);
    out.extend(&body);
    out.extend(crc32(&body).to_be_bytes());
}

/// Minimal PNG writer (RGB, stored deflate blocks): enough to look at a render.
pub fn png(c: &Canvas<Vec<u32>>) -> Vec<u8> {
    let (w, h) = (c.w as usize, c.h as usize);
    let mut raw = Vec::with_capacity((w * 3 + 1) * h);
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let p = c.px[y * c.stride + x];
            raw.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(b) = chunks.next() {
        z.push(chunks.peek().is_none() as u8);
        z.extend((b.len() as u16).to_le_bytes());
        z.extend((!(b.len() as u16)).to_le_bytes());
        z.extend(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in &raw {
        a = (a + v as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend((w as u32).to_be_bytes());
    ihdr.extend((h as u32).to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

pub fn write_out(name: &str, bytes: &[u8]) {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(dir).unwrap();
    std::fs::File::create(dir.join(name))
        .unwrap()
        .write_all(bytes)
        .unwrap();
}


use authd::argon2::{Params, ZERO_BLOCK};
use authd::auth::Authenticator;
use authd::defaults::{DEV_POLICY, render};
use authd::phc::PasswordHash;
use authd::userdb::UserDb;

/// Small hash parameters so tests that sign in stay fast; the real ones are `DEV_PARAMS`.
pub const TINY: Params = Params {
    m_kib: 16,
    t: 1,
    p: 1,
};

/// An authenticator over the development accounts, hashed with [`TINY`].
pub fn tiny_auth() -> Authenticator {
    let mut mem = vec![ZERO_BLOCK; TINY.blocks()];
    let f = render(|u, pw| PasswordHash::create(TINY, pw.as_bytes(), &u.salt, &mut mem)).unwrap();
    let db = UserDb::parse(&f.passwd, &f.group, &f.shadow).unwrap();
    Authenticator::new(db, DEV_POLICY, TINY).unwrap()
}
