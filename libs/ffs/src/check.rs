//! Offline consistency checker (fsck). Read-only: it never modifies the device.

use crate::disk::{
    DIRENTS_PER_BLOCK, FileKind, Inode, Layout, MAX_FILE_BLOCKS, NDIRECT, PAYLOAD, PTRS_PER_BLOCK,
    ROOT_INO, decode_dirent, get_u32, read_all_inodes, read_layout, read_payload,
};
use crate::{BlockDevice, Error, journal};
use alloc::vec;
use alloc::vec::Vec;

/// One inconsistency found by [`check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issue {
    /// A committed journal transaction has not been replayed yet (mount replays it).
    JournalPending,
    /// The journal is damaged beyond a torn commit write.
    JournalCorrupt,
    /// A block failed its checksum (bit rot, torn or misdirected write).
    Unreadable {
        /// Address of the block.
        block: u32,
    },
    /// The root inode is missing or not a directory; nothing below it can be checked.
    RootInvalid,
    /// An inode violates an invariant.
    BadInode {
        /// Inode number.
        ino: u32,
        /// What is wrong.
        why: &'static str,
    },
    /// A directory entry violates an invariant.
    BadEntry {
        /// Directory inode.
        dir: u32,
        /// What is wrong.
        why: &'static str,
    },
    /// A block pointer is outside the data area.
    BadPointer {
        /// Owning inode.
        ino: u32,
        /// The pointer value.
        block: u32,
    },
    /// Two owners claim the same block.
    CrossLinked {
        /// The block.
        block: u32,
        /// The second claimant.
        ino: u32,
    },
    /// An inode's link count disagrees with the number of directory references.
    LinkCount {
        /// Inode number.
        ino: u32,
        /// Count implied by the directory tree.
        expected: u32,
        /// Count stored in the inode.
        found: u16,
    },
    /// An allocated inode with no links (a leftover of unlink-while-open; mount frees these).
    Orphan {
        /// Inode number.
        ino: u32,
    },
    /// An allocated inode that no directory refers to.
    Unreachable {
        /// Inode number.
        ino: u32,
    },
    /// A directory's parent pointer disagrees with where it is linked.
    ParentMismatch {
        /// Directory inode.
        dir: u32,
    },
    /// A directory is linked from two places (cycle or alias).
    DirectoryLoop {
        /// Directory inode.
        ino: u32,
    },
    /// A file has blocks beyond its size.
    BlocksPastEnd {
        /// Inode number.
        ino: u32,
    },
    /// The bitmap disagrees with the blocks actually in use (leak when `marked`, else missing mark).
    BitmapMismatch {
        /// The block.
        block: u32,
        /// What the bitmap says.
        marked: bool,
    },
}

/// Result of [`check`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    /// Every inconsistency found; empty means the filesystem is consistent.
    pub issues: Vec<Issue>,
    /// Allocated inodes reachable from the root.
    pub inodes_in_use: u32,
    /// Data-area blocks owned by reachable inodes.
    pub blocks_in_use: u32,
}

impl Report {
    /// True when no inconsistency was found.
    pub fn is_clean(&self) -> bool {
        self.issues.is_empty()
    }
}

struct Walk<'a, D: BlockDevice> {
    dev: &'a mut D,
    l: Layout,
    claimed: Vec<bool>,
    issues: Vec<Issue>,
    blocks: u32,
}

