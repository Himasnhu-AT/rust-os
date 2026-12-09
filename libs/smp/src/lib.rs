//! Pure logic of the SMP bring-up and the multi-CPU scheduler: PSCI status decoding, GICv3
//! redistributor lookup and SGI encoding, and the priority-class run-queue policy. The kernel owns
//! the registers, the locks and the context switch; this crate decides, and is tested on the host.
#![no_std]
#![forbid(unsafe_code)]

pub mod gic;
pub mod policy;
pub mod psci;

/// Most CPUs the kernel will use. The per-CPU tables are this big; a device tree that lists more
/// CPUs is reported (and the extra ones are left powered off), never silently truncated.
pub const MAX_CPUS: usize = 8;
