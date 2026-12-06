//! Bit rot, torn and misdirected writes must be detected, never returned as data.
mod common;
use common::*;
use ffs::{BLOCK_SIZE, Error, Fs, Issue, check, seal};

const BLOCKS: u64 = 256;

fn populated() -> Fs<RamDisk> {
    let mut fs = Fs::mount(fresh(BLOCKS, 32)).unwrap();
    fs.mkdir("/d1").unwrap();
    fs.mkdir("/d2").unwrap();
    fs.write_file("/d1/small", &pat(1, 100)).unwrap();
    fs.write_file("/d1/mid", &pat(2, 9000)).unwrap();
    fs.write_file("/big", &pat(3, 60_000)).unwrap(); // uses the indirect block
    fs.write_file("/d2/other", &pat(4, 5000)).unwrap();
    fs.link("/d1/small", "/d2/alias").unwrap();
    fs
}

#[test]
fn bit_flip_in_any_block_is_detected_never_wrong_data() {
    let mut fs = populated();
    let layout = fs.layout();
    let original = snapshot(&mut fs).unwrap();
    let in_use: Vec<bool> = (0..layout.total_blocks)
        .map(|b| b == 0 || (b >= layout.bitmap_start && fs.block_allocated(b).unwrap()))
        .collect();
    let pristine = fs.into_device();
    assert!(in_use.iter().filter(|&&u| u).count() > 25);
    let journal = layout.journal_start..layout.journal_start + layout.journal_len;

    for b in 0..layout.total_blocks {
        for bit in [0usize, 777, 20_000, BLOCK_SIZE * 8 - 1] {
            let mut d = pristine.clone();
            d.flip_bit(u64::from(b), bit);
            let mut fsck_disk = d.clone();
            let mounted = Fs::mount(d);
            let mut detected = false;
            match mounted {
                Err(Error::Checksum { block }) => {
                    assert_eq!(block, b, "mount blamed the wrong block");
                    detected = true;
                }
                Err(e) => panic!("block {b} bit {bit}: unexpected mount error {e:?}"),
                Ok(mut fs) => match snapshot(&mut fs) {
                    Ok(s) => assert_eq!(s, original, "block {b} bit {bit}: WRONG DATA returned"),
                    Err(Error::Checksum { block }) => {
                        assert_eq!(block, b, "read blamed the wrong block");
                        detected = true;
                    }
                    Err(e) => panic!("block {b} bit {bit}: unexpected error {e:?}"),
                },
            }
            match check(&mut fsck_disk) {
                Err(Error::Checksum { block }) => {
                    assert_eq!(block, b);
                    detected = true;
                }
                Err(e) => panic!("fsck error {e:?}"),
                Ok(rep) => {
                    if !rep.is_clean() {
                        assert!(
                            rep.issues.contains(&Issue::Unreadable { block: b }),
                            "block {b}: {:?}",
                            rep.issues
                        );
                        detected = true;
                    }
                }
            }
            if in_use[b as usize] {
                assert!(
                    detected,
                    "bit flip in in-use block {b} (bit {bit}) went unnoticed"
                );
            } else if !journal.contains(&b) {
                // free data blocks hold no data: nothing to detect
                assert!(!detected || b >= layout.data_start);
            }
        }
    }
}

#[test]
fn flipped_file_data_block_fails_that_file_only() {
    let mut fs = populated();
    let blocks = fs.block_map("/d1/mid").unwrap();
    let victim = blocks[1];
    let mut d = fs.into_device();
    d.flip_bit(u64::from(victim), 4242);
    let mut fs = Fs::mount(d).unwrap();
    assert_eq!(
        fs.read_file("/d1/mid"),
        Err(Error::Checksum { block: victim })
    );
    let h = fs.open("/d1/mid").unwrap();
    let mut buf = [0u8; 10];
    assert!(
        fs.read(&h, 0, &mut buf).is_ok(),
        "the undamaged first block is still readable"
    );
    assert_eq!(
        fs.read(&h, 5000, &mut buf),
        Err(Error::Checksum { block: victim })
    );
    // overwriting the damaged block's range partially needs its old bytes: refused, not zero-filled
    assert_eq!(
        fs.write(&h, 5000, b"x"),
        Err(Error::Checksum { block: victim })
    );
    fs.close(h).unwrap();
    assert_eq!(fs.read_file("/big").unwrap(), pat(3, 60_000));
    // replacing the whole file is fine and heals it
    fs.write_file("/d1/mid", b"new").unwrap();
    assert_eq!(fs.read_file("/d1/mid").unwrap(), b"new");
}

#[test]
fn damaged_bitmap_blocks_allocation_instead_of_double_allocating() {
    let fs = populated();
    let bm = fs.layout().bitmap_start;
    let mut d = fs.into_device();
    d.flip_bit(u64::from(bm), 9);
    let mut fs = Fs::mount(d).unwrap();
    assert_eq!(
        fs.write_file("/x", b"data"),
        Err(Error::Checksum { block: bm })
    );
}

