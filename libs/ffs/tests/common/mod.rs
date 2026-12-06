#![allow(dead_code)]
//! RamDisk with fault injection plus helpers shared by the ffs tests.

use ffs::{BLOCK_SIZE, BlockDevice, Error, FileKind, Fs, IoError};
use std::collections::BTreeMap;

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[derive(Clone, Copy, Debug)]
pub enum PowerLoss {
    /// Every write that reached the device cache survives, in order.
    KeepAll,
    /// Every write since the last flush is lost.
    DropAll,
    /// A random subset of the unflushed writes survives, in random order (a reordering cache).
    Random(u64),
}

/// In-memory disk with a volatile write cache (writes reach `persisted` only on flush) and
/// injectable faults.
#[derive(Clone)]
pub struct RamDisk {
    persisted: Vec<u8>,
    pending: Vec<(u64, Vec<u8>)>,
    pub writes: u64,
    pub flushes: u64,
    /// (index of the write that crashes the machine, bytes of it that still land: None = none).
    pub crash_at: Option<(u64, Option<usize>)>,
    crashed: bool,
    /// Flushes return Ok but do nothing.
    pub drop_flushes: bool,
    /// (block a write is aimed at, block it lands on instead); fires once.
    pub misdirect: Option<(u64, u64)>,
}

impl RamDisk {
    pub fn new(blocks: u64) -> Self {
        RamDisk {
            persisted: vec![0; blocks as usize * BLOCK_SIZE],
            pending: Vec::new(),
            writes: 0,
            flushes: 0,
            crash_at: None,
            crashed: false,
            drop_flushes: false,
            misdirect: None,
        }
    }

    fn apply(&mut self, b: u64, data: &[u8]) {
        let o = b as usize * BLOCK_SIZE;
        self.persisted[o..o + BLOCK_SIZE].copy_from_slice(data);
    }

    /// Makes all cached writes durable (test setup helper, not a fault).
    pub fn settle(&mut self) {
        for (b, d) in std::mem::take(&mut self.pending) {
            self.apply(b, &d);
        }
    }

    pub fn reset_counters(&mut self) {
        self.writes = 0;
        self.flushes = 0;
    }

    /// The disk as found after the power came back.
    pub fn power_loss(&self, mode: PowerLoss) -> RamDisk {
        let mut d = RamDisk::new(self.persisted.len() as u64 / BLOCK_SIZE as u64);
        d.persisted = self.persisted.clone();
        let mut pending = self.pending.clone();
        match mode {
            PowerLoss::KeepAll => {}
            PowerLoss::DropAll => pending.clear(),
            PowerLoss::Random(seed) => {
                let mut r = Rng(seed | 1);
                pending.retain(|_| r.below(2) == 0);
                for i in (1..pending.len()).rev() {
                    pending.swap(i, r.below(i as u64 + 1) as usize);
                }
            }
        }
        for (b, data) in pending {
            d.apply(b, &data);
        }
        d
    }

    pub fn raw(&self, b: u64) -> &[u8] {
        &self.persisted[b as usize * BLOCK_SIZE..(b as usize + 1) * BLOCK_SIZE]
    }
    pub fn raw_mut(&mut self, b: u64) -> &mut [u8] {
        &mut self.persisted[b as usize * BLOCK_SIZE..(b as usize + 1) * BLOCK_SIZE]
    }
    pub fn flip_bit(&mut self, b: u64, bit: usize) {
        self.settle();
        self.raw_mut(b)[bit / 8] ^= 1 << (bit % 8);
    }
    pub fn copy_block(&mut self, from: u64, to: u64) {
        self.settle();
        let src = self.raw(from).to_vec();
        self.raw_mut(to).copy_from_slice(&src);
    }
}

