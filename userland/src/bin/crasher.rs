#![no_std]
#![no_main]

use userland::*;

/// A service that always fails; used to test that init restarts and then gives up.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    exit(1)
}
