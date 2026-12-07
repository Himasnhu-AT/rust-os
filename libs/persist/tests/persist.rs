//! Disk policy and snapshot tests on an in-memory device.
use ffs::{BLOCK_SIZE, BlockDevice, IoError};
use persist::snap::{self, DecodeError};
use persist::{OpenError, Origin, Probe, Store, probe};
use vfs::Vfs;

#[derive(Clone)]
struct Mem {
    data: Vec<u8>,
    writes: u64,
    /// Writes numbered from this one on fail and change nothing (the machine lost power).
    cut_at: Option<u64>,
}

impl Mem {
    fn new(blocks: usize) -> Mem {
        Mem {
            data: vec![0; blocks * BLOCK_SIZE],
            writes: 0,
            cut_at: None,
        }
    }
}

impl BlockDevice for Mem {
    fn block_count(&self) -> u64 {
        (self.data.len() / BLOCK_SIZE) as u64
    }
    fn read_block(&mut self, b: u64, buf: &mut [u8; BLOCK_SIZE]) -> Result<(), IoError> {
        let o = b as usize * BLOCK_SIZE;
        buf.copy_from_slice(
            self.data
                .get(o..o + BLOCK_SIZE)
                .ok_or(IoError::OutOfRange)?,
        );
        Ok(())
    }
    fn write_block(&mut self, b: u64, buf: &[u8; BLOCK_SIZE]) -> Result<(), IoError> {
        let n = self.writes;
        self.writes += 1;
        if self.cut_at.is_some_and(|c| n >= c) {
            return Err(IoError::Device);
        }
        let o = b as usize * BLOCK_SIZE;
        self.data
            .get_mut(o..o + BLOCK_SIZE)
            .ok_or(IoError::OutOfRange)?
            .copy_from_slice(buf);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), IoError> {
        Ok(())
    }
}

const CAP: usize = 1 << 20;

fn tree(n: u8) -> Vfs {
    let mut v = Vfs::new();
    v.capacity = CAP;
    v.now = 100 + n as u64;
    v.mkdir("/", "/etc", 0o755).unwrap();
    v.mkdir("/", "/home", 0o755).unwrap();
    v.write_file("/", "/etc/shadow", &[n; 300], false).unwrap();
    v.chmod("/", "/etc/shadow", 0o600).unwrap();
    v.chown("/", "/etc/shadow", Some(50), Some(50)).unwrap();
    v.symlink("/etc/shadow", "/", "/home/link").unwrap();
    v
}

fn fingerprint(v: &Vfs) -> Vec<u8> {
    snap::encode(v, 0)
}

#[test]
fn blank_disk_is_formatted_then_remounted_with_the_data() {
    let dev = Mem::new(256);
    let o = Store::open(dev, CAP).unwrap();
    assert_eq!(o.origin, Origin::Formatted);
    assert!(!o.found_snapshot);
    let mut store = o.store;
    let v = tree(7);
    assert_eq!(store.commit(&v).unwrap(), 1);
    assert_eq!(store.commit(&v).unwrap(), 2);
    let o = Store::open(store.into_device(), CAP).unwrap();
    assert_eq!(o.origin, Origin::Mounted);
    assert!(o.found_snapshot);
    assert_eq!(o.store.generation(), 2);
    assert_eq!(fingerprint(&o.vfs), fingerprint(&v));
    let st = o.vfs.stat("/", "/etc/shadow", true).unwrap();
    assert_eq!((st.mode, st.uid, st.gid, st.size), (0o600, 50, 50, 300));
}

#[test]
fn a_disk_with_data_but_an_empty_first_block_is_not_formatted() {
    let mut dev = Mem::new(64);
    dev.data[17 * BLOCK_SIZE + 5] = 1;
    let before = dev.data.clone();
    let e = Store::open(dev.clone(), CAP).err().unwrap();
    assert_eq!(e, OpenError::NotBlank { block: 17 });
    assert_eq!(probe(&mut dev).err(), Some(e));
    assert_eq!(dev.data, before);
}

