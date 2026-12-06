//! Small helpers: dates, sizes, globbing, hashing, base64 and arithmetic. Safe, allocation-light.
use alloc::{format, string::String, vec::Vec};

pub struct DateTime {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
    pub wday: u32, // 0 = Sunday
    pub yday: u32, // 1-based
}

pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
pub const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

pub fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
    }
}

pub fn datetime(t: u64) -> DateTime {
    let days = (t / 86400) as i64;
    let rem = (t % 86400) as u32;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    let mut yday = day;
    for m in 1..month {
        yday += days_in_month(year, m);
    }
    DateTime {
        year,
        month,
        day,
        hour: rem / 3600,
        min: rem / 60 % 60,
        sec: rem % 60,
        wday: ((days + 4).rem_euclid(7)) as u32,
        yday,
    }
}

/// Day of week (0 = Sunday) for a civil date.
pub fn weekday(y: i64, m: u32, d: u32) -> u32 {
    let (y2, m2) = if m < 3 { (y - 1, m + 12) } else { (y, m) };
    let k = y2 % 100;
    let j = y2 / 100;
    let h = (d as i64 + (13 * (m2 as i64 + 1)) / 5 + k + k / 4 + j / 4 + 5 * j) % 7; // 0 = Saturday
    ((h + 6) % 7) as u32
}

pub fn strftime(fmt: &str, t: u64) -> String {
    let d = datetime(t);
    let mut out = String::new();
    let mut it = fmt.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('Y') => out += &format!("{}", d.year),
            Some('y') => out += &format!("{:02}", d.year % 100),
            Some('m') => out += &format!("{:02}", d.month),
            Some('d') => out += &format!("{:02}", d.day),
            Some('e') => out += &format!("{:2}", d.day),
            Some('H') => out += &format!("{:02}", d.hour),
            Some('I') => out += &format!("{:02}", if d.hour % 12 == 0 { 12 } else { d.hour % 12 }),
            Some('M') => out += &format!("{:02}", d.min),
            Some('S') => out += &format!("{:02}", d.sec),
            Some('p') => out += if d.hour < 12 { "AM" } else { "PM" },
            Some('a') => out += &DAYS[d.wday as usize][..3],
            Some('A') => out += DAYS[d.wday as usize],
            Some('b') | Some('h') => out += &MONTHS[d.month as usize - 1][..3],
            Some('B') => out += MONTHS[d.month as usize - 1],
            Some('j') => out += &format!("{:03}", d.yday),
            Some('u') => out += &format!("{}", if d.wday == 0 { 7 } else { d.wday }),
            Some('w') => out += &format!("{}", d.wday),
            Some('s') => out += &format!("{t}"),
            Some('Z') => out += "UTC",
            Some('z') => out += "+0000",
            Some('F') => out += &format!("{}-{:02}-{:02}", d.year, d.month, d.day),
            Some('T') => out += &format!("{:02}:{:02}:{:02}", d.hour, d.min, d.sec),
            Some('R') => out += &format!("{:02}:{:02}", d.hour, d.min),
            Some('D') => out += &format!("{:02}/{:02}/{:02}", d.month, d.day, d.year % 100),
            Some('c') => out += &strftime("%a %b %e %H:%M:%S %Y", t),
            Some('x') => out += &strftime("%m/%d/%y", t),
            Some('X') => out += &strftime("%H:%M:%S", t),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('%') => out.push('%'),
            Some(o) => {
                out.push('%');
                out.push(o)
            }
            None => out.push('%'),
        }
    }
    out
}

/// Human readable size like ls -h / du -h (1024 based, rounded up).
pub fn human(n: u64) -> String {
    if n < 1024 {
        return format!("{n}");
    }
    let units = ['K', 'M', 'G', 'T'];
    let mut div = 1024u64;
    for (i, u) in units.iter().enumerate() {
        let tenths = (n * 10).div_ceil(div);
        if tenths < 100 || i == units.len() - 1 || n < div * 1024 {
            return if tenths < 100 {
                format!("{}.{}{}", tenths / 10, tenths % 10, u)
            } else {
                format!("{}{}", tenths.div_ceil(10), u)
            };
        }
        div *= 1024;
    }
    format!("{n}")
}

