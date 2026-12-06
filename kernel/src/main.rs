//! Ferrite kernel entry. M1: boot, UART console, panic handler, semihosting exit.
#![no_std]
#![no_main]

mod boot;
mod console;
mod semihosting;

#[unsafe(no_mangle)]
pub extern "C" fn kmain(dtb: usize) -> ! {
    println!("Ferrite OS v{} booting", env!("CARGO_PKG_VERSION"));
    println!("  dtb at {:#x}", dtb);
    println!("  current EL = {}", boot::current_el());
    println!("Hello Ferrite");
    semihosting::exit(0)
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("\n*** KERNEL PANIC: {info}");
    semihosting::exit(1)
}
