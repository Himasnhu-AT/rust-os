//! Message encoding. Every decoder is strict: unknown opcodes, truncated or trailing bytes, over-long
//! or non-UTF-8 strings and strings containing NUL are errors, never panics or silent repairs.

pub const MAX_MSG: usize = 256;
/// Longest path or name. Two of them (rename) plus framing must fit in one message.
pub const MAX_PATH: usize = 120;
const _: () = assert!(2 * (1 + MAX_PATH) < MAX_MSG);
/// Pages of the per-client shared-memory transfer buffer.
pub const BUF_PAGES: usize = 4;
pub const BUF_SIZE: usize = BUF_PAGES * 4096;

pub const O_READ: u32 = 1;
pub const O_WRITE: u32 = 2;
pub const O_CREATE: u32 = 4;
pub const O_TRUNC: u32 = 8;
pub const O_APPEND: u32 = 16;
pub const O_EXCL: u32 = 32;
const O_ALL: u32 = 63;

pub const OK: i32 = 0;
/// ReadDir: no entry at that index.
pub const END: i32 = 1;
pub const EPERM: i32 = -1;
pub const ENOENT: i32 = -2;
/// Permission denied: the session's credentials lack the needed read/write/search bits.
pub const EACCES: i32 = -13;
pub const EBADF: i32 = -9;
pub const EEXIST: i32 = -17;
pub const ENOTDIR: i32 = -20;
pub const EISDIR: i32 = -21;
pub const EINVAL: i32 = -22;
pub const EMFILE: i32 = -24;
pub const ENOSPC: i32 = -28;
pub const ENAMETOOLONG: i32 = -36;
pub const ENOSYS: i32 = -38;
pub const ENOTEMPTY: i32 = -39;
pub const ELOOP: i32 = -40;
/// Malformed request or a request sent before the session was fully attached.
pub const EPROTO: i32 = -71;
pub const EBUSY: i32 = -16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireError {
    /// Opcode not known.
    BadOp,
    /// Fewer bytes than the opcode needs.
    Truncated,
    /// More bytes than the opcode needs.
    Trailing,
    /// String longer than MAX_PATH.
    TooLong,
    /// String is not valid UTF-8 or contains NUL.
    BadString,
    /// Flag bits that do not exist.
    BadFlags,
    /// Output buffer too small.
    NoSpace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request<'a> {
    /// The capability sent with this message is the client's reply endpoint (send-only).
    AttachReply,
    /// The capability sent with this message is a shared-memory object of `pages` pages.
    AttachShm {
        pages: u32,
    },
    Open {
        flags: u32,
        path: &'a str,
    },
    Close {
        handle: u32,
    },
    Read {
        handle: u32,
        offset: u64,
        len: u32,
    },
    Write {
        handle: u32,
        offset: u64,
        len: u32,
    },
    Truncate {
        handle: u32,
        len: u64,
    },
    Fstat {
        handle: u32,
    },
    Stat {
        path: &'a str,
    },
    Mkdir {
        path: &'a str,
    },
    Unlink {
        path: &'a str,
    },
    Rmdir {
        path: &'a str,
    },
    Rename {
        from: &'a str,
        to: &'a str,
    },
    /// The index-th entry name of a directory (names only, sorted).
    ReadDir {
        path: &'a str,
        index: u32,
    },
}

const OP_ATTACH_REPLY: u8 = 1;
const OP_ATTACH_SHM: u8 = 2;
const OP_OPEN: u8 = 3;
const OP_CLOSE: u8 = 4;
const OP_READ: u8 = 5;
const OP_WRITE: u8 = 6;
const OP_TRUNCATE: u8 = 7;
const OP_FSTAT: u8 = 8;
const OP_STAT: u8 = 9;
const OP_MKDIR: u8 = 10;
const OP_UNLINK: u8 = 11;
const OP_RMDIR: u8 = 12;
const OP_RENAME: u8 = 13;
const OP_READDIR: u8 = 14;

struct Out<'b> {
    buf: &'b mut [u8],
    n: usize,
}

impl Out<'_> {
    fn put(&mut self, b: &[u8]) -> Result<(), WireError> {
        let end = self.n.checked_add(b.len()).ok_or(WireError::NoSpace)?;
        self.buf
            .get_mut(self.n..end)
            .ok_or(WireError::NoSpace)?
            .copy_from_slice(b);
        self.n = end;
        Ok(())
    }
    fn str(&mut self, s: &str) -> Result<(), WireError> {
        check_str(s)?;
        self.put(&[s.len() as u8])?;
        self.put(s.as_bytes())
    }
}

