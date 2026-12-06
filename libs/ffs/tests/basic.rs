//! Functional behaviour: operations, limits, link counts, unlink-while-open, space exhaustion.
mod common;
use common::*;
use ffs::{Error, FileKind, Fs, MAX_FILE_SIZE, NAME_MAX, PATH_MAX, check, crc32c};

fn new_fs() -> Fs<RamDisk> {
    Fs::mount(fresh(512, 64)).unwrap()
}

fn assert_clean(fs: Fs<RamDisk>) {
    let mut d = fs.into_device();
    let r = check(&mut d).unwrap();
    assert!(r.is_clean(), "fsck: {:?}", r.issues);
}

#[test]
fn crc32c_known_vector() {
    assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    assert_eq!(crc32c(&[0u8; 32]), 0x8A91_36AA);
}

#[test]
fn files_roundtrip_including_indirect_and_holes() {
    let mut fs = Fs::mount(fresh(2048, 64)).unwrap();
    for (i, len) in [
        0usize,
        1,
        4091,
        4092,
        4093,
        40920,
        40921,
        100_000,
        MAX_FILE_SIZE as usize,
    ]
    .into_iter()
    .enumerate()
    {
        let path = format!("/f{i}");
        let data = pat(i as u8, len);
        fs.write_file(&path, &data).unwrap();
        assert_eq!(fs.read_file(&path).unwrap(), data, "len {len}");
        assert_eq!(fs.stat(&path).unwrap().size, len as u64);
    }
    assert_eq!(
        fs.write_file("/toobig", &vec![0; MAX_FILE_SIZE as usize + 1]),
        Err(Error::FileTooBig)
    );
    assert_eq!(
        fs.stat("/toobig"),
        Err(Error::NotFound),
        "failed write_file must not leave the file behind"
    );
    // sparse: write far past the end; the gap reads as zeros and costs no blocks
    fs.create("/sparse").unwrap();
    let h = fs.open("/sparse").unwrap();
    fs.write(&h, 50_000, b"end").unwrap();
    assert_eq!(fs.fstat(&h).unwrap().size, 50_003);
    assert!(fs.fstat(&h).unwrap().blocks <= 3);
    let mut buf = vec![1u8; 50_003];
    assert_eq!(fs.read(&h, 0, &mut buf).unwrap(), 50_003);
    assert!(buf[..50_000].iter().all(|&b| b == 0));
    assert_eq!(&buf[50_000..], b"end");
    assert_eq!(fs.read(&h, 50_003, &mut buf).unwrap(), 0);
    assert_eq!(fs.write(&h, MAX_FILE_SIZE, b"x"), Err(Error::FileTooBig));
    fs.close(h).unwrap();
    assert_clean(fs);
}

#[test]
fn truncate_shrink_zeroes_tail_and_frees_blocks() {
    let mut fs = new_fs();
    fs.write_file("/t", &pat(5, 20_000)).unwrap();
    let h = fs.open("/t").unwrap();
    let before = fs.fstat(&h).unwrap().blocks;
    fs.truncate(&h, 5000).unwrap();
    assert!(fs.fstat(&h).unwrap().blocks < before);
    fs.truncate(&h, 9000).unwrap(); // regrow: must read zeros, not the old bytes
    let mut buf = vec![0u8; 9000];
    fs.read(&h, 0, &mut buf).unwrap();
    assert_eq!(&buf[..5000], &pat(5, 20_000)[..5000]);
    assert!(buf[5000..].iter().all(|&b| b == 0));
    fs.truncate(&h, 0).unwrap();
    assert_eq!(fs.fstat(&h).unwrap().blocks, 0);
    assert_eq!(fs.truncate(&h, MAX_FILE_SIZE + 1), Err(Error::FileTooBig));
    fs.close(h).unwrap();
    assert_clean(fs);
}