pub fn mode_string(kind: char, mode: u16) -> String {
    let mut s = String::new();
    s.push(kind);
    let bits = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    for (i, (b, c)) in bits.iter().enumerate() {
        let on = mode & b != 0;
        let special = match i {
            2 => mode & 0o4000 != 0,
            5 => mode & 0o2000 != 0,
            8 => mode & 0o1000 != 0,
            _ => false,
        };
        s.push(match (on, special, i) {
            (true, true, 8) => 't',
            (false, true, 8) => 'T',
            (true, true, _) => 's',
            (false, true, _) => 'S',
            (true, false, _) => *c,
            (false, false, _) => '-',
        });
    }
    s
}

/// Glob pattern element: (char, is_meta). Quoted characters are literal (is_meta = false).
pub type GlobChar = (char, bool);

pub fn glob_match(pat: &[GlobChar], text: &[char]) -> bool {
    match pat.first() {
        None => text.is_empty(),
        Some(&('*', true)) => (0..=text.len()).any(|i| glob_match(&pat[1..], &text[i..])),
        Some(&('?', true)) => !text.is_empty() && glob_match(&pat[1..], &text[1..]),
        Some(&('[', true)) => {
            let Some(&t) = text.first() else { return false };
            let mut i = 1;
            let neg = matches!(pat.get(1), Some(&('!', _)) | Some(&('^', _)));
            if neg {
                i += 1;
            }
            let start = i;
            let mut matched = false;
            while i < pat.len() && !(pat[i].0 == ']' && i > start) {
                if i + 2 < pat.len() && pat[i + 1].0 == '-' && pat[i + 2].0 != ']' {
                    if pat[i].0 <= t && t <= pat[i + 2].0 {
                        matched = true;
                    }
                    i += 3;
                } else {
                    if pat[i].0 == t {
                        matched = true;
                    }
                    i += 1;
                }
            }
            if i >= pat.len() {
                return t == '[' && glob_match(&pat[1..], &text[1..]);
            }
            matched != neg && glob_match(&pat[i + 1..], &text[1..])
        }
        Some(&(c, _)) => text.first() == Some(&c) && glob_match(&pat[1..], &text[1..]),
    }
}

/// Convenience: all characters are meta.
pub fn simple_glob(pat: &str, text: &str) -> bool {
    let p: Vec<GlobChar> = pat.chars().map(|c| (c, true)).collect();
    let t: Vec<char> = text.chars().collect();
    glob_match(&p, &t)
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::new();
    for b in bytes {
        s += &format!("{b:02x}");
    }
    s
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        s.push(B64[(n >> 18 & 63) as usize] as char);
        s.push(B64[(n >> 12 & 63) as usize] as char);
        s.push(if c.len() > 1 {
            B64[(n >> 6 & 63) as usize] as char
        } else {
            '='
        });
        s.push(if c.len() > 2 {
            B64[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    s
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0;
    for c in text
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
    {
        let v = B64.iter().position(|&b| b == c)? as u32;
        buf = buf << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits & 0xff) as u8);
        }
    }
    Some(out)
}

