//! PSCI (Arm Power State Coordination Interface) function ids and status codes used for CPU bring-up.

/// CPU_ON, SMC64/HVC64 calling convention: x1 = target MPIDR, x2 = entry point (physical), x3 = context id.
pub const CPU_ON_64: u64 = 0xC400_0003;

/// Why PSCI refused to start a CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuOnError {
    NotSupported,
    InvalidParameters,
    Denied,
    /// The CPU is already running (it was started before, or the firmware started it).
    AlreadyOn,
    /// A CPU_ON for this CPU is already in progress.
    OnPending,
    InternalFailure,
    NotPresent,
    Disabled,
    InvalidAddress,
    /// A status the specification does not define for CPU_ON.
    Unknown(i64),
}

/// Decodes the status CPU_ON returned in x0.
pub fn cpu_on_status(raw: i64) -> Result<(), CpuOnError> {
    match raw {
        0 => Ok(()),
        -1 => Err(CpuOnError::NotSupported),
        -2 => Err(CpuOnError::InvalidParameters),
        -3 => Err(CpuOnError::Denied),
        -4 => Err(CpuOnError::AlreadyOn),
        -5 => Err(CpuOnError::OnPending),
        -6 => Err(CpuOnError::InternalFailure),
        -7 => Err(CpuOnError::NotPresent),
        -8 => Err(CpuOnError::Disabled),
        -9 => Err(CpuOnError::InvalidAddress),
        other => Err(CpuOnError::Unknown(other)),
    }
}

impl core::fmt::Display for CpuOnError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            CpuOnError::NotSupported => write!(f, "CPU_ON is not supported"),
            CpuOnError::InvalidParameters => write!(f, "invalid parameters (no such MPIDR?)"),
            CpuOnError::Denied => write!(f, "denied"),
            CpuOnError::AlreadyOn => write!(f, "the CPU is already on"),
            CpuOnError::OnPending => write!(f, "a CPU_ON for this CPU is already pending"),
            CpuOnError::InternalFailure => write!(f, "internal firmware failure"),
            CpuOnError::NotPresent => write!(f, "the CPU is not present"),
            CpuOnError::Disabled => write!(f, "the CPU is disabled"),
            CpuOnError::InvalidAddress => write!(f, "invalid entry point address"),
            CpuOnError::Unknown(c) => write!(f, "unknown PSCI status {c}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses() {
        assert_eq!(cpu_on_status(0), Ok(()));
        assert_eq!(cpu_on_status(-2), Err(CpuOnError::InvalidParameters));
        assert_eq!(cpu_on_status(-4), Err(CpuOnError::AlreadyOn));
        assert_eq!(cpu_on_status(-9), Err(CpuOnError::InvalidAddress));
        assert_eq!(cpu_on_status(-100), Err(CpuOnError::Unknown(-100)));
        assert_eq!(cpu_on_status(7), Err(CpuOnError::Unknown(7)));
    }

    #[test]
    fn function_id_is_the_64_bit_cpu_on() {
        // SMC Calling Convention: fast call (bit 31), 64-bit (bit 30), standard service 4 (PSCI), function 3
        assert_eq!(CPU_ON_64, 0xC400_0003);
    }
}