#[test]
fn partial_overwrite_keeps_neighbours() {
    let mut fs = new_fs();
    let mut model = pat(7, 12_000);
    fs.write_file("/p", &model).unwrap();
    let h = fs.open("/p").unwrap();
    fs.write(&h, 4000, &pat(8, 300)).unwrap(); // straddles blocks 0 and 1
    model[4000..4300].copy_from_slice(&pat(8, 300));
    fs.write(&h, 11_990, &pat(9, 100)).unwrap(); // extends
    model.resize(12_090, 0);
    model[11_990..].copy_from_slice(&pat(9, 100));
    let mut got = vec![0u8; model.len()];
    assert_eq!(fs.read(&h, 0, &mut got).unwrap(), model.len());
    assert_eq!(got, model);
    fs.close(h).unwrap();
    assert_clean(fs);
}

#[test]
fn directories_names_and_limits() {
    let mut fs = new_fs();
    let long_ok = "n".repeat(NAME_MAX);
    fs.create(&format!("/{long_ok}")).unwrap();
    assert_eq!(
        fs.create(&format!("/{}", "n".repeat(NAME_MAX + 1))),
        Err(Error::NameTooLong)
    );
    assert_eq!(
        fs.stat(&format!("/{}", "n".repeat(NAME_MAX + 1))),
        Err(Error::NameTooLong)
    );
    assert_eq!(fs.create("/"), Err(Error::InvalidName));
    assert_eq!(fs.create("/a\0b"), Err(Error::InvalidName));
    assert_eq!(fs.create("/."), Err(Error::InvalidName));
    assert_eq!(fs.create("/.."), Err(Error::InvalidName));
    fs.mkdir("/x/").unwrap(); // trailing slash is fine
    assert_eq!(fs.stat("/x").unwrap().kind, FileKind::Dir);
    assert_eq!(fs.create("relative"), Err(Error::InvalidPath));
    assert_eq!(fs.create(""), Err(Error::InvalidPath));
    let too_long = format!("/{}", "a/".repeat(PATH_MAX));
    assert_eq!(fs.stat(&too_long), Err(Error::PathTooLong));
    let at_limit = format!("/{}", "a".repeat(PATH_MAX - 1)); // one over NAME_MAX but within PATH_MAX
    assert_eq!(fs.stat(&at_limit), Err(Error::NameTooLong));
    // a path of exactly PATH_MAX bytes made of short components resolves (or is NotFound), never errors on length
    let deep = "/d".repeat(PATH_MAX / 2);
    assert_eq!(deep.len(), PATH_MAX);
    assert_eq!(fs.stat(&deep), Err(Error::NotFound));
    assert!(fs.mkdir("/dir").unwrap() > 0);
    assert_eq!(fs.mkdir("/dir"), Err(Error::Exists));
    assert_eq!(fs.create("/dir"), Err(Error::Exists));
    assert_eq!(fs.create("/missing/f"), Err(Error::NotFound));
    fs.create("/file").unwrap();
    assert_eq!(fs.create("/file/f"), Err(Error::NotDir));
    assert_eq!(fs.stat("/file/."), Err(Error::NotDir));
    assert_eq!(fs.readdir("/file"), Err(Error::NotDir));
    assert_eq!(fs.open("/dir").map(|_| ()), Err(Error::IsDir));
    assert_eq!(fs.unlink("/dir"), Err(Error::IsDir));
    assert_eq!(fs.rmdir("/file"), Err(Error::NotDir));
    assert_eq!(fs.link("/dir", "/dir2"), Err(Error::IsDir));
    // dot and dotdot in paths, root's parent is root
    assert_eq!(fs.stat("/dir/..").unwrap().ino, fs.stat("/").unwrap().ino);
    assert_eq!(
        fs.stat("/../../dir/./").unwrap().ino,
        fs.stat("/dir").unwrap().ino
    );
    fs.mkdir("/dir/sub").unwrap();
    assert_eq!(
        fs.stat("/dir/sub/../..").unwrap().ino,
        fs.stat("/").unwrap().ino
    );
    assert_eq!(fs.stat("//dir///sub").unwrap().kind, FileKind::Dir);
    assert_eq!(fs.rmdir("/dir"), Err(Error::NotEmpty));
    assert_eq!(fs.rmdir("/"), Err(Error::InvalidName));
    assert_clean(fs);
}

