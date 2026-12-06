//! Client of the file service: connects over IPC and moves bulk data through shared memory.
//!
//! One request is in flight at a time per client. Every call has a timeout, so a dead or stuck
//! server surfaces as an error instead of hanging the caller.
use crate::*;
use fsproto::wire::*;

/// A negative status from the server or the kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FsError(pub i32);

pub type Res<T> = Result<T, FsError>;

const CALL_TIMEOUT_MS: u64 = 2000;
/// Errors that come from encoding a request locally.
const E_ENCODE: i32 = EINVAL;

pub struct Fs {
    ep: u64,
    reply: u64,
}

fn wire(e: WireError) -> FsError {
    let _ = e; // every local encoding failure is an invalid argument for the caller
    FsError(E_ENCODE)
}

impl Fs {
    /// Connects through `ep`, a send capability whose badge identifies this client to the server.
    pub fn connect(ep: u64) -> Res<Fs> {
        let reply = ep_create();
        if reply < 0 {
            return Err(FsError(reply as i32));
        }
        let fs = Fs { ep, reply: reply as u64 };
        // 1. give the server a send-only endpoint to answer on
        let tx = cap_derive(fs.reply, R_SEND | R_GRANT);
        if tx < 0 {
            return Err(FsError(tx as i32));
        }
        let r = fs.call_with(Request::AttachReply, tx as u64);
        cap_close(tx as u64);
        r?;
        // 2. share the transfer buffer
        let shm = shm_create(BUF_PAGES as u64);
        if shm < 0 {
            return Err(FsError(shm as i32));
        }
        let m = shm_map(shm as u64, SHM_BASE);
        if m < 0 {
            return Err(FsError(m as i32));
        }
        let tx = cap_derive(shm as u64, R_MAP | R_WRITE | R_GRANT);
        if tx < 0 {
            return Err(FsError(tx as i32));
        }
        let r = fs.call_with(Request::AttachShm { pages: BUF_PAGES as u32 }, tx as u64);
        cap_close(tx as u64);
        cap_close(shm as u64);
        r?;
        Ok(fs)
    }

    fn call(&self, req: Request) -> Res<Reply> {
        self.call_with(req, NO_CAP)
    }

    fn call_with(&self, req: Request, xfer: u64) -> Res<Reply> {
        let mut m = [0u8; MAX_MSG];
        let n = req.encode(&mut m).map_err(wire)?;
        let s = send_timeout(self.ep, &m[..n], xfer, CALL_TIMEOUT_MS);
        if s < 0 {
            return Err(FsError(s as i32));
        }
        let mut b = [0u8; 256];
        let (n, _) = recv_timeout(self.reply, &mut b, CALL_TIMEOUT_MS);
        if n < 0 {
            return Err(FsError(n as i32));
        }
        let r = Reply::decode(&b[..n as usize]).map_err(|_| FsError(EPROTO))?;
        if r.status < 0 {
            return Err(FsError(r.status));
        }
        Ok(r)
    }

    pub fn open(&self, path: &str, flags: u32) -> Res<File<'_>> {
        let r = self.call(Request::Open { flags, path })?;
        Ok(File { fs: self, h: r.a as u32 })
    }
    pub fn mkdir(&self, path: &str) -> Res<()> {
        self.call(Request::Mkdir { path }).map(|_| ())
    }
    pub fn unlink(&self, path: &str) -> Res<()> {
        self.call(Request::Unlink { path }).map(|_| ())
    }
    pub fn rmdir(&self, path: &str) -> Res<()> {
        self.call(Request::Rmdir { path }).map(|_| ())
    }
    pub fn rename(&self, from: &str, to: &str) -> Res<()> {
        self.call(Request::Rename { from, to }).map(|_| ())
    }
    pub fn stat(&self, path: &str) -> Res<StatInfo> {
        Ok(StatInfo::from_reply(&self.call(Request::Stat { path })?))
    }
    /// The index-th entry name of a directory, or None past the end.
    pub fn read_dir(&self, path: &str, index: u32) -> Res<Option<Name>> {
        let r = self.call(Request::ReadDir { path, index })?;
        if r.status == END {
            return Ok(None);
        }
        Ok(Some(Name::new(r.name())))
    }
}

/// A directory entry name (fixed capacity, no allocation).
#[derive(Clone, Copy)]
pub struct Name {
    buf: [u8; MAX_PATH],
    len: usize,
}

impl Name {
    fn new(s: &str) -> Name {
        let mut buf = [0u8; MAX_PATH];
        buf[..s.len()].copy_from_slice(s.as_bytes());
        Name { buf, len: s.len() }
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

/// An open file. Closed on drop (errors on that implicit close are ignored, as with std::fs::File);
/// call `close` to see them.
pub struct File<'a> {
    fs: &'a Fs,
    h: u32,
}

fn shm_slice() -> *mut u8 {
    SHM_BASE as *mut u8
}

impl File<'_> {
    pub fn handle(&self) -> u32 {
        self.h
    }

    /// Reads at offset; returns the number of bytes (0 at end of file). Large reads are chunked
    /// through the shared buffer.
    pub fn read(&self, offset: u64, buf: &mut [u8]) -> Res<usize> {
        let mut done = 0;
        while done < buf.len() {
            let want = (buf.len() - done).min(BUF_SIZE);
            let r = self.fs.call(Request::Read {
                handle: self.h,
                offset: offset + done as u64,
                len: want as u32,
            })?;
            let n = r.a as usize;
            if n > want {
                return Err(FsError(EPROTO));
            }
            // SAFETY: the transfer buffer of BUF_SIZE bytes is mapped at SHM_BASE by Fs::connect and
            // n <= want <= BUF_SIZE; the server is idle until the next request.
            unsafe { core::ptr::copy_nonoverlapping(shm_slice(), buf[done..].as_mut_ptr(), n) };
            done += n;
            if n < want {
                break; // end of file
            }
        }
        Ok(done)
    }

    /// Writes all of data at offset (chunked through the shared buffer).
    pub fn write(&self, offset: u64, data: &[u8]) -> Res<usize> {
        let mut done = 0;
        while done < data.len() {
            let n = (data.len() - done).min(BUF_SIZE);
            // SAFETY: as in read: the buffer is mapped and n <= BUF_SIZE.
            unsafe { core::ptr::copy_nonoverlapping(data[done..].as_ptr(), shm_slice(), n) };
            let r = self.fs.call(Request::Write {
                handle: self.h,
                offset: offset + done as u64,
                len: n as u32,
            })?;
            if r.a as usize != n {
                return Err(FsError(EPROTO));
            }
            done += n;
        }
        Ok(done)
    }

    pub fn truncate(&self, len: u64) -> Res<()> {
        self.fs.call(Request::Truncate { handle: self.h, len }).map(|_| ())
    }
    pub fn stat(&self) -> Res<StatInfo> {
        Ok(StatInfo::from_reply(&self.fs.call(Request::Fstat { handle: self.h })?))
    }
    pub fn close(self) -> Res<()> {
        let r = self.fs.call(Request::Close { handle: self.h }).map(|_| ());
        core::mem::forget(self);
        r
    }
}

impl Drop for File<'_> {
    fn drop(&mut self) {
        let _ = self.fs.call(Request::Close { handle: self.h });
    }
}
