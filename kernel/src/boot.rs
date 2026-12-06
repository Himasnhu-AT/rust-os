//! Early boot: park secondary cores, set stack, clear BSS, build the page tables, turn the MMU on,
//! jump to the higher half and enter Rust.
//!
//! The image is linked at KBASE + its load address but starts executing at the physical load
//! address with the MMU off. Everything up to the `br` into the higher half is therefore
//! pc-relative (adrp/add give physical addresses there); the only absolute addresses are the two
//! literals below, which are only used after the MMU is on.
use core::arch::{asm, global_asm};

global_asm!(
    r#"
    .section .text.boot
    // arm64 Linux "Image" header so QEMU boots us as a kernel image and passes the DTB in x0
    b       _start
    .word   0
    .quad   0x80000              // text_offset (load at RAM base + 512 KiB)
    .quad   __image_size         // image size including bss and the boot stack
    .quad   0                    // flags: little endian, 4K pages
    .quad   0
    .quad   0
    .quad   0
    .word   0x644d5241           // magic "ARM\x64"
    .word   0
    .global _start
_start:
    mov     x19, x0              // preserve the DTB pointer (a physical address)
    mrs     x1, mpidr_el1
    and     x1, x1, #0xff
    cbnz    x1, 2f               // only core 0 continues (SMP comes later)
    adrp    x1, __stack_top      // physical: we still run at the load address
    add     x1, x1, :lo12:__stack_top
    mov     sp, x1
    adrp    x1, __bss_start
    add     x1, x1, :lo12:__bss_start
    adrp    x2, __bss_end
    add     x2, x2, :lo12:__bss_end
1:  cmp     x1, x2
    b.hs    3f
    str     xzr, [x1], #8
    b       1b
3:  bl      boot_map             // tables + MAIR/TCR/TTBR0 (identity) /TTBR1 (higher half)
    tlbi    vmalle1
    dsb     nsh
    isb
    mrs     x1, sctlr_el1
    orr     x1, x1, #(1 << 0)    // M: MMU
    orr     x1, x1, #(1 << 2)    // C: data cache
    orr     x1, x1, #(1 << 12)   // I: instruction cache
    orr     x1, x1, #(1 << 19)   // WXN: writable implies never-executable
    bic     x1, x1, #(1 << 1)    // A: no alignment trap
    msr     sctlr_el1, x1
    isb                          // the next fetch is through the temporary read+execute identity map
    ldr     x2, =4f              // absolute higher-half address of the label below
    br      x2
4:  ldr     x3, =__kbase         // from here on the pc is a kernel virtual address
    mov     x4, sp
    add     x4, x4, x3           // the boot stack moves to its linear-map alias
    mov     sp, x4
    mov     x29, xzr
    mov     x0, x19
    bl      kmain
2:  wfe
    b       2b
    .ltorg
"#
);

/// Returns the current exception level (0-3).
pub fn current_el() -> u64 {
    let el: u64;
    // SAFETY: reading CurrentEL is side-effect free.
    unsafe { asm!("mrs {}, CurrentEL", out(reg) el, options(nomem, nostack, preserves_flags)) };
    el >> 2
}
