#![no_std]
#![no_main]

use userland::*;

/// Blocks forever in send with a shared-memory capability queued; the kernel test kills it.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let ep = ep_create();
    let shm = shm_create(1);
    send(ep as u64, b"never received", shm as u64);
    exit(1)
}
