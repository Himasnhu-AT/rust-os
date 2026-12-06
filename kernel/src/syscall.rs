//! System calls (svc #0 from EL0): number in x8, arguments in x0..x5, result in x0.
use crate::sched;
use core::sync::atomic::{AtomicU32, Ordering};

pub const SYS_WRITE: u64 = 1;
pub const SYS_EXIT: u64 = 2;
pub const SYS_YIELD: u64 = 3;
pub const SYS_GETPID: u64 = 4;
pub const SYS_UPTIME: u64 = 5;

pub const ENOSYS: u64 = (-38i64) as u64;
pub const EFAULT: u64 = (-14i64) as u64;
pub const EINVAL: u64 = (-22i64) as u64;

/// Counters used by the boot self-test.
pub static EXITS_OK: AtomicU32 = AtomicU32::new(0);
pub static USER_FAULTS: AtomicU32 = AtomicU32::new(0);

#[repr(C)]
pub struct Frame {
    pub x: [u64; 31],
    pub elr: u64,
    pub spsr: u64,
    _pad: u64,
}

fn current_id() -> u32 {
    sched::with_current(|t| t.id)
}

/// Dispatches a syscall; returns the value for x0.
fn dispatch(f: &Frame) -> u64 {
    let (a0, a1, a2) = (f.x[0], f.x[1], f.x[2]);
    match f.x[8] {
        SYS_WRITE => {
            let (fd, ptr, len) = (a0, a1 as usize, a2 as usize);
            if fd != 1 && fd != 2 {
                return EINVAL;
            }
            if len > 64 * 1024 {
                return EINVAL;
            }
            let data = sched::with_current(|t| t.space.as_ref().and_then(|s| s.read(ptr, len)));
            match data {
                Some(d) => {
                    crate::console::write_bytes(&d);
                    len as u64
                }
                None => EFAULT,
            }
        }
        SYS_EXIT => {
            if a0 == 0 {
                EXITS_OK.fetch_add(1, Ordering::Relaxed);
            }
            sched::exit_current()
        }
        SYS_YIELD => {
            sched::yield_now();
            0
        }
        SYS_UPTIME => crate::desktop::uptime_ms(),
        SYS_GETPID => 500 + current_id() as u64,
        _ => ENOSYS,
    }
}

/// Called from the lower-EL synchronous vector with a pointer to the saved registers.
#[unsafe(no_mangle)]
extern "C" fn lower_sync_handler(f: *mut Frame) {
    // SAFETY: the vector stub passes a pointer to the register frame it just saved on this stack.
    let f = unsafe { &mut *f };
    let esr: u64;
    // SAFETY: reading ESR_EL1 has no side effects.
    unsafe { core::arch::asm!("mrs {}, esr_el1", out(reg) esr, options(nomem, nostack)) };
    let ec = esr >> 26;
    if ec == 0x15 {
        f.x[0] = dispatch(f);
        return;
    }
    let far: u64;
    // SAFETY: reading FAR_EL1 has no side effects.
    unsafe { core::arch::asm!("mrs {}, far_el1", out(reg) far, options(nomem, nostack)) };
    crate::println!(
        "user fault in pid {}: EC={:#x} ESR={:#x} ELR={:#x} FAR={:#x} - process killed",
        500 + current_id(),
        ec,
        esr,
        f.elr,
        far
    );
    USER_FAULTS.fetch_add(1, Ordering::Relaxed);
    sched::exit_current()
}
