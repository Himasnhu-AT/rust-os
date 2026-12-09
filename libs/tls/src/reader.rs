//! Bounds-checked big-endian reader for TLS wire structures.

use crate::Error;

/// Cursor over a byte slice. Every read is bounds-checked and returns [`Error::Truncated`] instead
/// of panicking.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    buf: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Reader { buf }
    }

    pub fn remaining(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.buf.len() < n {
            return Err(Error::Truncated);
        }
        let (head, tail) = self.buf.split_at(n);
        self.buf = tail;
        Ok(head)
    }

    pub fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn u24(&mut self) -> Result<u32, Error> {
        let b = self.take(3)?;
        Ok(u32::from_be_bytes([0, b[0], b[1], b[2]]))
    }

    pub fn u32(&mut self) -> Result<u32, Error> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A vector with a one-byte length prefix, returned as its own reader.
    pub fn vec8(&mut self) -> Result<Reader<'a>, Error> {
        let n = self.u8()? as usize;
        Ok(Reader::new(self.take(n)?))
    }

    /// A vector with a two-byte length prefix.
    pub fn vec16(&mut self) -> Result<Reader<'a>, Error> {
        let n = self.u16()? as usize;
        Ok(Reader::new(self.take(n)?))
    }

    /// A vector with a three-byte length prefix.
    pub fn vec24(&mut self) -> Result<Reader<'a>, Error> {
        let n = self.u24()? as usize;
        Ok(Reader::new(self.take(n)?))
    }

    /// Everything that is left.
    pub fn rest(&mut self) -> &'a [u8] {
        let r = self.buf;
        self.buf = &[];
        r
    }

    /// Fails with [`Error::TrailingData`] unless the reader is exhausted.
    pub fn finish(&self) -> Result<(), Error> {
        if self.buf.is_empty() {
            Ok(())
        } else {
            Err(Error::TrailingData)
        }
    }
}

/// Appends big-endian fields to a caller buffer; running out of space is an error, never a panic.
pub struct Writer<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl<'a> Writer<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self {
        Writer { buf, pos: 0 }
    }

    pub fn len(&self) -> usize {
        self.pos
    }

    pub fn is_empty(&self) -> bool {
        self.pos == 0
    }

    pub fn bytes(&mut self, b: &[u8]) -> Result<(), Error> {
        let end = self.pos.checked_add(b.len()).ok_or(Error::OutputTooSmall)?;
        let dst = self
            .buf
            .get_mut(self.pos..end)
            .ok_or(Error::OutputTooSmall)?;
        dst.copy_from_slice(b);
        self.pos = end;
        Ok(())
    }

    pub fn u8(&mut self, v: u8) -> Result<(), Error> {
        self.bytes(&[v])
    }

    pub fn u16(&mut self, v: u16) -> Result<(), Error> {
        self.bytes(&v.to_be_bytes())
    }

    pub fn u24(&mut self, v: u32) -> Result<(), Error> {
        if v > 0x00ff_ffff {
            return Err(Error::BadLength);
        }
        self.bytes(&v.to_be_bytes()[1..])
    }

    /// Reserves a two-byte length and returns its position for [`Writer::patch16`].
    pub fn reserve16(&mut self) -> Result<usize, Error> {
        let at = self.pos;
        self.u16(0)?;
        Ok(at)
    }

    /// Fills the length reserved at `at` with the number of bytes written after it.
    pub fn patch16(&mut self, at: usize) -> Result<(), Error> {
        let n = self.pos - at - 2;
        let n = u16::try_from(n).map_err(|_| Error::BadLength)?;
        self.buf[at..at + 2].copy_from_slice(&n.to_be_bytes());
        Ok(())
    }

    pub fn reserve24(&mut self) -> Result<usize, Error> {
        let at = self.pos;
        self.u24(0)?;
        Ok(at)
    }

    pub fn patch24(&mut self, at: usize) -> Result<(), Error> {
        let n = self.pos - at - 3;
        if n > 0x00ff_ffff {
            return Err(Error::BadLength);
        }
        self.buf[at..at + 3].copy_from_slice(&(n as u32).to_be_bytes()[1..]);
        Ok(())
    }

    pub fn reserve8(&mut self) -> Result<usize, Error> {
        let at = self.pos;
        self.u8(0)?;
        Ok(at)
    }

    pub fn patch8(&mut self, at: usize) -> Result<(), Error> {
        let n = self.pos - at - 1;
        self.buf[at] = u8::try_from(n).map_err(|_| Error::BadLength)?;
        Ok(())
    }
}