#[test]
fn directory_grows_across_blocks_and_shrinks() {
    let mut fs = Fs::mount(fresh(1024, 400)).unwrap();
    for i in 0..200 {
        fs.create(&format!("/f{i:03}")).unwrap();
    }
    let st = fs.stat("/").unwrap();
    assert!(
        st.size > 4092,
        "200 entries must not fit one directory block"
    );
    let mut names: Vec<_> = fs
        .readdir("/")
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    names.sort();
    assert_eq!(names.len(), 200);
    assert_eq!(names[0], "f000");
    for i in 0..200 {
        fs.unlink(&format!("/f{i:03}")).unwrap();
    }
    assert!(fs.readdir("/").unwrap().is_empty());
    assert_clean(fs);
}

#[test]
fn link_counts() {
    let mut fs = new_fs();
    fs.write_file("/a", b"data").unwrap();
    fs.link("/a", "/b").unwrap();
    fs.mkdir("/d").unwrap();
    fs.link("/a", "/d/c").unwrap();
    assert_eq!(fs.stat("/a").unwrap().nlink, 3);
    assert_eq!(fs.stat("/b").unwrap().ino, fs.stat("/a").unwrap().ino);
    assert_eq!(fs.link("/a", "/b"), Err(Error::Exists));
    assert_eq!(fs.link("/nope", "/z"), Err(Error::NotFound));
    fs.unlink("/a").unwrap();
    assert_eq!(fs.stat("/b").unwrap().nlink, 2);
    assert_eq!(fs.read_file("/d/c").unwrap(), b"data");
    // directory link counts: 2 + subdirectories
    assert_eq!(fs.stat("/").unwrap().nlink, 3);
    fs.mkdir("/d/e").unwrap();
    assert_eq!(fs.stat("/d").unwrap().nlink, 3);
    fs.rename("/d/e", "/e").unwrap();
    assert_eq!(fs.stat("/d").unwrap().nlink, 2);
    assert_eq!(fs.stat("/").unwrap().nlink, 4);
    fs.rmdir("/e").unwrap();
    assert_eq!(fs.stat("/").unwrap().nlink, 3);
    fs.unlink("/b").unwrap();
    fs.unlink("/d/c").unwrap();
    assert_clean(fs);
}

#[test]
fn rename_semantics() {
    let mut fs = new_fs();
    fs.write_file("/f", b"F").unwrap();
    fs.write_file("/g", b"G").unwrap();
    fs.mkdir("/d").unwrap();
    fs.mkdir("/d/sub").unwrap();
    fs.mkdir("/empty").unwrap();
    assert_eq!(fs.rename("/f", "/f"), Ok(()));
    assert_eq!(fs.rename("/nope", "/x"), Err(Error::NotFound));
    assert_eq!(fs.rename("/f", "/d"), Err(Error::IsDir));
    assert_eq!(fs.rename("/d", "/f"), Err(Error::NotDir));
    assert_eq!(fs.rename("/f", "/d/sub/../../g"), Ok(()));
    assert_eq!(fs.read_file("/g").unwrap(), b"F");
    assert_eq!(fs.stat("/f"), Err(Error::NotFound));
    assert_eq!(fs.rename("/d", "/d/sub/x"), Err(Error::RenameIntoSelf));
    assert_eq!(fs.rename("/d", "/d/x"), Err(Error::RenameIntoSelf));
    assert_eq!(fs.rename("/d", "/empty"), Ok(())); // empty directory replaced
    assert_eq!(fs.stat("/d"), Err(Error::NotFound));
    assert_eq!(
        fs.stat("/empty/sub/..").unwrap().ino,
        fs.stat("/empty").unwrap().ino
    );
    fs.mkdir("/other").unwrap();
    assert_eq!(fs.rename("/other", "/empty"), Err(Error::NotEmpty));
    // hard links to the same inode: rename is a no-op
    fs.link("/g", "/g2").unwrap();
    assert_eq!(fs.rename("/g", "/g2"), Ok(()));
    assert_eq!(fs.stat("/g").unwrap().nlink, 2);
    assert_clean(fs);
}

