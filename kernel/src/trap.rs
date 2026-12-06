//! Exception vectors. M2: report any fault (ESR/ELR/FAR) and stop. Real handling comes in M3.
use core::arch::{asm, global_asm};

global_asm!(
    r#"
    .section .text.vectors, "ax"
    .balign 0x800
    .global exception_vectors
exception_vectors:
    .macro ventry kind
    .balign 0x80
    mov     x0, #\kind
    b       exception_entry
    .endm
    .irp k, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15
    ventry \k
    .endr
exception_entry:
    bl      exception_handler
1:  wfe
    b       1b
"#
);

unsafe extern "C" {
    static exception_vectors: u8;
}

pub fn init() {
    // SAFETY: only takes the address of the vector table symbol and writes VBAR_EL1.
    unsafe {
        let addr = core::ptr::addr_of!(exception_vectors) as u64;
        asm!("msr vbar_el1, {}", "isb", in(reg) addr, options(nomem, nostack));
    }
}

#[unsafe(no_mangle)]
extern "C" fn exception_handler(kind: u64) -> ! {
    let (esr, elr, far): (u64, u64, u64);
    // SAFETY: reading system registers has no side effects.
    unsafe {
        asm!("mrs {}, esr_el1", out(reg) esr, options(nomem, nostack));
        asm!("mrs {}, elr_el1", out(reg) elr, options(nomem, nostack));
        asm!("mrs {}, far_el1", out(reg) far, options(nomem, nostack));
    }
    let names = ["sync", "irq", "fiq", "serror"];
    crate::println!(
        "\n*** EXCEPTION ({} from {}) ESR={:#x} EC={:#x} ELR={:#x} FAR={:#x}",
        names[(kind & 3) as usize],
        ["EL1/SP0", "EL1/SPx", "EL0/A64", "EL0/A32"][(kind >> 2) as usize],
        esr,
        esr >> 26,
        elr,
        far
    );
    crate::semihosting::exit(2)
}