fn check_str(s: &str) -> Result<(), WireError> {
    if s.len() > MAX_PATH {
        return Err(WireError::TooLong);
    }
    if s.bytes().any(|b| b == 0) {
        return Err(WireError::BadString);
    }
    Ok(())
}

struct In<'a> {
    buf: &'a [u8],
    n: usize,
}

impl<'a> In<'a> {
    fn take(&mut self, k: usize) -> Result<&'a [u8], WireError> {
        let end = self.n.checked_add(k).ok_or(WireError::Truncated)?;
        let s = self.buf.get(self.n..end).ok_or(WireError::Truncated)?;
        self.n = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, WireError> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, WireError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, WireError> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(u64::from_le_bytes(a))
    }
    fn str(&mut self) -> Result<&'a str, WireError> {
        let len = self.u8()? as usize;
        if len > MAX_PATH {
            return Err(WireError::TooLong);
        }
        let s = core::str::from_utf8(self.take(len)?).map_err(|_| WireError::BadString)?;
        check_str(s)?;
        Ok(s)
    }
    fn done(&self) -> Result<(), WireError> {
        if self.n == self.buf.len() {
            Ok(())
        } else {
            Err(WireError::Trailing)
        }
    }
}

impl<'a> Request<'a> {
    /// Encodes into out; returns the message length.
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, WireError> {
        let mut o = Out { buf: out, n: 0 };
        match *self {
            Request::AttachReply => o.put(&[OP_ATTACH_REPLY])?,
            Request::AttachShm { pages } => {
                o.put(&[OP_ATTACH_SHM])?;
                o.put(&pages.to_le_bytes())?;
            }
            Request::Open { flags, path } => {
                if flags & !O_ALL != 0 {
                    return Err(WireError::BadFlags);
                }
                o.put(&[OP_OPEN])?;
                o.put(&flags.to_le_bytes())?;
                o.str(path)?;
            }
            Request::Close { handle } => {
                o.put(&[OP_CLOSE])?;
                o.put(&handle.to_le_bytes())?;
            }
            Request::Read {
                handle,
                offset,
                len,
            } => {
                o.put(&[OP_READ])?;
                o.put(&handle.to_le_bytes())?;
                o.put(&offset.to_le_bytes())?;
                o.put(&len.to_le_bytes())?;
            }
            Request::Write {
                handle,
                offset,
                len,
            } => {
                o.put(&[OP_WRITE])?;
                o.put(&handle.to_le_bytes())?;
                o.put(&offset.to_le_bytes())?;
                o.put(&len.to_le_bytes())?;
            }
            Request::Truncate { handle, len } => {
                o.put(&[OP_TRUNCATE])?;
                o.put(&handle.to_le_bytes())?;
                o.put(&len.to_le_bytes())?;
            }
            Request::Fstat { handle } => {
                o.put(&[OP_FSTAT])?;
                o.put(&handle.to_le_bytes())?;
            }
            Request::Stat { path } => {
                o.put(&[OP_STAT])?;
                o.str(path)?;
            }
            Request::Mkdir { path } => {
                o.put(&[OP_MKDIR])?;
                o.str(path)?;
            }
            Request::Unlink { path } => {
                o.put(&[OP_UNLINK])?;
                o.str(path)?;
            }
            Request::Rmdir { path } => {
                o.put(&[OP_RMDIR])?;
                o.str(path)?;
            }
            Request::Rename { from, to } => {
                o.put(&[OP_RENAME])?;
                o.str(from)?;
                o.str(to)?;
            }
            Request::ReadDir { path, index } => {
                o.put(&[OP_READDIR])?;
                o.put(&index.to_le_bytes())?;
                o.str(path)?;
            }
        }
        Ok(o.n)
    }

    pub fn decode(buf: &'a [u8]) -> Result<Request<'a>, WireError> {
        let mut i = In { buf, n: 0 };
        let r = match i.u8()? {
            OP_ATTACH_REPLY => Request::AttachReply,
            OP_ATTACH_SHM => Request::AttachShm { pages: i.u32()? },
            OP_OPEN => {
                let flags = i.u32()?;
                if flags & !O_ALL != 0 {
                    return Err(WireError::BadFlags);
                }
                Request::Open {
                    flags,
                    path: i.str()?,
                }
            }
            OP_CLOSE => Request::Close { handle: i.u32()? },
            OP_READ => Request::Read {
                handle: i.u32()?,
                offset: i.u64()?,
                len: i.u32()?,
            },
            OP_WRITE => Request::Write {
                handle: i.u32()?,
                offset: i.u64()?,
                len: i.u32()?,
            },
            OP_TRUNCATE => Request::Truncate {
                handle: i.u32()?,
                len: i.u64()?,
            },
            OP_FSTAT => Request::Fstat { handle: i.u32()? },
            OP_STAT => Request::Stat { path: i.str()? },
            OP_MKDIR => Request::Mkdir { path: i.str()? },
            OP_UNLINK => Request::Unlink { path: i.str()? },
            OP_RMDIR => Request::Rmdir { path: i.str()? },
            OP_RENAME => Request::Rename {
                from: i.str()?,
                to: i.str()?,
            },
            OP_READDIR => {
                let index = i.u32()?;
                Request::ReadDir {
                    index,
                    path: i.str()?,
                }
            }
            _ => return Err(WireError::BadOp),
        };
        i.done()?;
        Ok(r)
    }
}

/// A reply: status (0 ok, positive = informational such as END, negative = error), two result words
/// and an optional name (ReadDir).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reply {
    pub status: i32,
    pub a: u64,
    pub b: u64,
    tail: [u8; MAX_PATH],
    tail_len: u8,
}

