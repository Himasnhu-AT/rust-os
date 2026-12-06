//! On-disk formats: sealed blocks, superblock, geometry, inodes, directory entries.

use crate::crc::Crc32c;
use crate::{BLOCK_SIZE, BlockDevice, Error};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

/// Usable bytes per block; the last 4 bytes hold the checksum.
pub const PAYLOAD: usize = BLOCK_SIZE - 4;
/// A raw, sealed block as stored on the device.
pub type Block = [u8; BLOCK_SIZE];
/// The checksummed part of a block.
pub type Payload = [u8; PAYLOAD];

/// Blocks reserved for the journal: descriptor, commit record, then up to [`MAX_TXN_BLOCKS`] images.
pub const JOURNAL_BLOCKS: u32 = 64;
/// Most metadata blocks one operation may modify.
pub const MAX_TXN_BLOCKS: usize = (JOURNAL_BLOCKS - 2) as usize;
/// Bytes per on-disk inode.
pub const INODE_SIZE: usize = 64;
/// Inodes per inode-table block.
pub const INODES_PER_BLOCK: u32 = (PAYLOAD / INODE_SIZE) as u32;
/// Direct block pointers per inode.
pub const NDIRECT: usize = 10;
/// Block pointers in one indirect block.
pub const PTRS_PER_BLOCK: usize = PAYLOAD / 4;
/// Most data blocks one file can have.
pub const MAX_FILE_BLOCKS: usize = NDIRECT + PTRS_PER_BLOCK;
/// Bytes per directory entry.
pub const DIRENT_SIZE: usize = 64;
/// Directory entries per directory block.
pub const DIRENTS_PER_BLOCK: usize = PAYLOAD / DIRENT_SIZE;
/// Blocks tracked by one bitmap block.
pub const BITS_PER_BITMAP_BLOCK: u64 = (PAYLOAD * 8) as u64;
/// The root directory's inode number. Inode 0 is never allocated.
pub const ROOT_INO: u32 = 1;

const MAGIC: &[u8; 8] = b"FERRITEF";
const VERSION: u32 = 1;
const MIN_DATA_BLOCKS: u64 = 8;

/// Checksum of a block: CRC32C over the block's own number followed by its payload. Binding the
/// address means a block written to the wrong place fails verification where it lands.
pub fn block_crc(block_no: u32, payload: &[u8]) -> u32 {
    let mut c = Crc32c::new();
    c.update(&block_no.to_le_bytes());
    c.update(payload);
    c.finish()
}

/// Writes the checksum footer for a block that lives at `block_no`.
pub fn seal(block_no: u32, raw: &mut Block) {
    let crc = block_crc(block_no, &raw[..PAYLOAD]);
    raw[PAYLOAD..].copy_from_slice(&crc.to_le_bytes());
}

/// True if the footer of `raw` matches its contents and the address `block_no`.
pub fn verify(block_no: u32, raw: &Block) -> bool {
    let mut stored = [0u8; 4];
    stored.copy_from_slice(&raw[PAYLOAD..]);
    u32::from_le_bytes(stored) == block_crc(block_no, &raw[..PAYLOAD])
}

pub(crate) fn sealed(block_no: u32, payload: &Payload) -> Block {
    let mut raw = [0u8; BLOCK_SIZE];
    raw[..PAYLOAD].copy_from_slice(payload);
    seal(block_no, &mut raw);
    raw
}

pub(crate) fn zero_payload() -> Box<Payload> {
    Box::new([0u8; PAYLOAD])
}

/// Reads and verifies one block.
pub(crate) fn read_payload<D: BlockDevice>(dev: &mut D, block: u32) -> Result<Box<Payload>, Error> {
    let mut raw = [0u8; BLOCK_SIZE];
    dev.read_block(u64::from(block), &mut raw)?;
    if !verify(block, &raw) {
        return Err(Error::Checksum { block });
    }
    let mut p = zero_payload();
    p.copy_from_slice(&raw[..PAYLOAD]);
    Ok(p)
}

pub(crate) fn write_payload<D: BlockDevice>(
    dev: &mut D,
    block: u32,
    payload: &Payload,
) -> Result<(), Error> {
    dev.write_block(u64::from(block), &sealed(block, payload))?;
    Ok(())
}

