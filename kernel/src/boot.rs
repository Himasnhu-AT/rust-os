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
    cbnz    x1, 2f               // only core 0 enters here; the others are started later by PSCI CPU_ON (secondary_start)
    msr     tpidr_el1, xzr       // TPIDR_EL1 holds the CPU index (smp::cpu_id); the boot CPU is 0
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

    // Entry of a secondary CPU, started by PSCI CPU_ON (see smp.rs). It starts at its physical
    // address with the MMU and caches off, x0 = physical address of its CpuBoot block (the PSCI
    // context id). The block holds the translation registers of the boot CPU, so every CPU runs with
    // identical settings, and the temporary identity map (boot CPU's BOOT_L1, kept intact for this)
    // lets the instruction after the MMU is enabled still be fetched. Nothing is stored before the
    // jump to the higher half and nothing is read after the MMU is on except through registers.
    .global secondary_start
secondary_start:
    mov     x19, x0
    ldp     x1, x2, [x19, #0]    // mair, tcr
    ldp     x3, x4, [x19, #16]   // ttbr0 (boot identity map), ttbr1
    ldp     x5, x6, [x19, #32]   // sctlr (with M, C, I, WXN set), cpacr
    ldp     x7, x8, [x19, #48]   // stack top (higher-half address), cpu index
    ldr     x9, [x19, #64]       // higher-half address of secondary_entry
    msr     mair_el1, x1
    msr     tcr_el1, x2
    msr     ttbr0_el1, x3
    msr     ttbr1_el1, x4
    msr     cpacr_el1, x6
    isb
    tlbi    vmalle1
    dsb     nsh
    isb
    msr     sctlr_el1, x5        // MMU on: the next fetch is through the identity map
    isb
    mov     sp, x7
    mov     x29, xzr
    msr     tpidr_el1, x8
    mov     x0, x8
    br      x9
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
