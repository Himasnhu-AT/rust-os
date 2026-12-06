//! Fuzz-style test: mount randomly mutated images and exercise them. Nothing may panic or hang.
//! (Mutated blocks are usually re-sealed with a valid checksum so the structural parser, not just
//! the checksum, is exercised.) Deterministic: failures reproduce from the iteration number.
mod common;
use common::*;
use ffs::{BLOCK_SIZE, Fs, check, seal};

const BLOCKS: u64 = 160;

fn base() -> (RamDisk, Vec<u32>) {
    let mut fs = Fs::mount(fresh(BLOCKS, 128)).unwrap();
    fs.mkdir("/d").unwrap();
    fs.mkdir("/d/e").unwrap();
    fs.write_file("/d/a", &pat(1, 9000)).unwrap();
    fs.write_file("/big", &pat(2, 50_000)).unwrap();
    fs.link("/d/a", "/d/e/alias").unwrap();
    for i in 0..70 {
        fs.create(&format!("/d/e/n{i}")).unwrap(); // second directory block
    }
    let l = fs.layout();
    let mut hot: Vec<u32> = vec![
        0,
        l.journal_start,
        l.journal_start + 1,
        l.journal_start + 2,
        l.bitmap_start,
    ];
    hot.extend(l.itable_start..l.itable_start + l.itable_len);
    for p in ["/", "/d", "/d/e", "/big"] {
        hot.extend(fs.block_map(p).unwrap());
    }
    (fs.into_device(), hot)
}

/// Mutates one block in place; returns its number.
fn mutate(d: &mut RamDisk, rng: &mut Rng, hot: &[u32]) -> u32 {
    let b = if rng.below(10) < 8 {
        hot[rng.below(hot.len() as u64) as usize]
    } else {
        rng.below(BLOCKS) as u32
    };
    let mut raw = [0u8; BLOCK_SIZE];
    raw.copy_from_slice(d.raw(u64::from(b)));
    match rng.below(6) {
        0 => raw[rng.below(BLOCK_SIZE as u64) as usize] ^= 1 << rng.below(8),
        1 => raw[rng.below(4092) as usize] = rng.next() as u8,
        2 => raw[..4092].fill(0),
        3 => raw[..4092].fill(0xFF),
        4 => {
            let from = hot[rng.below(hot.len() as u64) as usize];
            raw.copy_from_slice(d.raw(u64::from(from)));
        }
        _ => {
            // small field overwrite near the start (counts, pointers, magic numbers)
            let at = rng.below(64) as usize * 4;
            raw[at..at + 4].copy_from_slice(&(rng.next() as u32).to_le_bytes());
        }
    }
    if rng.below(4) != 0 {
        seal(b, &mut raw);
    }
    d.raw_mut(u64::from(b)).copy_from_slice(&raw);
    b
}

fn exercise(mut fs: Fs<RamDisk>, rng: &mut Rng) {
    let _ = snapshot_bounded(&mut fs);
    let paths = ["/d", "/d/e", "/big", "/d/a", "/new", "/d/e/n3", "/x/y"];
    for _ in 0..12 {
        let p = paths[rng.below(paths.len() as u64) as usize];
        let q = paths[rng.below(paths.len() as u64) as usize];
        let _ = match rng.below(9) {
            0 => fs.create(p).map(drop),
            1 => fs.mkdir(p).map(drop),
            2 => fs.unlink(p),
            3 => fs.rmdir(p),
            4 => fs.rename(p, q),
            5 => fs.write_file(p, &pat(5, rng.below(20_000) as usize)),
            6 => fs.link(p, q),
            7 => fs.open(p).and_then(|h| {
                let r = fs.truncate(&h, rng.below(30_000));
                let _ = fs.close(h);
                r
            }),
            _ => fs.stat(p).map(drop),
        };
    }
    let mut disk = fs.into_device();
    let _ = check(&mut disk);
}

/// Like snapshot but tolerant of anything; bounded so a corrupt tree cannot loop forever.
fn snapshot_bounded(fs: &mut Fs<RamDisk>) -> Result<(), ffs::Error> {
    let mut stack = vec!["/".to_string()];
    let mut budget = 2000;
    while let Some(dir) = stack.pop() {
        for e in fs.readdir(&dir)? {
            budget -= 1;
            if budget == 0 {
                return Ok(());
            }
            let path = if dir == "/" {
                format!("/{}", e.name)
            } else {
                format!("{dir}/{}", e.name)
            };
            match e.kind {
                ffs::FileKind::File => {
                    let _ = fs.read_file(&path)?;
                }
                ffs::FileKind::Dir => {
                    if path.len() < 200 {
                        stack.push(path);
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn mutated_images_never_panic() {
    let (pristine, hot) = base();
    let mut mounted = 0;
    let iterations = 4000;
    for i in 0..iterations {
        let mut rng =
            Rng(0x9E37_79B9_7F4A_7C15 ^ (i as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03));
        let mut d = pristine.clone();
        for _ in 0..1 + rng.below(4) {
            mutate(&mut d, &mut rng, &hot);
        }
        let mut fsck_copy = d.clone();
        let _ = check(&mut fsck_copy); // fsck on the raw damaged image must also be safe
        if let Ok(fs) = Fs::mount(d) {
            mounted += 1;
            exercise(fs, &mut rng);
        }
    }
    assert!(
        mounted > iterations / 5,
        "too few images mounted ({mounted}); the fuzzer is not reaching the parser"
    );
}

#[test]
fn degenerate_images_are_rejected() {
    for fill in [0x00u8, 0xFF, 0xA5] {
        let mut d = RamDisk::new(128);
        for b in 0..128 {
            d.raw_mut(b).fill(fill);
        }
        assert!(Fs::mount(d.clone()).is_err());
        assert!(check(&mut d).is_err());
    }
    // a validly sealed superblock with absurd geometry
    for (total, inodes) in [
        (0u32, 0u32),
        (u32::MAX, 1),
        (128, u32::MAX),
        (128, 1_000_000),
        (3, 3),
    ] {
        let mut d = RamDisk::new(128);
        let mut raw = [0u8; BLOCK_SIZE];
        raw[..8].copy_from_slice(b"FERRITEF");
        raw[8..12].copy_from_slice(&1u32.to_le_bytes());
        raw[12..16].copy_from_slice(&total.to_le_bytes());
        raw[16..20].copy_from_slice(&inodes.to_le_bytes());
        seal(0, &mut raw);
        d.raw_mut(0).copy_from_slice(&raw);
        assert!(
            Fs::mount(d.clone()).is_err(),
            "geometry {total}/{inodes} must be refused"
        );
        assert!(check(&mut d).is_err());
    }
}
