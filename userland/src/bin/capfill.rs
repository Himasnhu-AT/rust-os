#![no_std]
#![no_main]

use userland::*;

/// Fills the capability table: the 65th handle must fail cleanly and recv must refuse to block
/// when a transferred capability would have nowhere to go.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let mut last = 0;
    let mut n = 0;
    loop {
        let h = ep_create();
        if h < 0 {
            if h != -12 {
                exit(1);
            }
            break;
        }
        last = h;
        n += 1;
    }
    if n != 64 {
        exit(2);
    }
    let mut buf = [0u8; 256];
    if recv(last as u64, &mut buf).0 != -12 {
        exit(3);
    }
    if recv(last as u64, &mut buf[..8]).0 != -22 {
        exit(4); // a too-small buffer is refused, never truncated
    }
    let long = [b'a'; 65];
    if spawn(core::str::from_utf8(&long).unwrap(), NO_CAP, 0) != -22 {
        exit(5);
    }
    print("capfill: table limits enforced\n");
    exit(0)
}
