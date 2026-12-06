//! Tiny user-space runtime for Ferrite: raw syscalls and a panic handler.
#![no_std]

pub mod fs;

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
pub const SYS_SLEEP: u64 = 15;
pub const SYS_KILL: u64 = 16;
pub const SYS_PS: u64 = 17;
pub const SYS_NET_INFO: u64 = 18;
pub const SYS_NET_PING: u64 = 19;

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

/// Raw syscall with up to five arguments, returning x0 and x1.
pub fn syscall5(n: u64, a: [u64; 5]) -> (i64, i64) {
    let (r0, r1): (u64, u64);
    // SAFETY: as in syscall(); the kernel validates all arguments.
    unsafe {
        asm!("svc #0", in("x8") n, inlateout("x0") a[0] => r0, inlateout("x1") a[1] => r1,
             in("x2") a[2], in("x3") a[3], in("x4") a[4], options(nostack));
    }
    (r0 as i64, r1 as i64)
}

pub const FOREVER: u64 = u64::MAX;
pub const ETIMEDOUT: i64 = -110;
pub const ECHILD: i64 = -10;

/// Sends a message (and optionally transfers a capability); blocks until received.
pub fn send(ep: u64, msg: &[u8], xfer: u64) -> i64 {
    send_timeout(ep, msg, xfer, FOREVER)
}

/// Like send, but gives up with ETIMEDOUT after timeout_ms.
pub fn send_timeout(ep: u64, msg: &[u8], xfer: u64, timeout_ms: u64) -> i64 {
    syscall5(
        SYS_SEND,
        [ep, msg.as_ptr() as u64, msg.len() as u64, xfer, timeout_ms],
    )
    .0
}

/// Receives a message into buf (at least 256 bytes): returns (length or negative error, received
/// capability handle or -1).
pub fn recv(ep: u64, buf: &mut [u8]) -> (i64, i64) {
    recv_timeout(ep, buf, FOREVER)
}

pub fn recv_timeout(ep: u64, buf: &mut [u8], timeout_ms: u64) -> (i64, i64) {
    let (n, h, _) = recv_full(ep, buf, timeout_ms);
    (n, h)
}

/// Like recv_timeout, but also returns the badge of the capability the sender used (0 = unbadged).
pub fn recv_full(ep: u64, buf: &mut [u8], timeout_ms: u64) -> (i64, i64, u64) {
    let (r0, r1, r2): (u64, u64, u64);
    // SAFETY: as in syscall(); the kernel validates the buffer and all other arguments.
    unsafe {
        asm!("svc #0", in("x8") SYS_RECV, inlateout("x0") ep => r0, inlateout("x1") buf.as_mut_ptr() as u64 => r1,
             inlateout("x2") buf.len() as u64 => r2, in("x3") timeout_ms, options(nostack));
    }
    (r0 as i64, r1 as i64, r2)
}

/// Waits for any child to exit: returns (pid or negative error, exit status). ECHILD means no
/// children are left.
pub fn wait() -> (i64, i64) {
    wait_timeout(FOREVER)
}

/// Like wait, but returns ETIMEDOUT if no child exits within timeout_ms.
pub fn wait_timeout(timeout_ms: u64) -> (i64, i64) {
    syscall5(SYS_WAIT, [timeout_ms, 0, 0, 0, 0])
}

/// Size of the buffer `net_info` fills: ip, mask, gateway, dns (4 bytes each), mac (6), 2 zero.
/// A zero gateway or dns address means the lease did not name one.
pub const NET_INFO_LEN: usize = 24;
pub const ENODEV: i64 = -19;
pub const ENETDOWN: i64 = -100;
pub const EHOSTUNREACH: i64 = -113;

/// Fills buf (at least NET_INFO_LEN bytes) with the interface configuration. ENODEV: no network
/// device; ENETDOWN: no DHCP lease yet.
pub fn net_info(buf: &mut [u8]) -> i64 {
    syscall(SYS_NET_INFO, buf.as_mut_ptr() as u64, buf.len() as u64, 0)
}

/// Sends one ICMP echo request to `ip` and waits up to timeout_ms (1..=10000). Returns the
/// round-trip time in ms, or a negative errno (ETIMEDOUT, EHOSTUNREACH, ENETDOWN, EBUSY, ...).
pub fn net_ping(ip: [u8; 4], timeout_ms: u64) -> i64 {
    syscall(SYS_NET_PING, u32::from_be_bytes(ip) as u64, timeout_ms, 0)
}

pub fn sleep_ms(ms: u64) {
    syscall(SYS_SLEEP, ms, 0, 0);
}

/// Kills a process this one spawned.
pub fn kill(pid: i64) -> i64 {
    syscall(SYS_KILL, pid as u64, 0, 0)
}

/// Fills buf with one psinfo record per user process; returns how many, or a negative error
/// (ERANGE if buf cannot hold them all: nothing is written then).
pub fn ps(buf: &mut [u8]) -> i64 {
    syscall(SYS_PS, buf.as_mut_ptr() as u64, buf.len() as u64, 0)
}

/// Tells the supervisor (handle 0, a send-only endpoint passed by init) that this service is ready.
/// The message is the sender's pid, so init can match it to the service it started.
pub fn signal_ready() {
    let pid = getpid().to_le_bytes();
    send(0, &pid, NO_CAP);
}

pub fn cap_close(h: u64) -> i64 {
    syscall(SYS_CAP_CLOSE, h, 0, 0)
}

pub fn shm_create(pages: u64) -> i64 {
    syscall(SYS_SHM_CREATE, pages, 0, 0)
}

pub fn shm_map(h: u64, va: u64) -> i64 {
    syscall(SYS_SHM_MAP, h, va, 0)
}

pub fn cap_derive(h: u64, mask: u64) -> i64 {
    syscall(SYS_CAP_DERIVE, h, mask, NO_CAP)
}

/// Derives a capability with a badge (once only): receivers see the badge of the capability a
/// message came through.
pub fn cap_derive_badged(h: u64, mask: u64, badge: u64) -> i64 {
    syscall(SYS_CAP_DERIVE, h, mask, badge)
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
