//! Tiny user-space runtime for Ferrite: raw syscalls and a panic handler.
#![no_std]

pub mod console;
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
pub const SYS_CONSOLE_READ: u64 = 18;
pub const SYS_NET_INFO: u64 = 19;
pub const SYS_NET_PING: u64 = 20;
pub const SYS_SANDBOX_INFO: u64 = 21;
pub const SYS_PIPE: u64 = 22;
pub const SYS_STREAM_READ: u64 = 23;
pub const SYS_STREAM_WRITE: u64 = 24;
pub const SYS_CONSOLE_CAP: u64 = 25;
pub const SYS_SPAWN_CAPS: u64 = 26;
pub const SYS_SHM_UNMAP: u64 = 27;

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

/// Console output for core::fmt (no allocation): `uprint!("{} {}", a, b)`.
pub struct ConsoleWriter;

impl core::fmt::Write for ConsoleWriter {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        print(s);
        Ok(())
    }
}

#[macro_export]
macro_rules! uprint {
    ($($a:tt)*) => {{
        use core::fmt::Write as _;
        let _ = write!($crate::ConsoleWriter, $($a)*);
    }};
}

#[macro_export]
macro_rules! uprintln {
    ($($a:tt)*) => {{
        $crate::uprint!($($a)*);
        $crate::print("\n");
    }};
}