impl<D: BlockDevice> Walk<'_, D> {
    /// Claims and verifies one block owned by `ino`; returns its payload if readable.
    fn claim(
        &mut self,
        ino: u32,
        b: u32,
    ) -> Result<Option<alloc::boxed::Box<crate::Payload>>, Error> {
        if b < self.l.data_start || b >= self.l.total_blocks {
            self.issues.push(Issue::BadPointer { ino, block: b });
            return Ok(None);
        }
        if core::mem::replace(&mut self.claimed[b as usize], true) {
            self.issues.push(Issue::CrossLinked { block: b, ino });
            return Ok(None);
        }
        self.blocks += 1;
        match read_payload(self.dev, b) {
            Ok(p) => Ok(Some(p)),
            Err(Error::Io(e)) => Err(Error::Io(e)),
            Err(_) => {
                self.issues.push(Issue::Unreadable { block: b });
                Ok(None)
            }
        }
    }

    /// Claims every block of an inode; returns the data/dir block list by index (0 for holes).
    fn claim_inode(&mut self, ino: u32, inode: &Inode) -> Result<Vec<u32>, Error> {
        let mut ptrs: Vec<u32> = inode.direct.to_vec();
        if inode.indirect != 0 {
            if let Some(ind) = self.claim(ino, inode.indirect)? {
                for i in 0..PTRS_PER_BLOCK {
                    ptrs.push(get_u32(&ind[..], i * 4));
                }
            } else {
                ptrs.resize(MAX_FILE_BLOCKS, 0);
            }
        } else {
            ptrs.resize(MAX_FILE_BLOCKS, 0);
        }
        debug_assert_eq!(ptrs.len(), NDIRECT + PTRS_PER_BLOCK);
        let needed = inode.size.div_ceil(PAYLOAD as u64);
        for (idx, &b) in ptrs.iter().enumerate() {
            if b == 0 {
                continue;
            }
            if idx as u64 >= needed {
                self.issues.push(Issue::BlocksPastEnd { ino });
            }
            self.claim(ino, b)?;
        }
        Ok(ptrs)
    }
}

