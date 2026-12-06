//! BLAKE2b (RFC 7693), unkeyed, output 1..=64 bytes. Needed by Argon2.

const IV: [u64; 8] = [
    0x6a09e667f3bcc908,
    0xbb67ae8584caa73b,
    0x3c6ef372fe94f82b,
    0xa54ff53a5f1d36f1,
    0x510e527fade682d1,
    0x9b05688c2b3e6c1f,
    0x1f83d9abfb41bd6b,
    0x5be0cd19137e2179,
];

const SIGMA: [[usize; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

pub struct Blake2b {
    h: [u64; 8],
    t: u128,
    buf: [u8; 128],
    len: usize,
    outlen: usize,
}

fn g(v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

impl Blake2b {
    /// outlen must be 1..=64 (a programming error otherwise: callers pass constants or checked lengths).
    pub fn new(outlen: usize) -> Blake2b {
        assert!((1..=64).contains(&outlen), "blake2b output length");
        let mut h = IV;
        h[0] ^= 0x0101_0000 ^ outlen as u64;
        Blake2b {
            h,
            t: 0,
            buf: [0; 128],
            len: 0,
            outlen,
        }
    }

    fn compress(&mut self, last: bool) {
        let mut m = [0u64; 16];
        for (i, w) in m.iter_mut().enumerate() {
            let mut b = [0u8; 8];
            b.copy_from_slice(&self.buf[i * 8..i * 8 + 8]);
            *w = u64::from_le_bytes(b);
        }
        let mut v = [0u64; 16];
        v[..8].copy_from_slice(&self.h);
        v[8..].copy_from_slice(&IV);
        v[12] ^= self.t as u64;
        v[13] ^= (self.t >> 64) as u64;
        if last {
            v[14] = !v[14];
        }
        for r in 0..12 {
            let s = &SIGMA[r % 10];
            g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
            g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
            g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
            g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
            g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
            g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
            g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
            g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
        }
        for i in 0..8 {
            self.h[i] ^= v[i] ^ v[i + 8];
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            if self.len == 128 {
                // a full buffer is compressed only when more input follows: the last block is special
                self.t += 128;
                self.compress(false);
                self.len = 0;
            }
            let n = (128 - self.len).min(data.len());
            self.buf[self.len..self.len + n].copy_from_slice(&data[..n]);
            self.len += n;
            data = &data[n..];
        }
    }

    /// Writes outlen bytes; out.len() must equal the length given to new().
    pub fn finalize(mut self, out: &mut [u8]) {
        assert_eq!(out.len(), self.outlen, "blake2b output buffer");
        self.t += self.len as u128;
        self.buf[self.len..].fill(0);
        self.compress(true);
        let mut full = [0u8; 64];
        for (i, w) in self.h.iter().enumerate() {
            full[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
        }
        out.copy_from_slice(&full[..self.outlen]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }
    fn digest(data: &[u8], n: usize) -> String {
        let mut b = Blake2b::new(n);
        b.update(data);
        let mut out = vec![0u8; n];
        b.finalize(&mut out);
        hex(&out)
    }

    #[test]
    fn rfc7693_vectors() {
        assert_eq!(
            digest(b"abc", 64),
            "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923"
        );
        assert_eq!(
            digest(b"", 64),
            "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce"
        );
    }

    #[test]
    fn matches_reference_across_block_boundaries() {
        // expected values generated with Python hashlib.blake2b over bytes (i * 7 + 3) mod 256
        for (len, n, want) in BOUNDARY_VECTORS {
            let data: Vec<u8> = (0..*len).map(|i| (i * 7 + 3) as u8).collect();
            assert_eq!(&digest(&data, *n), want, "len {len} outlen {n}");
        }
    }

    #[test]
    fn chunked_update_equals_one_shot() {
        let data: Vec<u8> = (0..300).map(|i| (i * 7 + 3) as u8).collect();
        for chunk in [1, 3, 64, 127, 128, 129] {
            let mut b = Blake2b::new(64);
            for c in data.chunks(chunk) {
                b.update(c);
            }
            let mut out = [0u8; 64];
            b.finalize(&mut out);
            assert_eq!(hex(&out), digest(&data, 64), "chunk {chunk}");
        }
    }

    const BOUNDARY_VECTORS: &[(usize, usize, &str)] = &[
        (
            1,
            64,
            "4fe4da61bcc756071b226843361d74944c72245d23e8245ea678c13fdcd7fe2ae529cf999ad99cc24f7a73416a18ba53e76c0afef83b16a568b12fbfc1a2674d",
        ),
        (
            1,
            32,
            "e88bd757ad5b9bedf372d8d3f0cf6c962a469db61a265f6418e1ffed86da29ec",
        ),
        (1, 20, "469faac899f374872debf8316818e61309b0f769"),
        (
            127,
            64,
            "71546bbf9110ad184cc60f2eb120fcfd9b4dbbca7a7f1270045b8a23a6a4f4330f65c1f030dd2f5fabc6c57617242c37cf427bd90407fac5b9deffd3ae888c39",
        ),
        (
            127,
            32,
            "c9ae3859964b35f04c54b36d33cf299d7290ee621005d28e51598a943560aaaa",
        ),
        (127, 20, "23ff7f1d4b5e5568040f01adbe04a6b997899d25"),
        (
            128,
            64,
            "2d9e329f42afa3601d646692b81c13e87fcaff5bf15972e9813d7373cb6d181f9599f4d513d4af4fd6ebd37497aceb29aba5ee23ed764d8510b552bd088814fb",
        ),
        (128, 1, "f1"),
        (
            129,
            64,
            "47889df9eb4d717afc5019df5c6a83df00a0b8677395e078cd5778ace0f338a618e68b7d9afb065d9e6a01ccd31d109447e7fae771c3ee3e105709194122ba2b",
        ),
        (
            255,
            64,
            "1a5199ac66a00e8a87ad1c7fbad30b33137dd8312bf6d98602dacf8f40ea2cb623a7fbc63e5a6bfa434d337ae7da5ca1a52502a215a3fe0297a151be85d88789",
        ),
        (
            256,
            64,
            "91019c558584980249ca43eceed27e19f1c3c24161b93eed1eee2a6a774f60bf8a81b43750870bee1698feac9c5336ae4d5c842e7ead159bf3916387e8ded9ae",
        ),
        (
            256,
            32,
            "d93ebb9c802f5630ab22516fd82b6c21bc8bd551d531349b715f046ed11ed871",
        ),
        (256, 20, "4514db2f29d22e32d1a142894c7285e546dbf121"),
        (
            257,
            64,
            "9f1975efca45e7b74b020975d4d2c22802906ed8bfefca51ac497bd23147fc8f303890d8e5471ab6caaa02362e831a9e8d3435279912ccd4842c7806b096c348",
        ),
        (257, 1, "0c"),
    ];
}
