//! The parts of an HTTP/1.0 client that can be decided without a network: URL parsing, the
//! request line and headers, and a strict response-head parser.
//!
//! Scope, deliberately small: `http://` and `https://` (the URL parser only records the scheme and
//! the default port 80 or 443; the TLS client lives in `libs/tls` and the tool wires it), GET only, one request per connection, no redirects followed (a 3xx is reported with its
//! `Location`), no chunked bodies (the request is HTTP/1.0, for which a server may not chunk; a
//! chunked answer is refused instead of being passed through as if it were the body).
use crate::Ipv4;

pub const MAX_URL: usize = 1024;
/// Largest response head accepted (status line and headers).
pub const MAX_HEAD: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlError {
    Empty,
    TooLong,
    /// Anything but `http://` or `https://`.
    Scheme,
    /// Control characters, spaces, non-ASCII bytes or characters not allowed in a URL.
    BadChar,
    /// Empty, over-long or malformed host name.
    BadHost,
    /// `user:password@host` is refused: credentials do not belong in a command line or a log.
    UserInfo,
    BadPort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Http,
    Https,
}

impl Scheme {
    pub fn default_port(self) -> u16 {
        match self {
            Scheme::Http => 80,
            Scheme::Https => 443,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host<'a> {
    Addr(Ipv4),
    Name(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Url<'a> {
    pub scheme: Scheme,
    pub host: Host<'a>,
    /// The host exactly as written (for the Host header).
    pub host_text: &'a str,
    pub port: u16,
    /// Path and query, starting with `/` (or `?`: the request line adds the slash).
    pub path: &'a str,
}

fn parse_ipv4(s: &str) -> Option<Ipv4> {
    let mut out = [0u8; 4];
    let mut n = 0;
    for part in s.split('.') {
        if n == 4 || part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        if part.len() > 1 && part.starts_with('0') {
            return None; // no leading zeros: "010" is ambiguous (octal in some parsers)
        }
        out[n] = part.parse().ok()?;
        n += 1;
    }
    (n == 4).then_some(out)
}

fn valid_hostname(s: &str) -> bool {
    if s.is_empty() || s.len() > 253 {
        return false;
    }
    s.split('.').all(|l| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

impl<'a> Url<'a> {
    pub fn parse(s: &'a str) -> Result<Url<'a>, UrlError> {
        if s.is_empty() {
            return Err(UrlError::Empty);
        }
        if s.len() > MAX_URL {
            return Err(UrlError::TooLong);
        }
        if !s.bytes().all(|b| (0x21..0x7f).contains(&b)) {
            return Err(UrlError::BadChar);
        }
        let lower_starts = |p: &str| {
            s.len() >= p.len() && s.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes())
        };
        let (scheme, rest) = if lower_starts("http://") {
            (Scheme::Http, &s[7..])
        } else if lower_starts("https://") {
            (Scheme::Https, &s[8..])
        } else {
            return Err(UrlError::Scheme);
        };
        // a fragment is never sent to the server
        let rest = rest.split('#').next().unwrap_or("");
        // "host?query" has an empty path: the request line then gets a "/" in front of the query
        let (auth, path) = match rest.find(['/', '?']) {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        if auth.contains('@') {
            return Err(UrlError::UserInfo);
        }
        let (host_text, port) = match auth.rsplit_once(':') {
            Some((h, p)) => {
                if p.is_empty() || p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(UrlError::BadPort);
                }
                let v: u32 = p.parse().map_err(|_| UrlError::BadPort)?;
                if v == 0 || v > 65535 {
                    return Err(UrlError::BadPort);
                }
                (h, v as u16)
            }
            None => (auth, scheme.default_port()),
        };
        let host = if let Some(a) = parse_ipv4(host_text) {
            Host::Addr(a)
        } else {
            // a name whose last label is all digits would be read as an address by other parsers
            let last = host_text.rsplit('.').next().unwrap_or("");
            if !valid_hostname(host_text)
                || (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()))
            {
                return Err(UrlError::BadHost);
            }
            Host::Name(host_text)
        };
        Ok(Url {
            scheme,
            host,
            host_text,
            port,
            path: if path.is_empty() { "/" } else { path },
        })
    }

    /// Writes `GET <path> HTTP/1.0` and the headers into `out`; returns the length, or `None` if
    /// it does not fit.
    pub fn request(&self, agent: &str, out: &mut [u8]) -> Option<usize> {
        let mut w = Writer { buf: out, at: 0 };
        w.put(b"GET ")?;
        if self.path.starts_with('?') {
            w.put(b"/")?;
        }
        w.put(self.path.as_bytes())?;
        w.put(b" HTTP/1.0\r\nHost: ")?;
        w.put(self.host_text.as_bytes())?;
        if self.port != self.scheme.default_port() {
            w.put(b":")?;
            let mut digits = [0u8; 5];
            let mut n = 0;
            let mut v = self.port;
            while v > 0 {
                digits[n] = b'0' + (v % 10) as u8;
                v /= 10;
                n += 1;
            }
            for i in (0..n).rev() {
                w.put(&digits[i..=i])?;
            }
        }
        w.put(b"\r\nUser-Agent: ")?;
        w.put(agent.as_bytes())?;
        w.put(b"\r\nAccept: */*\r\nConnection: close\r\n\r\n")?;
        Some(w.at)
    }
}

struct Writer<'a> {
    buf: &'a mut [u8],
    at: usize,
}

impl Writer<'_> {
    fn put(&mut self, b: &[u8]) -> Option<()> {
        let end = self.at.checked_add(b.len())?;
        self.buf.get_mut(self.at..end)?.copy_from_slice(b);
        self.at = end;
        Some(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadError {
    /// No terminating blank line within [`MAX_HEAD`] bytes.
    TooLarge,
    /// The status line is not `HTTP/1.0` or `HTTP/1.1`, a three-digit code and a reason.
    BadStatusLine,
    /// A header line without a colon, with a bad name, control characters or a bare line feed.
    BadHeader,
    /// `Content-Length` is not a number, overflows, or appears twice with different values.
    BadContentLength,
    /// `Transfer-Encoding` other than identity: chunked bodies are not supported.
    UnsupportedEncoding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Head {
    pub status: u16,
    pub content_length: Option<u64>,
    /// Byte range of the `Location` header value inside the parsed buffer.
    pub location: Option<(usize, usize)>,
    /// Bytes of the buffer the head occupies (the body starts here).
    pub len: usize,
}

fn find_crlfcrlf(b: &[u8]) -> Option<usize> {
    b.windows(4).position(|w| w == b"\r\n\r\n")
}

impl Head {
    /// `Ok(None)`: more bytes are needed. Strict: lines end in CRLF (a bare LF is an error), the
    /// status line is fully validated, header names are tokens, values have no control characters.
    pub fn parse(buf: &[u8]) -> Result<Option<Head>, HeadError> {
        let Some(end) = find_crlfcrlf(buf) else {
            if buf.len() >= MAX_HEAD {
                return Err(HeadError::TooLarge);
            }
            // a lone LF cannot end a line: report it as soon as it is seen
            if buf.windows(2).any(|w| w[1] == b'\n' && w[0] != b'\r') || buf.first() == Some(&b'\n')
            {
                return Err(HeadError::BadHeader);
            }
            return Ok(None);
        };
        if end + 4 > MAX_HEAD {
            return Err(HeadError::TooLarge);
        }
        let head = &buf[..end + 2];
        let mut lines = head.split(|&b| b == b'\n');
        let status_line = lines.next().ok_or(HeadError::BadStatusLine)?;
        let status = parse_status_line(status_line)?;
        let mut content_length: Option<u64> = None;
        let mut location = None;
        let mut offset = status_line.len() + 1;
        for line in lines {
            if line.is_empty() {
                break;
            }
            let this_off = offset;
            offset += line.len() + 1;
            let Some(line) = line.strip_suffix(b"\r") else {
                return Err(HeadError::BadHeader);
            };
            let colon = line
                .iter()
                .position(|&b| b == b':')
                .ok_or(HeadError::BadHeader)?;
            let (name, value) = (&line[..colon], &line[colon + 1..]);
            if name.is_empty() || !name.iter().all(|&b| is_token(b)) {
                return Err(HeadError::BadHeader);
            }
            if value.iter().any(|&b| b < 0x20 && b != b'\t' || b == 0x7f) {
                return Err(HeadError::BadHeader);
            }
            let v = trim(value);
            if name.eq_ignore_ascii_case(b"content-length") {
                if v.is_empty() || v.len() > 18 || !v.iter().all(u8::is_ascii_digit) {
                    return Err(HeadError::BadContentLength);
                }
                let n = v.iter().fold(0u64, |a, d| a * 10 + u64::from(d - b'0'));
                if content_length.is_some_and(|old| old != n) {
                    return Err(HeadError::BadContentLength);
                }
                content_length = Some(n);
            } else if name.eq_ignore_ascii_case(b"transfer-encoding")
                && !v.eq_ignore_ascii_case(b"identity")
            {
                return Err(HeadError::UnsupportedEncoding);
            } else if name.eq_ignore_ascii_case(b"location") {
                let start = this_off + colon + 1 + (value.len() - value.trim_ascii_start().len());
                location = Some((start, start + v.len()));
            }
        }
        Ok(Some(Head {
            status,
            content_length,
            location,
            len: end + 4,
        }))
    }
}

fn trim(v: &[u8]) -> &[u8] {
    v.trim_ascii()
}

fn is_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

fn parse_status_line(l: &[u8]) -> Result<u16, HeadError> {
    let l = l.strip_suffix(b"\r").ok_or(HeadError::BadStatusLine)?;
    let rest = l
        .strip_prefix(b"HTTP/1.0 ")
        .or_else(|| l.strip_prefix(b"HTTP/1.1 "))
        .ok_or(HeadError::BadStatusLine)?;
    if rest.len() < 3 || !rest[..3].iter().all(u8::is_ascii_digit) {
        return Err(HeadError::BadStatusLine);
    }
    if rest.len() > 3 && rest[3] != b' ' {
        return Err(HeadError::BadStatusLine);
    }
    if rest[3..].iter().any(|&b| b < 0x20 || b == 0x7f) {
        return Err(HeadError::BadStatusLine);
    }
    let code = u16::from(rest[0] - b'0') * 100
        + u16::from(rest[1] - b'0') * 10
        + u16::from(rest[2] - b'0');
    if !(100..=599).contains(&code) {
        return Err(HeadError::BadStatusLine);
    }
    Ok(code)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyError {
    /// More body bytes than `Content-Length` announced.
    TooMuch,
    /// The connection ended before `Content-Length` bytes arrived.
    Truncated,
}

/// Tracks how much of the body is still due.
#[derive(Debug, Clone, Copy)]
pub struct Body {
    remaining: Option<u64>,
    pub received: u64,
}

impl Body {
    pub fn new(head: &Head) -> Body {
        Body {
            remaining: head.content_length,
            received: 0,
        }
    }

    /// Accounts for `n` body bytes. Returns true when the announced length has been reached.
    pub fn feed(&mut self, n: usize) -> Result<bool, BodyError> {
        let n = n as u64;
        if let Some(r) = self.remaining {
            if n > r {
                return Err(BodyError::TooMuch);
            }
            self.remaining = Some(r - n);
        }
        self.received += n;
        Ok(self.remaining == Some(0))
    }

    /// The peer closed the connection.
    pub fn finish(&self) -> Result<(), BodyError> {
        match self.remaining {
            Some(r) if r > 0 => Err(BodyError::Truncated),
            _ => Ok(()),
        }
    }
}