#[test]
fn a_disk_that_fails_verification_is_refused_and_left_alone() {
    let mut dev = Mem::new(64);
    dev.data[..16].copy_from_slice(b"not a filesystem");
    let before = dev.data.clone();
    let e = Store::open(dev.clone(), CAP).err().unwrap();
    assert!(matches!(e, OpenError::Fs(_)), "{e:?}");
    assert_eq!(probe(&mut dev), Ok(Probe::InUse));
    assert_eq!(dev.data, before, "a refused disk must not be written");
}

#[test]
fn a_flipped_bit_anywhere_is_never_silently_accepted() {
    let mut s = Store::open(Mem::new(256), CAP).unwrap().store;
    let v = tree(3);
    s.commit(&v).unwrap();
    let good = s.into_device();
    let want = fingerprint(&v);
    let (mut refused, mut harmless) = (0, 0);
    for blk in 0..256usize {
        for off in [0usize, 100, 4095] {
            let mut dev = good.clone();
            dev.data[blk * BLOCK_SIZE + off] ^= 0x10;
            let before = dev.data.clone();
            match Store::open(dev.clone(), CAP) {
                Ok(o) => {
                    // only a block nothing refers to may be damaged without anyone noticing
                    assert_eq!(fingerprint(&o.vfs), want, "block {blk} offset {off}");
                    harmless += 1;
                }
                Err(_) => {
                    assert_eq!(dev.data, before, "refused disk was modified");
                    refused += 1;
                }
            }
        }
    }
    assert!(
        refused > 5 && harmless > 5,
        "refused {refused} harmless {harmless}"
    );
}

#[test]
fn power_cut_at_every_write_leaves_the_old_or_the_new_snapshot() {
    let mut s = Store::open(Mem::new(256), CAP).unwrap().store;
    let old = tree(1);
    s.commit(&old).unwrap();
    let base = s.into_device();
    let new = tree(2);
    let (fo, fn_) = (fingerprint(&old), fingerprint(&new));
    let mut cuts = 0;
    for cut in 0.. {
        let mut dev = base.clone();
        dev.writes = 0;
        dev.cut_at = Some(cut);
        let o = Store::open(dev.clone(), CAP).unwrap();
        let mut store = o.store;
        let finished = store.commit(&new).is_ok();
        let mut dev = store.into_device();
        dev.cut_at = None;
        let o = Store::open(dev, CAP).expect("a power cut must never make the disk unmountable");
        let got = fingerprint(&o.vfs);
        assert!(
            got == fo || got == fn_,
            "cut at write {cut}: neither old nor new"
        );
        if finished {
            assert_eq!(got, fn_);
            break;
        }
        cuts += 1;
        assert!(cut < 500);
    }
    assert!(cuts > 3, "only {cuts} cut points exercised");
}

#[test]
fn snapshot_codec_is_strict() {
    let v = tree(9);
    let good = snap::encode(&v, 5);
    let (back, g) = snap::decode(&good, CAP).unwrap();
    assert_eq!(g, 5);
    assert_eq!(snap::encode(&back, 5), good);
    for n in 0..good.len() {
        assert!(snap::decode(&good[..n], CAP).is_err(), "truncated to {n}");
    }
    let mut t = good.clone();
    t.push(0);
    assert!(snap::decode(&t, CAP).is_err());
    for i in 0..good.len() {
        let mut t = good.clone();
        t[i] ^= 1;
        assert!(snap::decode(&t, CAP).is_err(), "flip at {i}");
    }
    let mut t = good.clone();
    t[7] = 2; // a future version
    assert_eq!(snap::decode(&t, CAP).err(), Some(DecodeError::BadMagic));
    assert_eq!(
        snap::decode(b"FSNAXXXX....", CAP).err(),
        Some(DecodeError::BadMagic)
    );
    // a hostile slot count with a valid checksum must not allocate or be believed
    let mut h = Vec::new();
    h.extend_from_slice(&snap::MAGIC);
    h.extend_from_slice(&[0; 16]);
    h.extend_from_slice(&u32::MAX.to_le_bytes());
    h.extend_from_slice(&0u32.to_le_bytes());
    let crc = ffs::crc32c(&h);
    h.extend_from_slice(&crc.to_le_bytes());
    assert_eq!(snap::decode(&h, CAP).err(), Some(DecodeError::TooManySlots));
    // too much content for the capacity
    assert!(matches!(snap::decode(&good, 10), Err(DecodeError::Tree(_))));
}