#[test]
fn unlink_while_open_keeps_data_until_last_close() {
    let mut fs = new_fs();
    let data = pat(4, 30_000);
    fs.write_file("/tmp", &data).unwrap();
    let blocks = fs.block_map("/tmp").unwrap();
    let h1 = fs.open("/tmp").unwrap();
    let h2 = fs.open("/tmp").unwrap();
    fs.unlink("/tmp").unwrap();
    assert_eq!(fs.stat("/tmp"), Err(Error::NotFound));
    assert_eq!(fs.fstat(&h1).unwrap().nlink, 0);
    let mut buf = vec![0u8; data.len()];
    assert_eq!(fs.read(&h1, 0, &mut buf).unwrap(), data.len());
    assert_eq!(buf, data);
    for &b in &blocks {
        assert!(
            fs.block_allocated(b).unwrap(),
            "block {b} freed while the file is still open"
        );
    }
    fs.close(h1).unwrap();
    for &b in &blocks {
        assert!(
            fs.block_allocated(b).unwrap(),
            "block {b} freed while one handle remains"
        );
    }
    fs.close(h2).unwrap();
    for &b in &blocks {
        assert!(
            !fs.block_allocated(b).unwrap(),
            "block {b} leaked after the last close"
        );
    }
    let fresh_handle = fs.open("/").map(|_| ());
    assert_eq!(fresh_handle, Err(Error::IsDir));
    assert_clean(fs);
}

#[test]
fn unlinked_open_file_stays_writable_and_is_freed_on_close() {
    let mut fs = new_fs();
    fs.write_file("/tmp", &pat(4, 9000)).unwrap();
    let free_before = (0..fs.layout().total_blocks)
        .filter(|&b| fs.block_allocated(b).unwrap())
        .count();
    let h = fs.open("/tmp").unwrap();
    fs.unlink("/tmp").unwrap();
    fs.write(&h, 0, b"still writable").unwrap();
    fs.truncate(&h, 20_000).unwrap();
    let mut buf = [0u8; 14];
    fs.read(&h, 0, &mut buf).unwrap();
    assert_eq!(&buf, b"still writable");
    fs.close(h).unwrap();
    let used_after = (0..fs.layout().total_blocks)
        .filter(|&b| fs.block_allocated(b).unwrap())
        .count();
    assert!(
        used_after < free_before,
        "closing the last handle must release the file's blocks"
    );
    assert_clean(fs);
}

#[test]
fn closed_or_foreign_handles_are_rejected() {
    let mut fs = new_fs();
    fs.create("/f").unwrap();
    let h = fs.open("/f").unwrap();
    let mut other = new_fs();
    other.create("/f").unwrap();
    other.create("/g").unwrap();
    let _ = other.open("/g").unwrap(); // handle ids start equal in both instances
    let mut buf = [0u8; 1];
    // same id exists in 'other' but maps to a different inode: must be refused, not misapplied
    assert_eq!(other.read(&h, 0, &mut buf), Err(Error::BadHandle));
    fs.close(h).unwrap();
}

#[test]
fn crash_with_open_unlinked_file_is_reaped_at_mount() {
    let mut fs = new_fs();
    fs.write_file("/tmp", &pat(1, 20_000)).unwrap();
    let blocks = fs.block_map("/tmp").unwrap();
    let h = fs.open("/tmp").unwrap();
    fs.unlink("/tmp").unwrap();
    let _owner_died_without_close = h;
    let mut disk = fs.into_device();
    let rep = check(&mut disk).unwrap();
    assert_eq!(rep.issues.len(), 1, "{:?}", rep.issues); // the orphan, reported precisely
    assert!(matches!(rep.issues[0], ffs::Issue::Orphan { .. }));
    let mut fs = Fs::mount(disk).unwrap();
    for &b in &blocks {
        assert!(!fs.block_allocated(b).unwrap());
    }
    assert_clean(fs);
}

