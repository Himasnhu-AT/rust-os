#![no_std]
#![no_main]

use userland::*;

/// Blocks forever in console_read; the kernel test kills it while it waits.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let mut buf = [0u8; 16];
    console_read(&mut buf, FOREVER);
    exit(1)
}
