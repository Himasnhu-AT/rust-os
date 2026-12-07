//! Machine power control through PSCI (the Arm firmware interface): SYSTEM_OFF and SYSTEM_RESET.
//!
//! The call instruction (HVC or SMC) is named by the device tree's /psci node; the kernel reads it
//! once at boot (`set_conduit`). Without a PSCI node there is no way to power the machine off or
//! restart it, and the functions say so instead of guessing an instruction.
use core::sync::atomic::{AtomicU8, Ordering};

const UNSET: u8 = 0;
const HVC: u8 = 1;
const SMC: u8 = 2;
static CONDUIT: AtomicU8 = AtomicU8::new(UNSET);

const SYSTEM_OFF: u64 = 0x8400_0008;
const SYSTEM_RESET: u64 = 0x8400_0009;

/// Why a power request did not take effect (when it works, the call never returns).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The device tree has no usable PSCI node.
    NoPsci,
    /// Firmware returned this PSCI status instead of powering off.
    Failed(i64),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::NoPsci => write!(f, "this machine reports no PSCI firmware interface"),
            Error::Failed(c) => write!(f, "PSCI returned status {c}"),
        }
    }
}

/// Records the PSCI method from the device tree (`"hvc"` or `"smc"`). Anything else (or no node)
/// leaves power control unavailable, which [`power_off`] and [`restart`] report.
pub fn set_conduit(method: Option<&str>) {
    let v = match method {
        Some("hvc") => HVC,
        Some("smc") => SMC,
        _ => UNSET,
    };
    CONDUIT.store(v, Ordering::Relaxed);
}

fn call(function: u64) -> Result<i64, Error> {
    let mut x0 = function;
    match CONDUIT.load(Ordering::Relaxed) {
        // SAFETY: HVC #0 with a PSCI function id in x0 is the documented PSCI call; for
        // SYSTEM_OFF and SYSTEM_RESET the hypervisor/firmware either powers the machine off or
        // returns a status in x0. No memory is accessed and x1-x3 are caller-saved scratch.
        HVC => unsafe {
            core::arch::asm!("hvc #0", inout("x0") x0, inout("x1") 0u64 => _, inout("x2") 0u64 => _, inout("x3") 0u64 => _, options(nomem, nostack));
        },
        // SAFETY: as above with the SMC conduit.
        SMC => unsafe {
            core::arch::asm!("smc #0", inout("x0") x0, inout("x1") 0u64 => _, inout("x2") 0u64 => _, inout("x3") 0u64 => _, options(nomem, nostack));
        },
        _ => return Err(Error::NoPsci),
    }
    Ok(x0 as i64)
}

/// Powers the machine off. Returns only if that was not possible.
pub fn power_off() -> Error {
    crate::sys::klog("power off requested");
    crate::virtio_blk::shutdown_flush();
    match call(SYSTEM_OFF) {
        Ok(status) => Error::Failed(status),
        Err(e) => e,
    }
}

/// Restarts the machine. Returns only if that was not possible.
pub fn restart() -> Error {
    crate::sys::klog("restart requested");
    crate::virtio_blk::shutdown_flush();
    match call(SYSTEM_RESET) {
        Ok(status) => Error::Failed(status),
        Err(e) => e,
    }
}