pub const REPLY_HEADER: usize = 4 + 8 + 8 + 1;

impl Reply {
    pub const fn new(status: i32, a: u64, b: u64) -> Reply {
        Reply {
            status,
            a,
            b,
            tail: [0; MAX_PATH],
            tail_len: 0,
        }
    }
    pub const fn err(status: i32) -> Reply {
        Reply::new(status, 0, 0)
    }
    pub fn with_name(mut self, name: &str) -> Result<Reply, WireError> {
        check_str(name)?;
        self.tail[..name.len()].copy_from_slice(name.as_bytes());
        self.tail_len = name.len() as u8;
        Ok(self)
    }
    pub fn name(&self) -> &str {
        // validated on construction (with_name) and on decode
        core::str::from_utf8(&self.tail[..self.tail_len as usize]).unwrap_or("")
    }
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, WireError> {
        let mut o = Out { buf: out, n: 0 };
        o.put(&self.status.to_le_bytes())?;
        o.put(&self.a.to_le_bytes())?;
        o.put(&self.b.to_le_bytes())?;
        o.put(&[self.tail_len])?;
        o.put(&self.tail[..self.tail_len as usize])?;
        Ok(o.n)
    }
    pub fn decode(buf: &[u8]) -> Result<Reply, WireError> {
        let mut i = In { buf, n: 0 };
        let status = i.u32()? as i32;
        let (a, b) = (i.u64()?, i.u64()?);
        let r = Reply::new(status, a, b);
        let len = i.u8()? as usize;
        if len > MAX_PATH {
            return Err(WireError::TooLong);
        }
        let name = core::str::from_utf8(i.take(len)?).map_err(|_| WireError::BadString)?;
        i.done()?;
        r.with_name(name)
    }
}

/// Result of Stat/Fstat packed into a Reply: a = size, b = kind | mode << 8 | nlink << 32.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatInfo {
    pub size: u64,
    /// b'-' file, b'd' directory, b'l' symlink
    pub kind: u8,
    pub mode: u16,
    pub nlink: u32,
}

impl StatInfo {
    pub fn to_reply(self) -> Reply {
        Reply::new(
            OK,
            self.size,
            self.kind as u64 | (self.mode as u64) << 8 | (self.nlink as u64) << 32,
        )
    }
    pub fn from_reply(r: &Reply) -> StatInfo {
        StatInfo {
            size: r.a,
            kind: (r.b & 0xff) as u8,
            mode: ((r.b >> 8) & 0xffff) as u16,
            nlink: (r.b >> 32) as u32,
        }
    }
}