#[test]
fn disk_full_leaves_a_consistent_filesystem() {
    let mut fs = Fs::mount(fresh(160, 32)).unwrap();
    let mut written = vec![];
    let err = loop {
        let name = format!("/f{}", written.len());
        let data = pat(written.len() as u8, 3 * 4092);
        match fs.write_file(&name, &data) {
            Ok(()) => written.push((name, data)),
            Err(e) => break e,
        }
    };
    assert_eq!(err, Error::NoSpace);
    assert!(written.len() > 3);
    assert_eq!(
        fs.stat(&format!("/f{}", written.len())),
        Err(Error::NotFound),
        "failed create left a file"
    );
    for (name, data) in &written {
        assert_eq!(&fs.read_file(name).unwrap(), data);
    }
    // overwrite needs room for the copy: also fails cleanly and keeps the old content
    let (name, data) = &written[0];
    assert_eq!(fs.write_file(name, &pat(99, 3 * 4092)), Err(Error::NoSpace));
    assert_eq!(&fs.read_file(name).unwrap(), data);
    let h = fs.open(name).unwrap();
    assert_eq!(fs.write(&h, 0, &pat(98, 4 * 4092)), Err(Error::NoSpace));
    fs.close(h).unwrap();
    assert_eq!(&fs.read_file(name).unwrap(), data);
    let mut d = fs.into_device();
    assert!(check(&mut d).unwrap().is_clean());
    // freeing space makes writes work again
    let mut fs = Fs::mount(d).unwrap();
    fs.unlink(&written[1].0).unwrap();
    fs.write_file("/again", &pat(1, 3 * 4092)).unwrap();
    assert_clean(fs);
}

#[test]
fn out_of_inodes_leaves_a_consistent_filesystem() {
    let mut fs = Fs::mount(fresh(256, 5)).unwrap(); // inode 1 is the root: four free
    for i in 0..4 {
        fs.create(&format!("/f{i}")).unwrap();
    }
    assert_eq!(fs.create("/more"), Err(Error::NoInodes));
    assert_eq!(fs.mkdir("/dir"), Err(Error::NoInodes));
    assert_eq!(fs.write_file("/more2", b"x"), Err(Error::NoInodes));
    assert_eq!(fs.readdir("/").unwrap().len(), 4);
    fs.unlink("/f0").unwrap();
    fs.create("/more").unwrap();
    assert_clean(fs);
}

#[test]
fn format_rejects_bad_geometry_and_mount_rejects_unformatted() {
    let mut tiny = RamDisk::new(70);
    assert!(matches!(
        Fs::format(&mut tiny, 16),
        Err(Error::BadGeometry(_))
    ));
    let mut ok = RamDisk::new(256);
    assert!(matches!(Fs::format(&mut ok, 0), Err(Error::BadGeometry(_))));
    assert!(
        Fs::mount(RamDisk::new(256)).is_err(),
        "zeroed disk is not a filesystem"
    );
    let mut d = fresh(256, 16);
    d.raw_mut(0)[10] ^= 1;
    assert!(matches!(Fs::mount(d), Err(Error::Checksum { block: 0 })));
    // a validly sealed superblock claiming more blocks than the device has
    let mut d = fresh(256, 16);
    let sb = d.raw_mut(0);
    sb[12..16].copy_from_slice(&1000u32.to_le_bytes());
    let mut raw = [0u8; ffs::BLOCK_SIZE];
    raw.copy_from_slice(sb);
    ffs::seal(0, &mut raw);
    d.raw_mut(0).copy_from_slice(&raw);
    assert!(matches!(Fs::mount(d), Err(Error::BadSuperblock(_))));
}

#[test]
fn journal_orders_flushes_before_commit() {
    // Each metadata operation costs exactly four flushes: journal, commit, checkpoint, idle.
    let mut fs = new_fs();
    let before = fs.device().flushes;
    fs.mkdir("/x").unwrap();
    assert_eq!(fs.device().flushes - before, 4);
    // failed operations commit nothing
    let before = (fs.device().flushes, fs.device().writes);
    assert_eq!(fs.mkdir("/x"), Err(Error::Exists));
    assert_eq!((fs.device().flushes, fs.device().writes), before);
}
