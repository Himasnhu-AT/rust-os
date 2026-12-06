//! Tiny user-space runtime for Ferrite: raw syscalls and a panic handler.
#![no_std]

use core::arch::asm;

pub const SYS_WRITE: u64 = 1;
pub const SYS_EXIT: u64 = 2;
pub const SYS_YIELD: u64 = 3;
pub const SYS_GETPID: u64 = 4;
pub const SYS_UPTIME: u64 = 5;

/// Raw system call: number in x8, up to three arguments in x0..x2, result in x0.
pub fn syscall(n: u64, a0: u64, a1: u64, a2: u64) -> i64 {
    let r: u64;
    // SAFETY: svc traps into the kernel, which validates every argument; no memory is touched here.
    unsafe {
        asm!("svc #0", in("x8") n, inlateout("x0") a0 => r, in("x1") a1, in("x2") a2, options(nostack));
    }
    r as i64
}

pub fn write(fd: u64, buf: &[u8]) -> i64 {
    syscall(SYS_WRITE, fd, buf.as_ptr() as u64, buf.len() as u64)
}

pub fn print(s: &str) {
    write(1, s.as_bytes());
}

pub fn exit(code: u64) -> ! {
    syscall(SYS_EXIT, code, 0, 0);
    loop {}
}

pub fn getpid() -> u64 {
    syscall(SYS_GETPID, 0, 0, 0) as u64
}

pub fn yield_now() {
    syscall(SYS_YIELD, 0, 0, 0);
}

pub fn uptime_ms() -> u64 {
    syscall(SYS_UPTIME, 0, 0, 0) as u64
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    print("user panic\n");
    exit(101)
}
