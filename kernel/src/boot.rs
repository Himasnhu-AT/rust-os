//! Early boot: park secondary cores, set stack, clear BSS, jump to Rust.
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
    mov     x19, x0              // preserve DTB pointer
    mrs     x1, mpidr_el1
    and     x1, x1, #0xff
    cbnz    x1, 2f               // only core 0 continues (SMP comes later)
    adrp    x1, __stack_top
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
3:  mov     x0, x19
    bl      kmain
2:  wfe
    b       2b
"#
);

/// Returns the current exception level (0-3).
pub fn current_el() -> u64 {
    let el: u64;
    // SAFETY: reading CurrentEL is side-effect free.
    unsafe { asm!("mrs {}, CurrentEL", out(reg) el, options(nomem, nostack, preserves_flags)) };
    el >> 2
}