/// Human-readable text for a status code.
pub fn status_msg(s: i32) -> &'static str {
    match s {
        OK => "ok",
        END => "end of directory",
        EPERM => "operation not permitted",
        ENOENT => "no such file or directory",
        EBADF => "bad file handle",
        EBUSY => "resource busy",
        EEXIST => "file exists",
        ENOTDIR => "not a directory",
        EISDIR => "is a directory",
        EINVAL => "invalid argument",
        EMFILE => "too many open files",
        ENOSPC => "no space left on device",
        ENAMETOOLONG => "file name too long",
        ENOSYS => "operation not supported",
        ENOTEMPTY => "directory not empty",
        ELOOP => "too many levels of symbolic links",
        EPROTO => "protocol error",
        _ => "unknown error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> [Request<'static>; 15] {
        [
            Request::AttachReply,
            Request::AttachShm { pages: 4 },
            Request::Open {
                flags: O_READ | O_CREATE,
                path: "/a/b",
            },
            Request::Close { handle: 3 },
            Request::Read {
                handle: 1,
                offset: u64::MAX,
                len: 4096,
            },
            Request::Write {
                handle: 2,
                offset: 7,
                len: 1,
            },
            Request::Truncate { handle: 2, len: 0 },
            Request::Fstat { handle: 0 },
            Request::Stat { path: "/" },
            Request::Mkdir { path: "/d" },
            Request::Unlink { path: "/d/x" },
            Request::Rmdir { path: "/d" },
            Request::Rename {
                from: "/a",
                to: "/b",
            },
            Request::ReadDir {
                path: "/d",
                index: 9,
            },
            Request::Open { flags: 0, path: "" },
        ]
    }

    #[test]
    fn every_request_round_trips() {
        for r in all() {
            let mut b = [0u8; MAX_MSG];
            let n = r.encode(&mut b).unwrap();
            assert_eq!(Request::decode(&b[..n]).unwrap(), r);
        }
    }

    #[test]
    fn truncated_and_trailing_bytes_are_rejected() {
        for r in all() {
            let mut b = [0u8; MAX_MSG];
            let n = r.encode(&mut b).unwrap();
            for cut in 0..n {
                assert!(Request::decode(&b[..cut]).is_err(), "{r:?} cut at {cut}");
            }
            b[n] = 0;
            assert_eq!(
                Request::decode(&b[..n + 1]).err(),
                Some(WireError::Trailing)
            );
        }
    }

    #[test]
    fn strings_are_validated() {
        let long = "x".repeat(MAX_PATH + 1);
        let mut b = [0u8; MAX_MSG];
        assert_eq!(
            Request::Stat { path: &long }.encode(&mut b).err(),
            Some(WireError::TooLong)
        );
        assert_eq!(
            Request::Stat { path: "a\0b" }.encode(&mut b).err(),
            Some(WireError::BadString)
        );
        let max = "y".repeat(MAX_PATH);
        let n = Request::Rename {
            from: &max,
            to: &max,
        }
        .encode(&mut b)
        .unwrap();
        assert!(n <= MAX_MSG);
        // hand-built: NUL in a path, invalid UTF-8, declared length over the limit
        assert_eq!(
            Request::decode(&[OP_STAT, 1, 0]).err(),
            Some(WireError::BadString)
        );
        assert_eq!(
            Request::decode(&[OP_STAT, 1, 0xff]).err(),
            Some(WireError::BadString)
        );
        assert_eq!(
            Request::decode(&[OP_STAT, 121]).err(),
            Some(WireError::TooLong)
        );
    }

    #[test]
    fn bad_opcodes_and_flags() {
        assert_eq!(Request::decode(&[]).err(), Some(WireError::Truncated));
        assert_eq!(Request::decode(&[0]).err(), Some(WireError::BadOp));
        assert_eq!(Request::decode(&[200]).err(), Some(WireError::BadOp));
        let mut b = [0u8; MAX_MSG];
        assert_eq!(
            Request::Open {
                flags: 64,
                path: "/"
            }
            .encode(&mut b)
            .err(),
            Some(WireError::BadFlags)
        );
        assert_eq!(
            Request::decode(&[OP_OPEN, 64, 0, 0, 0, 1, b'/']).err(),
            Some(WireError::BadFlags)
        );
    }

    #[test]
    fn encode_into_small_buffer_fails() {
        let mut b = [0u8; 3];
        assert_eq!(
            Request::Stat { path: "/abc" }.encode(&mut b).err(),
            Some(WireError::NoSpace)
        );
    }

    #[test]
    fn replies_round_trip_and_reject_garbage() {
        let r = Reply::new(OK, 5, 6).with_name("file.txt").unwrap();
        let mut b = [0u8; MAX_MSG];
        let n = r.encode(&mut b).unwrap();
        let d = Reply::decode(&b[..n]).unwrap();
        assert_eq!(d, r);
        assert_eq!(d.name(), "file.txt");
        assert!(Reply::decode(&b[..n - 1]).is_err());
        assert_eq!(Reply::decode(&b[..n + 1]).err(), Some(WireError::Trailing));
        let st = StatInfo {
            size: 1 << 40,
            kind: b'd',
            mode: 0o755,
            nlink: 3,
        };
        assert_eq!(StatInfo::from_reply(&st.to_reply()), st);
    }

    #[test]
    fn mutated_messages_never_panic() {
        for r in all() {
            let mut b = [0u8; MAX_MSG];
            let n = r.encode(&mut b).unwrap();
            for i in 0..n {
                for v in [0u8, 1, 0x7f, 0x80, 0xff] {
                    let mut m = b;
                    m[i] = v;
                    let _ = Request::decode(&m[..n]);
                    let _ = Reply::decode(&m[..n]);
                }
            }
        }
    }
}