/// Integer arithmetic with + - * / % ( ), comparisons and unary minus; names resolve through get.
pub fn eval_arith(expr: &str, get: &mut dyn FnMut(&str) -> i64) -> Result<i64, String> {
    struct P<'a> {
        s: Vec<char>,
        i: usize,
        get: &'a mut dyn FnMut(&str) -> i64,
    }
    impl P<'_> {
        fn ws(&mut self) {
            while self.i < self.s.len() && self.s[self.i].is_whitespace() {
                self.i += 1;
            }
        }
        fn peek(&mut self) -> Option<char> {
            self.ws();
            self.s.get(self.i).copied()
        }
        fn cmp(&mut self) -> Result<i64, String> {
            let mut l = self.sum()?;
            loop {
                self.ws();
                let two: String = self.s[self.i..].iter().take(2).collect();
                let (op, n) = match two.as_str() {
                    "==" | "!=" | "<=" | ">=" => (two.clone(), 2),
                    _ => match self.peek() {
                        Some('<') => ("<".into(), 1),
                        Some('>') => (">".into(), 1),
                        _ => return Ok(l),
                    },
                };
                self.i += n;
                let r = self.sum()?;
                l = match op.as_str() {
                    "==" => (l == r) as i64,
                    "!=" => (l != r) as i64,
                    "<=" => (l <= r) as i64,
                    ">=" => (l >= r) as i64,
                    "<" => (l < r) as i64,
                    _ => (l > r) as i64,
                };
            }
        }
        fn sum(&mut self) -> Result<i64, String> {
            let mut l = self.term()?;
            while let Some(c) = self.peek() {
                if c != '+' && c != '-' {
                    break;
                }
                self.i += 1;
                let r = self.term()?;
                l = if c == '+' {
                    l.wrapping_add(r)
                } else {
                    l.wrapping_sub(r)
                };
            }
            Ok(l)
        }
        fn term(&mut self) -> Result<i64, String> {
            let mut l = self.atom()?;
            while let Some(c) = self.peek() {
                if c != '*' && c != '/' && c != '%' {
                    break;
                }
                self.i += 1;
                let r = self.atom()?;
                l = match c {
                    '*' => l.wrapping_mul(r),
                    _ if r == 0 => return Err("division by 0".into()),
                    '/' => l.wrapping_div(r),
                    _ => l.wrapping_rem(r),
                };
            }
            Ok(l)
        }
        fn atom(&mut self) -> Result<i64, String> {
            match self.peek() {
                Some('(') => {
                    self.i += 1;
                    let v = self.cmp()?;
                    if self.peek() != Some(')') {
                        return Err("missing )".into());
                    }
                    self.i += 1;
                    Ok(v)
                }
                Some('-') => {
                    self.i += 1;
                    Ok(self.atom()?.wrapping_neg())
                }
                Some('+') => {
                    self.i += 1;
                    self.atom()
                }
                Some('!') => {
                    self.i += 1;
                    Ok((self.atom()? == 0) as i64)
                }
                Some(c) if c.is_ascii_digit() => {
                    let st = self.i;
                    while self.i < self.s.len() && self.s[self.i].is_ascii_alphanumeric() {
                        self.i += 1;
                    }
                    let t: String = self.s[st..self.i].iter().collect();
                    if let Some(h) = t.strip_prefix("0x") {
                        i64::from_str_radix(h, 16).map_err(|_| format!("bad number: {t}"))
                    } else {
                        t.parse().map_err(|_| format!("bad number: {t}"))
                    }
                }
                Some(c) if c.is_alphabetic() || c == '_' => {
                    let st = self.i;
                    while self.i < self.s.len()
                        && (self.s[self.i].is_alphanumeric() || self.s[self.i] == '_')
                    {
                        self.i += 1;
                    }
                    let name: String = self.s[st..self.i].iter().collect();
                    Ok((self.get)(&name))
                }
                _ => Err("syntax error in expression".into()),
            }
        }
    }
    let mut p = P {
        s: expr.chars().collect(),
        i: 0,
        get,
    };
    let v = p.cmp()?;
    if p.peek().is_some() {
        return Err("syntax error in expression".into());
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(strftime("%F %T %a %j", 0), "1970-01-01 00:00:00 Thu 001");
        assert_eq!(strftime("%F %T", 1_000_000_000), "2001-09-09 01:46:40");
        assert_eq!(strftime("%Y-%m-%d", 1_709_164_800), "2024-02-29");
        assert_eq!(weekday(2026, 12, 6), 0);
    }

    #[test]
    fn sizes_and_modes() {
        assert_eq!(human(500), "500");
        assert_eq!(human(1024), "1.0K");
        assert_eq!(human(1536), "1.5K");
        assert_eq!(human(10 * 1024 * 1024), "10M");
        assert_eq!(mode_string('-', 0o644), "-rw-r--r--");
        assert_eq!(mode_string('d', 0o1777), "drwxrwxrwt");
    }

    #[test]
    fn globs() {
        assert!(simple_glob("*.txt", "a.txt"));
        assert!(!simple_glob("*.txt", "a.rs"));
        assert!(simple_glob("a?c", "abc"));
        assert!(simple_glob("[a-c]x", "bx"));
        assert!(simple_glob("[!a-c]x", "dx"));
        assert!(!simple_glob("[!a-c]x", "ax"));
    }

    #[test]
    fn hashing_and_base64() {
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_encode(b"Ma"), "TWE=");
        assert_eq!(base64_decode("TWFu").unwrap(), b"Man");
        assert_eq!(
            base64_decode(&base64_encode(b"hello world!")).unwrap(),
            b"hello world!"
        );
    }

    #[test]
    fn arithmetic() {
        let mut g = |n: &str| if n == "x" { 5 } else { 0 };
        assert_eq!(eval_arith("1 + 2 * 3", &mut g).unwrap(), 7);
        assert_eq!(eval_arith("(1+2)*3 - x", &mut g).unwrap(), 4);
        assert_eq!(eval_arith("-4 / 2", &mut g).unwrap(), -2);
        assert_eq!(eval_arith("7 % 4 == 3", &mut g).unwrap(), 1);
        assert!(eval_arith("1 / 0", &mut g).is_err());
        assert!(eval_arith("1 +", &mut g).is_err());
    }
}
