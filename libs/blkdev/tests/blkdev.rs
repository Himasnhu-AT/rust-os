use blkdev::*;

extern crate std;
use std::vec;
use std::vec::Vec;

const G: Geometry = Geometry {
    capacity_sectors: 16,
    read_only: false,
    flush: true,
};

#[test]
fn geometry_accepts_whole_device_and_returns_sector_count() {
    assert_eq!(G.check_io(0, 16 * 512, false), Ok(16));
    assert_eq!(G.check_io(15, 512, true), Ok(1));
}

#[test]
fn geometry_rejects_bad_requests() {
    assert_eq!(G.check_io(0, 0, false), Err(BlkError::ZeroLength));
    assert_eq!(G.check_io(0, 511, false), Err(BlkError::Misaligned));
    assert_eq!(G.check_io(0, 513, false), Err(BlkError::Misaligned));
    assert_eq!(G.check_io(16, 512, false), Err(BlkError::OutOfRange));
    assert_eq!(G.check_io(15, 1024, false), Err(BlkError::OutOfRange));
    assert_eq!(G.check_io(u64::MAX, 512, false), Err(BlkError::OutOfRange));
    assert_eq!(
        G.check_io(u64::MAX - 1, 4096, true),
        Err(BlkError::OutOfRange)
    );
}

#[test]
fn read_only_blocks_writes_but_not_reads() {
    let ro = Geometry {
        read_only: true,
        ..G
    };
    assert_eq!(ro.check_io(0, 512, true), Err(BlkError::ReadOnly));
    assert_eq!(ro.check_io(0, 512, false), Ok(1));
}

#[test]
fn flush_requires_the_feature() {
    assert_eq!(G.check_flush(), Ok(()));
    let g = Geometry { flush: false, ..G };
    assert_eq!(g.check_flush(), Err(BlkError::FlushUnsupported));
}

#[test]
fn status_byte_mapping() {
    assert_eq!(status_to_result(0), Ok(()));
    assert_eq!(status_to_result(1), Err(BlkError::Io));
    assert_eq!(status_to_result(2), Err(BlkError::Unsupported));
    assert_eq!(status_to_result(0xff), Err(BlkError::UnknownStatus(0xff)));
    assert_eq!(status_to_result(3), Err(BlkError::UnknownStatus(3)));
}

#[test]
fn header_layout_is_little_endian() {
    let h = request_header(T_OUT, 0x0102_0304_0506_0708);
    assert_eq!(&h[0..4], &[1, 0, 0, 0]);
    assert_eq!(&h[4..8], &[0; 4]);
    assert_eq!(&h[8..16], &[8, 7, 6, 5, 4, 3, 2, 1]);
    assert_eq!(&request_header(T_FLUSH, 0)[0..4], &[4, 0, 0, 0]);
    assert_eq!(&request_header(T_IN, 0)[0..4], &[0, 0, 0, 0]);
}

struct Ram {
    data: Vec<u8>,
    g: Geometry,
    flushes: u32,
}

impl Ram {
    fn new(sectors: u64) -> Self {
        Ram {
            data: vec![0; sectors as usize * 512],
            g: Geometry {
                capacity_sectors: sectors,
                read_only: false,
                flush: true,
            },
            flushes: 0,
        }
    }
}

impl BlockDevice for Ram {
    fn capacity_sectors(&self) -> u64 {
        self.g.capacity_sectors
    }
    fn read(&mut self, sector: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        self.g.check_io(sector, buf.len(), false)?;
        let o = sector as usize * 512;
        buf.copy_from_slice(&self.data[o..o + buf.len()]);
        Ok(())
    }
    fn write(&mut self, sector: u64, buf: &[u8]) -> Result<(), BlkError> {
        self.g.check_io(sector, buf.len(), true)?;
        let o = sector as usize * 512;
        self.data[o..o + buf.len()].copy_from_slice(buf);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), BlkError> {
        self.g.check_flush()?;
        self.flushes += 1;
        Ok(())
    }
}

#[test]
fn block4k_maps_blocks_to_eight_sectors() {
    let mut b = Block4k::new(Ram::new(20)); // 2 whole blocks + 4 spare sectors
    assert_eq!(b.capacity_blocks(), 2);
    let blk = [0xabu8; 4096];
    b.write_block(1, &blk).unwrap();
    let mut out = [0u8; 4096];
    b.read_block(1, &mut out).unwrap();
    assert_eq!(out, blk);
    b.read_block(0, &mut out).unwrap();
    assert_eq!(out, [0u8; 4096], "block 0 untouched");
    let dev = b.into_inner();
    assert!(dev.data[..4096].iter().all(|&x| x == 0));
    assert!(
        dev.data[4096..8192].iter().all(|&x| x == 0xab),
        "block 1 is sectors 8..16"
    );
}

#[test]
fn block4k_rejects_bad_input() {
    let mut b = Block4k::new(Ram::new(20));
    let mut small = [0u8; 512];
    assert_eq!(b.read_block(0, &mut small), Err(BlkError::BadBlockBuffer));
    assert_eq!(
        b.write_block(0, &[0u8; 8192]),
        Err(BlkError::BadBlockBuffer)
    );
    let mut out = [0u8; 4096];
    assert_eq!(
        b.read_block(2, &mut out),
        Err(BlkError::OutOfRange),
        "partial trailing block"
    );
    assert_eq!(b.write_block(u64::MAX, &out), Err(BlkError::OutOfRange));
}

#[test]
fn block4k_flush_reaches_device_and_propagates_unsupported() {
    let mut b = Block4k::new(Ram::new(16));
    b.flush().unwrap();
    assert_eq!(b.into_inner().flushes, 1);
    let mut r = Ram::new(16);
    r.g.flush = false;
    assert_eq!(Block4k::new(r).flush(), Err(BlkError::FlushUnsupported));
}