impl BlockDevice for RamDisk {
    fn block_count(&self) -> u64 {
        (self.persisted.len() / BLOCK_SIZE) as u64
    }
    fn read_block(&mut self, block: u64, buf: &mut [u8; BLOCK_SIZE]) -> Result<(), IoError> {
        if self.crashed {
            return Err(IoError::Device);
        }
        if block >= self.block_count() {
            return Err(IoError::OutOfRange);
        }
        match self.pending.iter().rev().find(|(b, _)| *b == block) {
            Some((_, d)) => buf.copy_from_slice(d),
            None => buf.copy_from_slice(self.raw(block)),
        }
        Ok(())
    }
    fn write_block(&mut self, block: u64, buf: &[u8; BLOCK_SIZE]) -> Result<(), IoError> {
        if self.crashed {
            return Err(IoError::Device);
        }
        if block >= self.block_count() {
            return Err(IoError::OutOfRange);
        }
        let idx = self.writes;
        self.writes += 1;
        if let Some((n, torn)) = self.crash_at
            && idx == n
        {
            self.crashed = true;
            if let Some(k) = torn {
                let mut img = match self.pending.iter().rev().find(|(b, _)| *b == block) {
                    Some((_, d)) => d.clone(),
                    None => self.raw(block).to_vec(),
                };
                img[..k].copy_from_slice(&buf[..k]);
                self.pending.push((block, img));
            }
            return Err(IoError::Device);
        }
        let mut target = block;
        if let Some((from, to)) = self.misdirect
            && from == block
        {
            target = to;
            self.misdirect = None;
        }
        self.pending.push((target, buf.to_vec()));
        Ok(())
    }
    fn flush(&mut self) -> Result<(), IoError> {
        if self.crashed {
            return Err(IoError::Device);
        }
        self.flushes += 1;
        if !self.drop_flushes {
            self.settle();
        }
        Ok(())
    }
}

pub fn fresh(blocks: u64, inodes: u32) -> RamDisk {
    let mut d = RamDisk::new(blocks);
    Fs::format(&mut d, inodes).unwrap();
    d.reset_counters();
    d
}

pub fn pat(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| {
            seed.wrapping_mul(31)
                .wrapping_add((i % 251) as u8)
                .wrapping_add((i / 251) as u8)
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: FileKind,
    pub nlink: u16,
    pub data: Vec<u8>,
}
pub type Snapshot = BTreeMap<String, Node>;

/// Everything visible through the public API, or the first error met while reading it.
pub fn snapshot<D: BlockDevice>(fs: &mut Fs<D>) -> Result<Snapshot, Error> {
    let mut out = Snapshot::new();
    let st = fs.stat("/")?;
    out.insert(
        "/".into(),
        Node {
            kind: st.kind,
            nlink: st.nlink,
            data: vec![],
        },
    );
    let mut stack = vec!["/".to_string()];
    let mut budget = 10_000;
    while let Some(dir) = stack.pop() {
        for e in fs.readdir(&dir)? {
            budget -= 1;
            assert!(budget > 0, "directory tree does not terminate");
            let path = if dir == "/" {
                format!("/{}", e.name)
            } else {
                format!("{dir}/{}", e.name)
            };
            let st = fs.stat(&path)?;
            let data = match e.kind {
                FileKind::File => fs.read_file(&path)?,
                FileKind::Dir => {
                    stack.push(path.clone());
                    vec![]
                }
            };
            out.insert(
                path,
                Node {
                    kind: e.kind,
                    nlink: st.nlink,
                    data,
                },
            );
        }
    }
    Ok(out)
}

pub type Op = Box<dyn Fn(&mut Fs<RamDisk>) -> Result<(), Error>>;

fn op<F: Fn(&mut Fs<RamDisk>) -> Result<(), Error> + 'static>(f: F) -> Op {
    Box::new(f)
}

/// A mixed workload touching every operation; each element is one user-visible operation.
pub fn workload() -> Vec<Op> {
    vec![
        op(|fs| fs.mkdir("/a").map(drop)),
        op(|fs| fs.mkdir("/a/b").map(drop)),
        op(|fs| fs.write_file("/a/f", &pat(1, 5000))),
        op(|fs| fs.write_file("/g", &pat(2, 100))),
        op(|fs| fs.write_file("/a/f", &pat(3, 60000))), // replaces, now needs the indirect block
        op(|fs| fs.rename("/g", "/a/b/g2")),
        op(|fs| fs.rename("/a/f", "/a/b/g2")), // atomic replace of an existing name
        op(|fs| fs.link("/a/b/g2", "/h")),
        op(|fs| fs.unlink("/a/b/g2")),
        op(|fs| {
            let h = fs.open("/h")?;
            fs.truncate(&h, 10000)?;
            fs.close(h)
        }),
        op(|fs| {
            let h = fs.open("/h")?;
            fs.write(&h, 6000, b"xyz")?;
            fs.close(h)
        }),
        op(|fs| fs.mkdir("/c").map(drop)),
        op(|fs| fs.rename("/a/b", "/c/b")), // directory across parents
        op(|fs| {
            let h = fs.open("/h")?;
            fs.unlink("/h")?; // unlink while open: data kept until close
            fs.close(h)
        }),
        op(|fs| fs.rmdir("/c/b")),
        op(|fs| fs.rmdir("/c")),
        op(|fs| fs.write_file("/big", &pat(9, 40000))),
        op(|fs| {
            let h = fs.open("/big")?;
            fs.truncate(&h, 100)?;
            fs.close(h)
        }),
    ]
}