#[test]
fn misdirected_write_is_detected_where_it_lands() {
    let mut fs = Fs::mount(fresh(BLOCKS, 32)).unwrap();
    fs.write_file("/victim", &pat(1, 3000)).unwrap();
    let victim_block = fs.block_map("/victim").unwrap()[0];
    // The next data block the allocator hands out:
    let target = (fs.layout().data_start..fs.layout().total_blocks)
        .find(|&b| !fs.block_allocated(b).unwrap())
        .unwrap();
    fs.device_mut().misdirect = Some((u64::from(target), u64::from(victim_block)));
    // The write of the new file's data (aimed at `target`) lands on the victim's block instead.
    fs.write_file("/new", &pat(2, 3000)).unwrap();
    assert!(fs.device().misdirect.is_none(), "the fault must have fired");
    assert_eq!(
        fs.read_file("/victim"),
        Err(Error::Checksum {
            block: victim_block
        })
    );
    // the intended target was never written: it fails too rather than reading as zeros
    assert_eq!(fs.read_file("/new"), Err(Error::Checksum { block: target }));
    let mut d = fs.into_device();
    let rep = check(&mut d).unwrap();
    assert!(
        rep.issues.contains(&Issue::Unreadable {
            block: victim_block
        }),
        "{:?}",
        rep.issues
    );
}

#[test]
fn block_image_copied_to_the_wrong_address_fails_verification() {
    let mut fs = Fs::mount(fresh(BLOCKS, 32)).unwrap();
    fs.write_file("/a", &pat(1, 3000)).unwrap();
    fs.write_file("/b", &pat(2, 3000)).unwrap();
    let (ba, bb) = (
        fs.block_map("/a").unwrap()[0],
        fs.block_map("/b").unwrap()[0],
    );
    let mut d = fs.into_device();
    d.copy_block(u64::from(ba), u64::from(bb)); // a perfectly sealed block, but for another address
    let mut raw = [0u8; BLOCK_SIZE];
    raw.copy_from_slice(d.raw(u64::from(bb)));
    assert!(!ffs::verify(bb, &raw));
    seal(bb, &mut raw); // re-sealing for the right address is the only way to make it valid
    assert!(ffs::verify(bb, &raw));
    let mut fs = Fs::mount(d).unwrap();
    assert_eq!(fs.read_file("/b"), Err(Error::Checksum { block: bb }));
    assert_eq!(fs.read_file("/a").unwrap(), pat(1, 3000));
}

#[test]
fn torn_write_of_a_live_block_is_detected() {
    let mut fs = populated();
    let victim = fs.block_map("/big").unwrap()[3];
    let mut d = fs.into_device();
    // power fails while the block is rewritten in place (sector granularity: half old, half new)
    let other = pat(77, BLOCK_SIZE);
    d.raw_mut(u64::from(victim))[..2048].copy_from_slice(&other[..2048]);
    let mut fs = Fs::mount(d).unwrap();
    assert_eq!(fs.read_file("/big"), Err(Error::Checksum { block: victim }));
}

#[test]
fn corrupt_but_validly_sealed_metadata_is_an_error_not_a_panic() {
    let mut fs = populated();
    let dir_block = fs.block_map("/d1").unwrap()[0];
    let mut d = fs.into_device();
    let mut raw = [0u8; BLOCK_SIZE];
    raw.copy_from_slice(d.raw(u64::from(dir_block)));
    raw[0..4].copy_from_slice(&9999u32.to_le_bytes()); // entry points at a nonexistent inode
    seal(dir_block, &mut raw);
    d.raw_mut(u64::from(dir_block)).copy_from_slice(&raw);
    let mut fsck = d.clone();
    let rep = check(&mut fsck).unwrap();
    assert!(
        rep.issues
            .iter()
            .any(|i| matches!(i, Issue::BadEntry { .. })),
        "{:?}",
        rep.issues
    );
    let mut fs = Fs::mount(d).unwrap();
    assert!(matches!(fs.readdir("/d1"), Err(Error::Corrupt(_))));
}

#[test]
fn fsck_reports_link_count_and_leak_errors() {
    let mut fs = populated();
    let layout = fs.layout();
    let mut d = {
        fs.unlink("/d2/alias").unwrap();
        fs.into_device()
    };
    assert!(check(&mut d).unwrap().is_clean());
    // forge: bump an inode's link count (sealed correctly) -> LinkCount issue
    let (blk, off) = (layout.itable_start, 2 * 64);
    let mut raw = [0u8; BLOCK_SIZE];
    raw.copy_from_slice(d.raw(u64::from(blk)));
    raw[off + 2] += 1;
    seal(blk, &mut raw);
    d.raw_mut(u64::from(blk)).copy_from_slice(&raw);
    let rep = check(&mut d).unwrap();
    assert!(
        rep.issues
            .iter()
            .any(|i| matches!(i, Issue::LinkCount { ino: 2, .. })),
        "{:?}",
        rep.issues
    );
}
