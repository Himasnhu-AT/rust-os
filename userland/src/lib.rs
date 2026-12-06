//! Tiny user-space runtime for Ferrite: raw syscalls and a panic handler.
#![no_std]

use core::arch::asm;

pub const SYS_WRITE: u64 = 1;
pub const SYS_EXIT: u64 = 2;
pub const SYS_YIELD: u64 = 3;
pub const SYS_GETPID: u64 = 4;
pub const SYS_UPTIME: u64 = 5;
pub const SYS_EP_CREATE: u64 = 6;
pub const SYS_SEND: u64 = 7;
pub const SYS_RECV: u64 = 8;
pub const SYS_SHM_CREATE: u64 = 9;
pub const SYS_SHM_MAP: u64 = 10;
pub const SYS_CAP_CLOSE: u64 = 11;
pub const SYS_CAP_DERIVE: u64 = 12;
pub const SYS_SPAWN: u64 = 13;
pub const SYS_WAIT: u64 = 14;

pub const R_SEND: u64 = 1;
pub const R_RECV: u64 = 2;
pub const R_GRANT: u64 = 4;
pub const R_MAP: u64 = 8;
pub const R_WRITE: u64 = 16;
pub const NO_CAP: u64 = u64::MAX;
pub const SHM_BASE: u64 = 0x1_1000_0000;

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

/// Raw syscall returning both x0 and x1.
pub fn syscall2(n: u64, a0: u64, a1: u64, a2: u64) -> (i64, i64) {
    let (r0, r1): (u64, u64);
    // SAFETY: as in syscall(); the kernel validates all arguments.
    unsafe {
        asm!("svc #0", in("x8") n, inlateout("x0") a0 => r0, inlateout("x1") a1 => r1, in("x2") a2, options(nostack));
    }
    (r0 as i64, r1 as i64)
}

/// Creates an endpoint; returns its handle.
pub fn ep_create() -> i64 {
    syscall(SYS_EP_CREATE, 0, 0, 0)
}

/// Sends a message (and optionally transfers a capability); blocks until received.
pub fn send(ep: u64, msg: &[u8], xfer: u64) -> i64 {
    let r: u64;
    // SAFETY: svc into the kernel with four arguments; the kernel validates the buffer.
    unsafe {
        asm!("svc #0", in("x8") SYS_SEND, inlateout("x0") ep => r, in("x1") msg.as_ptr() as u64, in("x2") msg.len() as u64, in("x3") xfer, options(nostack));
    }
    r as i64
}

/// Receives a message into buf: returns (length or negative error, received capability handle or -1).
pub fn recv(ep: u64, buf: &mut [u8]) -> (i64, i64) {
    syscall2(SYS_RECV, ep, buf.as_mut_ptr() as u64, buf.len() as u64)
}

/// Waits for any child to exit: returns (pid or negative error, exit status). -10 means no children.
pub fn wait() -> (i64, i64) {
    syscall2(SYS_WAIT, 0, 0, 0)
}

pub fn shm_create(pages: u64) -> i64 {
    syscall(SYS_SHM_CREATE, pages, 0, 0)
}

pub fn shm_map(h: u64, va: u64) -> i64 {
    syscall(SYS_SHM_MAP, h, va, 0)
}

pub fn cap_derive(h: u64, mask: u64) -> i64 {
    syscall(SYS_CAP_DERIVE, h, mask, 0)
}

/// Starts a program from the kernel's built-in set, giving it capability 'cap' (rights masked) as handle 0.
pub fn spawn(name: &str, cap: u64, mask: u64) -> i64 {
    let r: u64;
    // SAFETY: svc into the kernel with four arguments; the kernel validates the name buffer.
    unsafe {
        asm!("svc #0", in("x8") SYS_SPAWN, inlateout("x0") name.as_ptr() as u64 => r, in("x1") name.len() as u64, in("x2") cap, in("x3") mask, options(nostack));
    }
    r as i64
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    print("user panic\n");
    exit(101)
}
