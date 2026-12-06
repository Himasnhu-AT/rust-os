//! PL011 UART console (QEMU virt: 0x0900_0000). Single-core for now, so no lock.
use core::fmt::{self, Write};

const UART0: *mut u32 = crate::mm::mmio(0x0900_0000) as *mut u32;

pub struct Uart;

impl Write for Uart {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            if b == b'\n' {
                put(b'\r');
            }
            put(b);
        }
        Ok(())
    }
}

fn put(b: u8) {
    // SAFETY: UART0 is a fixed device MMIO address on the QEMU virt machine, mapped in the device gigabyte.
    unsafe { UART0.write_volatile(b as u32) };
}

/// Writes raw bytes (user program output) to the UART.
pub fn write_bytes(b: &[u8]) {
    for &c in b {
        if c == b'\n' {
            put(b'\r');
        }
        put(c);
    }
}

pub fn _print(args: fmt::Arguments) {
    let _ = Uart.write_fmt(args);
}

#[macro_export]
macro_rules! print { ($($a:tt)*) => { $crate::console::_print(format_args!($($a)*)) }; }
#[macro_export]
macro_rules! println {
    () => { $crate::print!("\n") };
    ($($a:tt)*) => { $crate::print!("{}\n", format_args!($($a)*)) };
}
