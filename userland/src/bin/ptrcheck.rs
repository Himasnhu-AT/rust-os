#![no_std]
#![no_main]

use userland::*;

/// Passes hostile pointers to write(): every one must fail with EFAULT/EINVAL, never crash the kernel.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    const EFAULT: i64 = -14;
    const EINVAL: i64 = -22;
    let tests: [(u64, u64); 9] = [
        (0x4000_0000, 16),            // physical RAM base (no identity map any more)
        (0xFFFF_FF80_4008_0000, 16),  // kernel text at its higher-half address
        (0xFFFF_FF80_0900_0000, 16),  // UART through the kernel's device mapping
        (0xFFFF_FF80_6000_0000, 16),  // just past the end of RAM in the linear map
        (0x0900_0000, 16),            // device memory (UART)
        (0, 16),                      // null
        (0x1_3000_0000, 16),          // inside the user window but unmapped
        (u64::MAX - 4, 16),           // wraps around the address space
        (0x1_0000_0000 - 8, 16),      // straddles the end of kernel memory / start of user memory
    ];
    let mut bad = 0;
    for (ptr, len) in tests {
        let r = syscall(SYS_WRITE, 1, ptr, len);
        if r != EFAULT {
            bad += 1;
        }
    }
    // huge length is rejected up front
    if syscall(SYS_WRITE, 1, 0x1_0000_0000, 1 << 40) != EINVAL {
        bad += 1;
    }
    // ps(): hostile destination pointers fail with EFAULT, a too-small buffer with ERANGE (and the
    // pointer is not even looked at), and a valid buffer with a huge length is fine
    for (ptr, _) in tests {
        if syscall(SYS_PS, ptr, 4096, 0) != EFAULT {
            bad += 1;
        }
    }
    if syscall(SYS_PS, 0, 0, 0) != -34 || syscall(SYS_PS, 0x4000_0000, 31, 0) != -34 {
        bad += 1;
    }
    let mut recs = [0u8; 2048];
    if syscall(SYS_PS, recs.as_mut_ptr() as u64, 1 << 40, 0) < 1 {
        bad += 1;
    }
    // unknown syscall
    if syscall(9999, 0, 0, 0) != -38 {
        bad += 1;
    }
    if bad == 0 {
        print("ptrcheck: all hostile pointers rejected\n");
    }
    exit(bad)
}
