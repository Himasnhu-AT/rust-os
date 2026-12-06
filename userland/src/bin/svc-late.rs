#![no_std]
#![no_main]

use userland::*;

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    // never reports ready: init must time out and kill it
    sleep_ms(5000);
    exit(0)
}
