#![no_std]
#![no_main]

use userland::*;

/// Blocks forever in recv; the kernel test kills it while it waits.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let ep = ep_create();
    let mut buf = [0u8; 256];
    recv(ep as u64, &mut buf);
    exit(1)
}