pub(crate) fn get_u32(p: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([p[off], p[off + 1], p[off + 2], p[off + 3]])
}
pub(crate) fn put_u32(p: &mut [u8], off: usize, v: u32) {
    p[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
pub(crate) fn get_u64(p: &[u8], off: usize) -> u64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&p[off..off + 8]);
    u64::from_le_bytes(b)
}
pub(crate) fn put_u64(p: &mut [u8], off: usize, v: u64) {
    p[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

/// Where everything lives on the device. Derived from just two superblock fields
/// (`total_blocks`, `inode_count`), so a superblock with inconsistent geometry cannot exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// Blocks in the filesystem (block 0 is the superblock).
    pub total_blocks: u32,
    /// Usable inodes (numbered 1..=inode_count).
    pub inode_count: u32,
    /// First journal block (descriptor); +1 is the commit record, +2.. are block images.
    pub journal_start: u32,
    /// Journal length in blocks.
    pub journal_len: u32,
    /// First block-bitmap block.
    pub bitmap_start: u32,
    /// Bitmap length in blocks.
    pub bitmap_len: u32,
    /// First inode-table block.
    pub itable_start: u32,
    /// Inode table length in blocks.
    pub itable_len: u32,
    /// First data block; everything before it is metadata.
    pub data_start: u32,
}

impl Layout {
    pub(crate) fn compute(total_blocks: u64, inode_count: u32) -> Result<Layout, Error> {
        if total_blocks > u64::from(u32::MAX) {
            return Err(Error::BadGeometry("more than 2^32 blocks"));
        }
        if inode_count == 0 || inode_count > (1 << 28) {
            return Err(Error::BadGeometry("inode count out of range"));
        }
        let bitmap_len = total_blocks.div_ceil(BITS_PER_BITMAP_BLOCK);
        let itable_len = (u64::from(inode_count) + 1).div_ceil(u64::from(INODES_PER_BLOCK));
        let journal_start = 1u64;
        let bitmap_start = journal_start + u64::from(JOURNAL_BLOCKS);
        let itable_start = bitmap_start + bitmap_len;
        let data_start = itable_start + itable_len;
        if data_start + MIN_DATA_BLOCKS > total_blocks {
            return Err(Error::BadGeometry("device too small for this layout"));
        }
        Ok(Layout {
            total_blocks: total_blocks as u32,
            inode_count,
            journal_start: journal_start as u32,
            journal_len: JOURNAL_BLOCKS,
            bitmap_start: bitmap_start as u32,
            bitmap_len: bitmap_len as u32,
            itable_start: itable_start as u32,
            itable_len: itable_len as u32,
            data_start: data_start as u32,
        })
    }

    pub(crate) fn commit_block(&self) -> u32 {
        self.journal_start + 1
    }

    pub(crate) fn inode_loc(&self, ino: u32) -> Result<(u32, usize), Error> {
        if ino == 0 || ino > self.inode_count {
            return Err(Error::Corrupt("inode number out of range"));
        }
        Ok((
            self.itable_start + ino / INODES_PER_BLOCK,
            (ino % INODES_PER_BLOCK) as usize * INODE_SIZE,
        ))
    }
}

pub(crate) fn encode_superblock(l: &Layout) -> Box<Payload> {
    let mut p = zero_payload();
    p[..8].copy_from_slice(MAGIC);
    put_u32(&mut p[..], 8, VERSION);
    put_u32(&mut p[..], 12, l.total_blocks);
    put_u32(&mut p[..], 16, l.inode_count);
    p
}

/// Reads block 0 and derives the layout, rejecting anything that is not exactly what `format` writes.
pub(crate) fn read_layout<D: BlockDevice>(dev: &mut D) -> Result<Layout, Error> {
    let p = read_payload(dev, 0)?;
    if &p[..8] != MAGIC {
        return Err(Error::BadSuperblock("bad magic"));
    }
    if get_u32(&p[..], 8) != VERSION {
        return Err(Error::BadSuperblock("unsupported version"));
    }
    let total = get_u32(&p[..], 12);
    let layout = Layout::compute(u64::from(total), get_u32(&p[..], 16))
        .map_err(|_| Error::BadSuperblock("inconsistent geometry"))?;
    if u64::from(total) > dev.block_count() {
        return Err(Error::BadSuperblock("filesystem larger than device"));
    }
    if p[20..].iter().any(|&b| b != 0) {
        return Err(Error::BadSuperblock("nonzero reserved bytes"));
    }
    Ok(layout)
}

/// File type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// Regular file.
    File,
    /// Directory.
    Dir,
}

