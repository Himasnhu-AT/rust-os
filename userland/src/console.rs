//! The text console as the line editor sees it.
use crate::*;
use lineedit::{Console, IoError};

/// Console writes are cut into pieces of this size so one huge write cannot hold the console.
const CHUNK: usize = 1024;

pub struct SysConsole;

impl Console for SysConsole {
    fn read(&mut self, buf: &mut [u8], timeout_ms: u64) -> Result<usize, IoError> {
        match console_read(buf, timeout_ms) {
            n if n > 0 => Ok(n as usize),
            ETIMEDOUT => Err(IoError::Timeout),
            EOVERFLOW => Err(IoError::Lost),
            // zero bytes is not something the kernel returns: refuse to treat it as input or as EOF
            n => Err(IoError::Other(n)),
        }
    }
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(CHUNK) {
            crate::write(1, c);
        }
    }
}
