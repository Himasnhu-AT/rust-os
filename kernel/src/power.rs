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
    /// CPU_ON was refused.
    CpuOn(smp::psci::CpuOnError),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::NoPsci => write!(f, "this machine reports no PSCI firmware interface"),
            Error::Failed(c) => write!(f, "PSCI returned status {c}"),
            Error::CpuOn(e) => write!(f, "PSCI CPU_ON failed: {e}"),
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
    call_args(function, 0, 0, 0)
}

fn call_args(function: u64, a1: u64, a2: u64, a3: u64) -> Result<i64, Error> {
    let mut x0 = function;
    match CONDUIT.load(Ordering::Relaxed) {
        // SAFETY: HVC #0 with a PSCI function id in x0 and arguments in x1-x3 is the documented PSCI
        // call; the hypervisor/firmware returns a status in x0 (or, for SYSTEM_OFF and
        // SYSTEM_RESET, does not return). The registers are only values: any memory an argument
        // names (CPU_ON's entry point and context) is not accessed by this instruction, and x1-x3
        // are caller-saved scratch.
        HVC => unsafe {
            core::arch::asm!("hvc #0", inout("x0") x0, inout("x1") a1 => _, inout("x2") a2 => _, inout("x3") a3 => _, options(nomem, nostack));
        },
        // SAFETY: as above with the SMC conduit.
        SMC => unsafe {
            core::arch::asm!("smc #0", inout("x0") x0, inout("x1") a1 => _, inout("x2") a2 => _, inout("x3") a3 => _, options(nomem, nostack));
        },
        _ => return Err(Error::NoPsci),
    }
    Ok(x0 as i64)
}

/// Starts the CPU with the given MPIDR affinity at the physical address `entry`, passing `context` in
/// x0 (PSCI CPU_ON). Returns once the firmware accepted the request; the CPU is not running yet.
pub fn cpu_on(mpidr: u64, entry: u64, context: u64) -> Result<(), Error> {
    let status = call_args(smp::psci::CPU_ON_64, mpidr, entry, context)?;
    smp::psci::cpu_on_status(status).map_err(Error::CpuOn)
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
