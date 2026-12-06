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

/// PL011 flag register and line control register offsets (in bytes from the base).
const UARTFR: usize = 0x18;
const UARTLCRH: usize = 0x2c;
const FR_RXFE: u32 = 1 << 4;
/// LCRH: 8 data bits (WLEN = 0b11) and the 16-byte FIFOs enabled, so input typed or pasted between
/// two timer ticks is not lost to the one-byte holding register.
const LCRH_8N1_FIFO: u32 = (0b11 << 5) | (1 << 4);

/// Receive side: bytes drained from the UART wait here for console_read.
static RX: spin::Mutex<conin::RxRing> = spin::Mutex::new(conin::RxRing::new());

fn uart_reg(off: usize) -> *mut u32 {
    (UART0 as usize + off) as *mut u32
}

/// Enables the receive FIFO. Call once at boot.
pub fn init_rx() {
    // SAFETY: LCRH is a PL011 register inside the UART's mapped device page.
    unsafe { uart_reg(UARTLCRH).write_volatile(LCRH_8N1_FIFO) };
}

/// Moves everything the UART has received into the ring. Called from the timer interrupt and by
/// readers; the caller must have interrupts masked (the ring lock is never held with them enabled).
pub fn poll_rx() {
    let mut ring = RX.lock();
    // bounded: a UART that never reports empty cannot hang the interrupt handler
    for _ in 0..4096 {
        // SAFETY: FR is a PL011 register inside the UART's mapped device page.
        if unsafe { uart_reg(UARTFR).read_volatile() } & FR_RXFE != 0 {
            return;
        }
        // SAFETY: reading DR pops one received word from the UART FIFO.
        ring.feed_dr(unsafe { UART0.read_volatile() });
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    /// Input was lost since the last read (ring full or a damaged byte); nothing was consumed.
    Lost,
    Timeout,
    Killed,
}

/// Reads at least one and at most out.len() bytes of console input, waiting until one arrives, the
/// deadline passes (a tick count, see sched::deadline_after_ms) or the calling process is killed.
/// A deadline that has already passed still returns bytes that are waiting.
pub fn read(out: &mut [u8], deadline: Option<u64>) -> Result<usize, ReadError> {
    let d = crate::sched::irq_save();
    let r = read_masked(out, deadline);
    crate::sched::irq_restore(d);
    r
}

fn read_masked(out: &mut [u8], deadline: Option<u64>) -> Result<usize, ReadError> {
    loop {
        poll_rx();
        {
            let mut ring = RX.lock();
            if ring.take_lost() {
                return Err(ReadError::Lost);
            }
            if !ring.is_empty() {
                return Ok(ring.read(out));
            }
        }
        if crate::sched::killed_user() {
            return Err(ReadError::Killed);
        }
        if crate::sched::deadline_passed(deadline) {
            return Err(ReadError::Timeout);
        }
        // Sleep until the next timer tick (which drains the UART) or the caller's deadline, then
        // look again: the tick may have woken us with nothing to read.
        let next_tick = crate::irq::ticks() + 1;
        crate::sched::set_blocked(Some(deadline.map_or(next_tick, |d| d.min(next_tick))));
        crate::sched::block();
    }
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
