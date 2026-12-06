//! Block-device contract shared by the kernel's virtio-blk driver and the future filesystem.
//!
//! Everything that can be decided without touching hardware lives here so it is covered by host
//! tests: request validation (alignment, overflow, range, read-only), the virtio-blk status byte
//! mapping, the request header encoding and the 4096-byte block adapter.
#![no_std]
#![forbid(unsafe_code)]

/// Size of one device sector in bytes (virtio-blk always addresses 512-byte sectors).
pub const SECTOR_SIZE: usize = 512;
/// Size of one filesystem block in bytes.
pub const BLOCK_SIZE: usize = 4096;
/// Device sectors per filesystem block.
pub const SECTORS_PER_BLOCK: u64 = (BLOCK_SIZE / SECTOR_SIZE) as u64;

/// virtio-blk request types (virtio spec 5.2.6).
pub const T_IN: u32 = 0;
pub const T_OUT: u32 = 1;
pub const T_FLUSH: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlkError {
    /// A zero-length transfer: almost certainly a caller bug, so it is refused rather than ignored.
    ZeroLength,
    /// Buffer length is not a multiple of the 512-byte sector size.
    Misaligned,
    /// The 4096-byte adapter was given a buffer that is not exactly one block.
    BadBlockBuffer,
    /// The sector range ends past the device capacity (or the arithmetic overflows).
    OutOfRange,
    /// Write attempted on a device that reported itself read-only.
    ReadOnly,
    /// FLUSH requested but the device did not offer VIRTIO_BLK_F_FLUSH.
    FlushUnsupported,
    /// Device reported VIRTIO_BLK_S_IOERR.
    Io,
    /// Device reported VIRTIO_BLK_S_UNSUPP.
    Unsupported,
    /// Device wrote a status byte the spec does not define (or never wrote one).
    UnknownStatus(u8),
    /// The device did not complete the request in time; it is now considered broken.
    Timeout,
    /// An earlier request timed out, so buffers may still be owned by the device.
    DeviceBroken,
}

pub trait BlockDevice {
    fn capacity_sectors(&self) -> u64;
    /// Reads `buf.len() / 512` sectors starting at `sector`.
    fn read(&mut self, sector: u64, buf: &mut [u8]) -> Result<(), BlkError>;
    /// Writes `buf.len() / 512` sectors starting at `sector`.
    fn write(&mut self, sector: u64, buf: &[u8]) -> Result<(), BlkError>;
    /// Makes completed writes durable. Errors when the device cannot do that.
    fn flush(&mut self) -> Result<(), BlkError>;
}

/// What the device told us about itself during negotiation; validates every request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub capacity_sectors: u64,
    pub read_only: bool,
    pub flush: bool,
}

impl Geometry {
    /// Validates a transfer of `len` bytes at `sector`; returns the number of sectors.
    pub fn check_io(&self, sector: u64, len: usize, write: bool) -> Result<u64, BlkError> {
        if len == 0 {
            return Err(BlkError::ZeroLength);
        }
        if !len.is_multiple_of(SECTOR_SIZE) {
            return Err(BlkError::Misaligned);
        }
        let n = (len / SECTOR_SIZE) as u64;
        let end = sector.checked_add(n).ok_or(BlkError::OutOfRange)?;
        if end > self.capacity_sectors {
            return Err(BlkError::OutOfRange);
        }
        if write && self.read_only {
            return Err(BlkError::ReadOnly);
        }
        Ok(n)
    }

    pub fn check_flush(&self) -> Result<(), BlkError> {
        if self.flush {
            Ok(())
        } else {
            Err(BlkError::FlushUnsupported)
        }
    }
}

/// Maps the status byte the device writes at the end of a request.
pub fn status_to_result(status: u8) -> Result<(), BlkError> {
    match status {
        0 => Ok(()),
        1 => Err(BlkError::Io),
        2 => Err(BlkError::Unsupported),
        s => Err(BlkError::UnknownStatus(s)),
    }
}

/// The 16-byte request header: type (le32), reserved (le32), sector (le64).
pub fn request_header(ty: u32, sector: u64) -> [u8; 16] {
    let mut h = [0u8; 16];
    h[0..4].copy_from_slice(&ty.to_le_bytes());
    h[8..16].copy_from_slice(&sector.to_le_bytes());
    h
}

/// Presents a sector device as an array of 4096-byte blocks, the unit the filesystem will use.
pub struct Block4k<D: BlockDevice> {
    dev: D,
}

impl<D: BlockDevice> Block4k<D> {
    pub fn new(dev: D) -> Self {
        Block4k { dev }
    }

    /// Whole blocks only: a trailing partial block of the device is not addressable.
    pub fn capacity_blocks(&self) -> u64 {
        self.dev.capacity_sectors() / SECTORS_PER_BLOCK
    }

    fn sector_of(&self, block: u64) -> Result<u64, BlkError> {
        if block >= self.capacity_blocks() {
            return Err(BlkError::OutOfRange);
        }
        block
            .checked_mul(SECTORS_PER_BLOCK)
            .ok_or(BlkError::OutOfRange)
    }

    pub fn read_block(&mut self, block: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        if buf.len() != BLOCK_SIZE {
            return Err(BlkError::BadBlockBuffer);
        }
        let s = self.sector_of(block)?;
        self.dev.read(s, buf)
    }

    pub fn write_block(&mut self, block: u64, buf: &[u8]) -> Result<(), BlkError> {
        if buf.len() != BLOCK_SIZE {
            return Err(BlkError::BadBlockBuffer);
        }
        let s = self.sector_of(block)?;
        self.dev.write(s, buf)
    }

    pub fn flush(&mut self) -> Result<(), BlkError> {
        self.dev.flush()
    }

    pub fn into_inner(self) -> D {
        self.dev
    }
}
