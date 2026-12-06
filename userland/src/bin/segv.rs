#![no_std]
#![no_main]

use userland::*;

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    // reads kernel memory: the kernel must end this process with the fault status (139)
    // SAFETY: deliberately invalid; the access faults and the kernel kills the process.
    let _ = unsafe { core::ptr::read_volatile(0x4000_0000 as *const u8) };
    exit(0)
}
