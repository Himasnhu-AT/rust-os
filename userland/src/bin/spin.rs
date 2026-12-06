#![no_std]
#![no_main]

use userland as _; // links the panic handler

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    // runs until killed: exercises kill of a running/ready process
    loop {
        core::hint::spin_loop();
    }
}