/// Checks the filesystem on `dev`. `Err` means the device could not be read or the superblock is
/// unusable (nothing can be said about the rest); everything else is reported as [`Issue`]s.
/// Expects an unmounted device; run it after `mount` has replayed the journal.
pub fn check<D: BlockDevice>(dev: &mut D) -> Result<Report, Error> {
    let l = read_layout(dev)?;
    let mut rep = Report::default();
    match journal::read_state(dev, &l) {
        Ok(journal::State::Idle { .. }) => {}
        Ok(journal::State::Committed(_)) => rep.issues.push(Issue::JournalPending),
        Err(Error::Io(e)) => return Err(Error::Io(e)),
        Err(Error::Checksum { block }) => rep.issues.push(Issue::Unreadable { block }),
        Err(_) => rep.issues.push(Issue::JournalCorrupt),
    }

    let mut bitmap = Vec::new();
    for i in 0..l.bitmap_len {
        match read_payload(dev, l.bitmap_start + i) {
            Ok(p) => bitmap.push(Some(p)),
            Err(Error::Io(e)) => return Err(Error::Io(e)),
            Err(_) => {
                rep.issues.push(Issue::Unreadable {
                    block: l.bitmap_start + i,
                });
                bitmap.push(None);
            }
        }
    }
    let mut table: Vec<Option<Inode>> = Vec::new();
    for (ino, r) in read_all_inodes(dev, &l)?.into_iter().enumerate() {
        match r {
            Ok(i) => table.push(Some(i)),
            Err(Error::Checksum { block }) => {
                if !rep.issues.contains(&Issue::Unreadable { block }) {
                    rep.issues.push(Issue::Unreadable { block });
                }
                table.push(None);
            }
            Err(_) => {
                rep.issues.push(Issue::BadInode {
                    ino: ino as u32,
                    why: "undecodable inode",
                });
                table.push(None);
            }
        }
    }
    let n = l.inode_count as usize;
    table.resize(n + 1, None);

    match table[ROOT_INO as usize] {
        Some(r) if r.kind == Some(FileKind::Dir) => {}
        _ => {
            rep.issues.push(Issue::RootInvalid);
            return Ok(rep);
        }
    }

    let mut w = Walk {
        dev,
        l,
        claimed: vec![false; l.total_blocks as usize],
        issues: Vec::new(),
        blocks: 0,
    };
    let mut refs = vec![0u32; n + 1];
    let mut subdirs = vec![0u32; n + 1];
    let mut visited = vec![false; n + 1];
    visited[ROOT_INO as usize] = true;
    refs[ROOT_INO as usize] = 1;
    let mut stack = vec![ROOT_INO];
    while let Some(d) = stack.pop() {
        let Some(dinode) = table[d as usize] else {
            continue;
        };
        if !dinode.size.is_multiple_of(PAYLOAD as u64)
            || dinode.size / PAYLOAD as u64 > MAX_FILE_BLOCKS as u64
        {
            w.issues.push(Issue::BadInode {
                ino: d,
                why: "directory size",
            });
            continue;
        }
        let ptrs = w.claim_inode(d, &dinode)?;
        for &b in ptrs.iter().take((dinode.size / PAYLOAD as u64) as usize) {
            if b == 0 {
                w.issues.push(Issue::BadInode {
                    ino: d,
                    why: "hole in directory",
                });
                continue;
            }
            let Ok(p) = read_payload(w.dev, b) else {
                continue;
            }; // already reported by claim
            for slot in 0..DIRENTS_PER_BLOCK {
                let (ci, _name) = match decode_dirent(&p[..], slot, l.inode_count) {
                    Ok(Some(e)) => e,
                    Ok(None) => continue,
                    Err(_) => {
                        w.issues.push(Issue::BadEntry {
                            dir: d,
                            why: "undecodable entry",
                        });
                        continue;
                    }
                };
                let Some(child) = table[ci as usize] else {
                    continue;
                }; // table block unreadable: reported
                let Some(kind) = child.kind else {
                    w.issues.push(Issue::BadEntry {
                        dir: d,
                        why: "entry refers to a free inode",
                    });
                    continue;
                };
                refs[ci as usize] += 1;
                match kind {
                    FileKind::Dir => {
                        if core::mem::replace(&mut visited[ci as usize], true) {
                            w.issues.push(Issue::DirectoryLoop { ino: ci });
                            continue;
                        }
                        if child.parent != d {
                            w.issues.push(Issue::ParentMismatch { dir: ci });
                        }
                        subdirs[d as usize] += 1;
                        stack.push(ci);
                    }
                    FileKind::File => {
                        if refs[ci as usize] == 1 {
                            if child.size > crate::MAX_FILE_SIZE {
                                w.issues.push(Issue::BadInode {
                                    ino: ci,
                                    why: "file size",
                                });
                            }
                            w.claim_inode(ci, &child)?;
                        }
                    }
                }
            }
        }
    }

    let mut inodes_in_use = 0;
    for ino in 1..=n {
        let Some(i) = table[ino] else { continue };
        let Some(kind) = i.kind else { continue };
        let ino32 = ino as u32;
        if refs[ino] == 0 {
            // Still account for the blocks it owns, so an orphan is one finding, not a pile of leaks.
            w.claim_inode(ino32, &i)?;
            rep.issues.push(if i.nlink == 0 {
                Issue::Orphan { ino: ino32 }
            } else {
                Issue::Unreachable { ino: ino32 }
            });
            continue;
        }
        inodes_in_use += 1;
        let expected = match kind {
            FileKind::File => refs[ino],
            FileKind::Dir => 2 + subdirs[ino],
        };
        if u32::from(i.nlink) != expected {
            rep.issues.push(Issue::LinkCount {
                ino: ino32,
                expected,
                found: i.nlink,
            });
        }
    }

    if bitmap.iter().all(Option::is_some) {
        for g in 0..l.total_blocks {
            let expected = g < l.data_start || w.claimed[g as usize];
            let bb = (u64::from(g) / crate::disk::BITS_PER_BITMAP_BLOCK) as usize;
            let within = u64::from(g) % crate::disk::BITS_PER_BITMAP_BLOCK;
            let marked = bitmap[bb]
                .as_ref()
                .is_some_and(|p| p[(within / 8) as usize] >> (within % 8) & 1 == 1);
            if marked != expected {
                w.issues.push(Issue::BitmapMismatch { block: g, marked });
            }
        }
    }
    rep.issues.append(&mut w.issues);
    rep.inodes_in_use = inodes_in_use;
    rep.blocks_in_use = w.blocks;
    Ok(rep)
}
