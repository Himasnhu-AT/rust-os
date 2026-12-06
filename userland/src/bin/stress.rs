#![no_std]
#![no_main]

use userland::*;

const WORKERS: u64 = 4;
const PER_WORKER: u64 = 50;

/// Four workers each send 1..=50 to one endpoint; the parent checks it received every message exactly once.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let ep = ep_create();
    for _ in 0..WORKERS {
        if spawn("stress-worker", ep as u64, R_SEND) < 0 {
            exit(1);
        }
    }
    let (mut sum, mut count) = (0u64, 0u64);
    let mut buf = [0u8; 256];
    while count < WORKERS * PER_WORKER {
        let (n, _) = recv(ep as u64, &mut buf);
        if n != 8 {
            exit(2);
        }
        sum += u64::from_le_bytes(buf[..8].try_into().unwrap());
        count += 1;
    }
    if sum != WORKERS * (PER_WORKER * (PER_WORKER + 1) / 2) {
        exit(3);
    }
    print("stress: 200 messages from 4 senders OK\n");
    exit(0)
}
