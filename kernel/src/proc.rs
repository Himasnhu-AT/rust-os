//! User processes: building an address space, entering EL0 and the user-mode demo programs.
use crate::mm::uspace::{AddrSpace, Perm, USER_BASE};
use crate::sched;
use alloc::boxed::Box;
use core::arch::global_asm;

pub const STACK_PAGES: usize = 8;
pub const STACK_TOP: usize = USER_BASE + 0x80_0000;

global_asm!(
    r#"
    .global enter_user
enter_user:
    msr     elr_el1, x0
    msr     sp_el0, x1
    msr     spsr_el1, xzr
    mov     sp, x2
    mov     x0, xzr
    mov     x1, xzr
    mov     x2, xzr
    mov     x3, xzr
    mov     x4, xzr
    mov     x5, xzr
    mov     x6, xzr
    mov     x7, xzr
    mov     x8, xzr
    mov     x9, xzr
    mov     x10, xzr
    mov     x11, xzr
    mov     x12, xzr
    mov     x13, xzr
    mov     x14, xzr
    mov     x15, xzr
    mov     x16, xzr
    mov     x17, xzr
    mov     x18, xzr
    mov     x19, xzr
    mov     x20, xzr
    mov     x21, xzr
    mov     x22, xzr
    mov     x23, xzr
    mov     x24, xzr
    mov     x25, xzr
    mov     x26, xzr
    mov     x27, xzr
    mov     x28, xzr
    mov     x29, xzr
    mov     x30, xzr
    eret

    .section .rodata.user, "a"
    .balign 16
    .global user_hello_start
    .global user_hello_end
user_hello_start:
    mov     x19, #3
1:  mov     x0, #1
    adr     x1, 2f
    mov     x2, #16
    mov     x8, #1
    svc     #0
    subs    x19, x19, #1
    b.ne    1b
    mov     x8, #4
    svc     #0
    mov     x8, #3
    svc     #0
    mov     x0, #0
    mov     x8, #2
    svc     #0
2:  .ascii  "hello from EL0!\n"
user_hello_end:

    .balign 16
    .global user_badread_start
    .global user_badread_end
user_badread_start:
    movz    x1, #0x4000, lsl #16
    ldr     x0, [x1]
    mov     x8, #2
    svc     #0
user_badread_end:

    .balign 16
    .global user_badwrite_start
    .global user_badwrite_end
user_badwrite_start:
    adr     x1, .
    str     x0, [x1]
    mov     x8, #2
    svc     #0
user_badwrite_end:
    .text
"#
);

unsafe extern "C" {
    fn enter_user(entry: usize, user_sp: usize, kstack_top: usize) -> !;
    static user_hello_start: u8;
    static user_hello_end: u8;
    static user_badread_start: u8;
    static user_badread_end: u8;
    static user_badwrite_start: u8;
    static user_badwrite_end: u8;
}

/// Entry point of every user process's kernel thread: drops to EL0.
pub extern "C" fn user_main(_arg: usize) {
    let (entry, sp, ktop) = sched::with_current(|t| (t.user_entry, t.user_sp, t.kstack_top));
    // SAFETY: the address space is active (the scheduler switched TTBR0 before running this thread),
    // entry/sp are mapped user addresses, and ktop is this thread's kernel stack top.
    unsafe { enter_user(entry, sp, ktop & !15) }
}

/// Builds an address space containing the code (RX at USER_BASE) and a stack, and starts it.
pub fn spawn_code(name: &str, code: &[u8]) -> Option<u32> {
    let mut space = Box::new(AddrSpace::new()?);
    space
        .map_new(USER_BASE, code.len().max(1), Perm::ReadExec, code)
        .ok()?;
    space
        .map_new(
            STACK_TOP - STACK_PAGES * 4096,
            STACK_PAGES * 4096,
            Perm::ReadWrite,
            &[],
        )
        .ok()?;
    Some(sched::spawn_user(name, space, USER_BASE, STACK_TOP))
}

fn blob(start: *const u8, end: *const u8) -> &'static [u8] {
    // SAFETY: start/end delimit a block of code placed in .rodata by the assembler above.
    unsafe { core::slice::from_raw_parts(start, end as usize - start as usize) }
}

pub fn spawn_demo(which: &str) -> Option<u32> {
    let code = match which {
        "hello" => blob(&raw const user_hello_start, &raw const user_hello_end),
        "badread" => blob(&raw const user_badread_start, &raw const user_badread_end),
        "badwrite" => blob(&raw const user_badwrite_start, &raw const user_badwrite_end),
        _ => return None,
    };
    spawn_code(which, code)
}
