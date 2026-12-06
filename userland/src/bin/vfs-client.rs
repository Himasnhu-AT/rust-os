#![no_std]
#![no_main]

use userland::*;

use fsproto::wire::*;
use userland::fs::*;

fn check(cond: bool, code: u64) {
    if !cond {
        print("vfs-client: check failed #");
        print(
            core::str::from_utf8(&[b'0' + (code / 10) as u8, b'0' + (code % 10) as u8])
                .unwrap_or("?"),
        );
        print("\n");
        exit(code);
    }
}

fn err<T>(r: Res<T>) -> i32 {
    match r {
        Ok(_) => 0,
        Err(FsError(e)) => e,
    }
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let fs = match Fs::connect(0) {
        Ok(f) => f,
        Err(_) => exit(10),
    };

    // directories and a small file
    check(fs.mkdir("/data").is_ok(), 11);
    check(err(fs.mkdir("/data")) == EEXIST, 12);
    let f = fs
        .open("/data/a.txt", O_READ | O_WRITE | O_CREATE)
        .unwrap_or_else(|_| exit(13));
    check(f.write(0, b"hello file service") == Ok(18), 14);
    let mut b = [0u8; 64];
    check(
        f.read(0, &mut b) == Ok(18) && &b[..18] == b"hello file service",
        15,
    );
    check(f.read(6, &mut b[..4]) == Ok(4) && &b[..4] == b"file", 16);
    check(f.read(100, &mut b) == Ok(0), 17);

    // a file bigger than the shared buffer: chunked transfers, read back at odd offsets
    let big = fs
        .open("/data/big.bin", O_READ | O_WRITE | O_CREATE)
        .unwrap_or_else(|_| exit(18));
    let mut chunk = [0u8; 1000];
    for i in 0..40u64 {
        for (j, c) in chunk.iter_mut().enumerate() {
            *c = ((i * 1000 + j as u64) % 251) as u8;
        }
        check(big.write(i * 1000, &chunk) == Ok(1000), 19);
    }
    check(big.stat().map(|s| s.size) == Ok(40_000), 20);
    // read back in 10 pieces (user stacks are only 32 KiB)
    let mut piece = [0u8; 4000];
    for k in 0..10usize {
        check(big.read((k * 4000) as u64, &mut piece) == Ok(4000), 21);
        check(
            piece
                .iter()
                .enumerate()
                .all(|(i, v)| *v == ((k * 4000 + i) % 251) as u8),
            22,
        );
    }
    let mut part = [0u8; 4000];
    check(big.read(17_333, &mut part) == Ok(4000), 23);
    check(
        part.iter()
            .enumerate()
            .all(|(i, v)| *v == ((17_333 + i) % 251) as u8),
        24,
    );
    check(big.read(39_990, &mut part) == Ok(10), 25); // short read at end of file
    check(
        big.truncate(100).is_ok() && big.stat().map(|s| s.size) == Ok(100),
        26,
    );

    // listing
    let mut seen = 0;
    let mut i = 0;
    while let Ok(Some(n)) = fs.read_dir("/data", i) {
        if n.as_str() == "a.txt" || n.as_str() == "big.bin" {
            seen += 1;
        }
        i += 1;
    }
    check(seen == 2 && i == 2, 27);

    // errors
    check(err(fs.open("/nope", O_READ)) == ENOENT, 28);
    check(err(fs.open("/data", O_READ)) == EISDIR, 29);
    check(err(fs.open("relative/path", O_READ)) == EINVAL, 30);
    check(err(fs.rmdir("/data")) == ENOTEMPTY, 31);
    check(err(fs.open("/bad\0name", O_READ)) == EINVAL, 32); // rejected before it is sent
    check(err(fs.stat("/missing")) == ENOENT, 33);

    // rename, and unlink while open
    check(fs.rename("/data/a.txt", "/data/b.txt").is_ok(), 34);
    check(err(fs.stat("/data/a.txt")) == ENOENT, 35);
    check(f.read(0, &mut b) == Ok(18), 36); // the open handle follows the file
    check(fs.unlink("/data/b.txt").is_ok(), 37);
    check(f.read(0, &mut b) == Ok(18) && &b[..5] == b"hello", 38);
    check(f.close().is_ok(), 39);

    // handle table limit
    let mut open = [
        None, None, None, None, None, None, None, None, None, None, None, None, None, None, None,
        None,
    ];
    for slot in open.iter_mut() {
        *slot = fs.open("/data/big.bin", O_READ).ok();
    }
    // two handles are already in use (big and the closed-and-freed one is gone): 15 of 16 fit
    check(open.iter().filter(|o| o.is_some()).count() == 15, 40);
    check(err(fs.open("/data/big.bin", O_READ)) == EMFILE, 41);
    drop(open);

    // leave a marker for the second client, which must not be able to use our handles
    let m = fs
        .open("/data/shared", O_WRITE | O_CREATE)
        .unwrap_or_else(|_| exit(42));
    check(m.write(0, b"from client 1") == Ok(13), 43);
    check(m.close().is_ok(), 44);
    print("vfs-client: file API OK\n");
    exit(0)
}
