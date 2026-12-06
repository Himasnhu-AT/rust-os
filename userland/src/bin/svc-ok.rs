#![no_std]
#![no_main]

use userland::*;

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    signal_ready();
    sleep_ms(30);
    exit(0)
}
