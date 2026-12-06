#![no_std]
#![no_main]

use userland::*;

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    for i in 1..=50u64 {
        if send(0, &i.to_le_bytes(), NO_CAP) != 0 {
            exit(1);
        }
        if i % 7 == 0 {
            yield_now();
        }
    }
    exit(0)
}