pub fn exit(code: u64) -> ! {
    syscall(SYS_EXIT, code, 0, 0);
    // The kernel never returns from SYS_EXIT; this loop is unreachable by design. It is not empty only
    // so a kernel bug shows up as a spinning process (visible in ps/top) and not as undefined behaviour.
    loop {
        core::hint::spin_loop();
    }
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
pub const EOVERFLOW: i64 = -75;
/// Writing to a pipe nobody reads.
pub const EPIPE: i64 = -32;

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

/// Removes the mapping of a shared-memory object that starts at va.
pub fn shm_unmap(va: u64) -> i64 {
    syscall(SYS_SHM_UNMAP, va, 0, 0)
}

/// Creates a pipe: (read end, write end) handles, or the negative error (EMFILE: no room in the
/// capability table).
pub fn pipe() -> Result<(u64, u64), i64> {
    let (r, w) = syscall2(SYS_PIPE, 0, 0, 0);
    if r < 0 {
        Err(r)
    } else {
        Ok((r as u64, w as u64))
    }
}

/// A capability for the console's input (kind 0) or output (kind 1). Not available to utilities.
pub fn console_cap(output: bool) -> i64 {
    syscall(SYS_CONSOLE_CAP, u64::from(output), 0, 0)
}

/// Reads from a stream capability (pipe read end or console input): the number of bytes, 0 at end
/// of file, or a negative error (ETIMEDOUT when timeout_ms passes; 0 only looks).
pub fn stream_read(h: u64, buf: &mut [u8], timeout_ms: u64) -> i64 {
    syscall5(
        SYS_STREAM_READ,
        [h, buf.as_mut_ptr() as u64, buf.len() as u64, timeout_ms, 0],
    )
    .0
}

/// Writes to a stream capability: how many bytes were taken (a full pipe takes fewer than offered),
/// or a negative error (EPIPE: nobody reads the pipe).
pub fn stream_write(h: u64, data: &[u8], timeout_ms: u64) -> i64 {
    syscall5(
        SYS_STREAM_WRITE,
        [h, data.as_ptr() as u64, data.len() as u64, timeout_ms, 0],
    )
    .0
}

/// Writes all of data to a stream, waiting as long as it takes; stops at the first error.
pub fn stream_write_all(h: u64, mut data: &[u8]) -> Result<(), i64> {
    while !data.is_empty() {
        let n = stream_write(h, data, FOREVER);
        if n < 0 {
            return Err(n);
        }
        if n == 0 {
            return Err(EINVAL_);
        }
        data = &data[n as usize..];
    }
    Ok(())
}

const EINVAL_: i64 = -22;

/// Starts a utility program with these arguments and capabilities: the child's handles 0, 1, 2, ...
/// are the given (handle, rights mask) pairs, in order (at most 8). Negative errors as for [spawn];
/// EBADF if a handle is not valid, EPERM if one may not be passed on.
pub fn spawn_caps(name: &str, args: &[&str], caps: &[(u64, u64)]) -> i64 {
    let mut blob = [0u8; spawnargs::MAX_BYTES];
    let Ok(n) = spawnargs::encode(args, &mut blob) else {
        return -22; // EINVAL
    };
    let mut list = [0u64; 16];
    if caps.len() > 8 {
        return -7; // E2BIG
    }
    for (i, (h, m)) in caps.iter().enumerate() {
        list[2 * i] = *h;
        list[2 * i + 1] = *m;
    }
    let r: u64;
    // SAFETY: svc into the kernel with six arguments; the kernel validates the name, argument and
    // capability-list buffers (the list is not read when the count is zero).
    unsafe {
        asm!("svc #0", in("x8") SYS_SPAWN_CAPS, inlateout("x0") name.as_ptr() as u64 => r, in("x1") name.len() as u64,
             in("x2") blob.as_ptr() as u64, in("x3") n as u64, in("x4") list.as_ptr() as u64,
             in("x5") caps.len() as u64, options(nostack));
    }
    r as i64
}

pub fn cap_derive(h: u64, mask: u64) -> i64 {
    syscall(SYS_CAP_DERIVE, h, mask, NO_CAP)
}

/// Derives a capability with a badge (once only): receivers see the badge of the capability a
/// message came through.
pub fn cap_derive_badged(h: u64, mask: u64, badge: u64) -> i64 {
    syscall(SYS_CAP_DERIVE, h, mask, badge)
}

/// Starts a program from the kernel's built-in set, giving it capability 'cap' (rights masked) as
/// handle 0 and no arguments.
pub fn spawn(name: &str, cap: u64, mask: u64) -> i64 {
    spawn_blob(name, cap, mask, &[])
}

/// Like [spawn], with arguments: the child's entry point receives (pointer, length) of the block in
/// its first two arguments; decode it with [args]. Fails with -E2BIG / -EINVAL when the arguments
/// do not fit the limits of [spawnargs].
pub fn spawn_args(name: &str, args: &[&str], cap: u64, mask: u64) -> i64 {
    let mut blob = [0u8; spawnargs::MAX_BYTES];
    match spawnargs::encode(args, &mut blob) {
        Ok(n) => spawn_blob(name, cap, mask, &blob[..n]),
        Err(_) => -22, // EINVAL
    }
}

/// Spawn with a raw argument blob (for tests that send malformed ones); empty means no arguments.
pub fn spawn_blob(name: &str, cap: u64, mask: u64, blob: &[u8]) -> i64 {
    spawn_raw(name, cap, mask, blob.as_ptr() as u64, blob.len() as u64)
}

/// Spawn with an argument pointer and length exactly as given (for tests of hostile values).
pub fn spawn_raw(name: &str, cap: u64, mask: u64, ptr: u64, len: u64) -> i64 {
    let r: u64;
    // SAFETY: svc into the kernel with six arguments; the kernel validates the name and argument
    // buffers and never reads them when the length is zero.
    unsafe {
        asm!("svc #0", in("x8") SYS_SPAWN, inlateout("x0") name.as_ptr() as u64 => r, in("x1") name.len() as u64,
             in("x2") cap, in("x3") mask, in("x4") ptr, in("x5") len, options(nostack));
    }
    r as i64
}

/// The arguments a process was started with: pass the first two arguments of the entry point.
/// The kernel validated the block before starting the process; it is decoded again here, strictly.
pub fn args<'a>(ptr: usize, len: usize) -> Result<spawnargs::Args<'a>, spawnargs::ArgsError> {
    if len == 0 {
        return spawnargs::parse(&[]);
    }
    // SAFETY: a non-zero length means the kernel placed an argument block of exactly this many
    // bytes at this address in the (read-write, never unmapped) top of this process's stack, and
    // nothing writes it afterwards; it stays valid for the life of the process.
    spawnargs::parse(unsafe { core::slice::from_raw_parts(ptr as *const u8, len) })
}

/// Reads console input into buf: waits until at least one byte arrives (returns how many), or
/// timeout_ms passes (-ETIMEDOUT; FOREVER waits without limit, 0 only looks), or input was lost
/// since the last call (-EOVERFLOW, nothing consumed), or the process is killed.
pub fn console_read(buf: &mut [u8], timeout_ms: u64) -> i64 {
    syscall(
        SYS_CONSOLE_READ,
        buf.as_mut_ptr() as u64,
        buf.len() as u64,
        timeout_ms,
    )
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    print("user panic\n");
    exit(101)
}
