//! Headless render boot test: renders the `wm` demo scene (two windows, title bars, text, cursor) and
//! the `deskui` desktop (anti-aliased fonts, windows, dock, pointer) into heap framebuffers through
//! `gfx` on aarch64 and compares the FNV-1a checksum of every pixel with the values the host tests pin. It does not present anything on a display: that needs a
//! framebuffer capability the kernel does not hand to user programs yet.
#![no_std]
#![no_main]

extern crate alloc;

use linked_list_allocator::LockedHeap;
use userland::*;

/// The framebuffers (128x96 and 1152x720 pixels, 3.3 MiB) are on the heap: user stacks are only 32 KiB.
const HEAP_SIZE: usize = 5 * 1024 * 1024;

#[global_allocator]
static ALLOC: LockedHeap = LockedHeap::empty();

#[unsafe(link_section = ".bss.heap")]
static mut HEAP: [u8; HEAP_SIZE] = [0; HEAP_SIZE];

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    // SAFETY: HEAP is a private static handed to the allocator exactly once, before any allocation.
    unsafe { ALLOC.lock().init((&raw mut HEAP).cast::<u8>(), HEAP_SIZE) };
    let mut ok = true;
    let got = wm::scene::demo_checksum();
    if got == wm::scene::DEMO_CHECKSUM {
        print(&alloc::format!(
            "wm-demo: compositor scene checksum {got:016x} OK\n"
        ));
    } else {
        print(&alloc::format!(
            "wm-demo: compositor scene checksum {got:016x} MISMATCH (expected {:016x})\n",
            wm::scene::DEMO_CHECKSUM
        ));
        ok = false;
    }
    let got = deskui::scene::demo_checksum();
    if got == deskui::scene::DESK_CHECKSUM {
        print(&alloc::format!(
            "wm-demo: desktop scene checksum {got:016x} OK\n"
        ));
    } else {
        print(&alloc::format!(
            "wm-demo: desktop scene checksum {got:016x} MISMATCH (expected {:016x})\n",
            deskui::scene::DESK_CHECKSUM
        ));
        ok = false;
    }
    exit(if ok { 0 } else { 1 });
}