/// In-memory inode. `kind == None` means the slot is free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Inode {
    pub kind: Option<FileKind>,
    pub nlink: u16,
    /// Parent directory (directories only; the root is its own parent).
    pub parent: u32,
    pub size: u64,
    pub direct: [u32; NDIRECT],
    pub indirect: u32,
}

impl Inode {
    pub const FREE: Inode = Inode {
        kind: None,
        nlink: 0,
        parent: 0,
        size: 0,
        direct: [0; NDIRECT],
        indirect: 0,
    };

    pub fn decode(s: &[u8]) -> Result<Inode, Error> {
        let kind = match s[0] {
            0 => None,
            1 => Some(FileKind::File),
            2 => Some(FileKind::Dir),
            _ => return Err(Error::Corrupt("unknown inode kind")),
        };
        let mut direct = [0u32; NDIRECT];
        for (i, d) in direct.iter_mut().enumerate() {
            *d = get_u32(s, 16 + i * 4);
        }
        Ok(Inode {
            kind,
            nlink: u16::from_le_bytes([s[2], s[3]]),
            parent: get_u32(s, 4),
            size: get_u64(s, 8),
            direct,
            indirect: get_u32(s, 56),
        })
    }

    pub fn encode(&self, s: &mut [u8]) {
        s[..INODE_SIZE].fill(0);
        s[0] = match self.kind {
            None => 0,
            Some(FileKind::File) => 1,
            Some(FileKind::Dir) => 2,
        };
        s[2..4].copy_from_slice(&self.nlink.to_le_bytes());
        put_u32(s, 4, self.parent);
        put_u64(s, 8, self.size);
        for (i, d) in self.direct.iter().enumerate() {
            put_u32(s, 16 + i * 4, *d);
        }
        put_u32(s, 56, self.indirect);
    }
}

/// Decodes directory slot `slot` of a directory block: `None` for a free slot.
pub(crate) fn decode_dirent(
    p: &[u8],
    slot: usize,
    inode_count: u32,
) -> Result<Option<(u32, String)>, Error> {
    let e = &p[slot * DIRENT_SIZE..(slot + 1) * DIRENT_SIZE];
    let ino = get_u32(e, 0);
    if ino == 0 {
        return Ok(None);
    }
    if ino > inode_count {
        return Err(Error::Corrupt("directory entry inode out of range"));
    }
    let len = usize::from(e[4]);
    if len == 0 || len > crate::NAME_MAX {
        return Err(Error::Corrupt("directory entry name length"));
    }
    let name = core::str::from_utf8(&e[5..5 + len])
        .map_err(|_| Error::Corrupt("directory entry name not UTF-8"))?;
    if name.contains(['/', '\0']) || name == "." || name == ".." {
        return Err(Error::Corrupt("directory entry name invalid"));
    }
    Ok(Some((ino, String::from(name))))
}

pub(crate) fn encode_dirent(p: &mut [u8], slot: usize, ino: u32, name: &str) {
    let e = &mut p[slot * DIRENT_SIZE..(slot + 1) * DIRENT_SIZE];
    e.fill(0);
    put_u32(e, 0, ino);
    e[4] = name.len() as u8; // callers validate name.len() <= NAME_MAX (59), so this never truncates
    e[5..5 + name.len()].copy_from_slice(name.as_bytes());
}

/// Reads all inode-table slots, in order of inode number (index 0 is the unused slot).
/// A block that fails its checksum yields `Err` entries for its inodes.
pub(crate) fn read_all_inodes<D: BlockDevice>(
    dev: &mut D,
    l: &Layout,
) -> Result<Vec<Result<Inode, Error>>, Error> {
    let mut out = Vec::new();
    for bi in 0..l.itable_len {
        let blk = l.itable_start + bi;
        match read_payload(dev, blk) {
            Ok(p) => {
                for slot in 0..INODES_PER_BLOCK as usize {
                    if out.len() as u64 > u64::from(l.inode_count) {
                        break;
                    }
                    out.push(Inode::decode(
                        &p[slot * INODE_SIZE..(slot + 1) * INODE_SIZE],
                    ));
                }
            }
            Err(Error::Io(e)) => return Err(Error::Io(e)),
            Err(e) => {
                for _ in 0..INODES_PER_BLOCK {
                    if out.len() as u64 > u64::from(l.inode_count) {
                        break;
                    }
                    out.push(Err(e.clone()));
                }
            }
        }
    }
    Ok(out)
}
