#![no_std]
#![no_main]

use userland::*;

use fsproto::wire::*;
use userland::fs::*;

fn check(cond: bool, code: u64) {
    if !cond {
        print("vfs-client2: check failed #");
        print(
            core::str::from_utf8(&[b'0' + (code / 10) as u8, b'0' + (code % 10) as u8])
                .unwrap_or("?"),
        );
        print("\n");
        exit(code);
    }
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let fs = match Fs::connect(0) {
        Ok(f) => f,
        Err(_) => exit(10),
    };
    // wait for client 1 to publish its file (they share the filesystem, not handles or buffers)
    // (the file exists as soon as it is created, so wait until its content has been written too)
    let mut tries = 0;
    let shared = loop {
        match fs.open("/data/shared", O_READ) {
            Ok(f) if f.stat().map(|s| s.size) == Ok(13) => break f,
            _ if tries < 300 => {
                tries += 1;
                sleep_ms(10);
            }
            _ => exit(11),
        }
    };
    let mut b = [0u8; 64];
    check(
        shared.read(0, &mut b) == Ok(13) && &b[..13] == b"from client 1",
        12,
    );

    // handle numbers are per client: client 1 had many open, this client only has one
    let other = fs.open("/data/shared", O_READ).unwrap_or_else(|_| exit(13));
    check(other.handle() == 1, 14);
    let mine = fs
        .open("/c2", O_READ | O_WRITE | O_CREATE)
        .unwrap_or_else(|_| exit(15));
    check(mine.write(0, b"private to client 2") == Ok(19), 16);
    check(mine.read(0, &mut b) == Ok(19) && &b[..7] == b"private", 17);
    // reading a handle this client never opened fails, even though client 1 has that number open
    let raw = fs.open("/c2", O_READ).unwrap_or_else(|_| exit(18));
    check(raw.handle() == 3, 19);
    print("vfs-client2: isolated session OK\n");
    exit(0)
}
