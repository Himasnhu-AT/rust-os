//! ARM semihosting: lets the kernel report an exit status to QEMU (-semihosting).
use core::arch::asm;

const SYS_EXIT: u64 = 0x18;
const APPLICATION_EXIT: u64 = 0x20026;

pub fn exit(code: u64) -> ! {
    let block: [u64; 2] = [APPLICATION_EXIT, code];
    // SAFETY: semihosting call; if no debugger/QEMU handles it, we fall into the park loop.
    unsafe {
        asm!("hlt #0xf000", in("x0") SYS_EXIT, in("x1") block.as_ptr(), options(nostack));
    }
    loop {
        // SAFETY: wfe has no memory effects.
        unsafe { asm!("wfe", options(nomem, nostack)) };
    }
}
