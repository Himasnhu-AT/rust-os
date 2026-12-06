//! Kernel thread stacks with guard pages.
//!
//! Every thread stack lives in a fixed arena at the top of RAM, carved into slots of one guard page
//! plus STACK_PAGES stack pages. The arena is mapped with 4 KiB pages by `mmu::init` before the MMU is
//! switched on, and the guard page of every slot is left unmapped there for good. A stack overflow
//! therefore ends in a translation fault on the guard page instead of silently overwriting the
//! neighbouring slot or the heap.
//!
//! Why a fixed arena instead of remapping arbitrary frames at run time: RAM above the kernel image is
//! mapped with 2 MiB blocks, and replacing a live block by a table needs break-before-make, which
//! would unmap the very memory the running thread may be using. A pre-split arena never needs a live
//! remap, so no TLB maintenance can race with a running stack.
//!
//! Limitation: a single frame larger than one page can step over the guard page without touching it
//! (no stack probes); such a frame would land in the slot below.
use super::{PAGE, RAM_BASE, RAM_SIZE};
use spin::Mutex;

/// Usable stack pages per thread (64 KiB).
pub const STACK_PAGES: usize = 16;
/// Pages per slot: one guard page below the stack.
const SLOT_PAGES: usize = STACK_PAGES + 1;
const SLOT_BYTES: usize = SLOT_PAGES * PAGE;
/// Number of slots; bounds the number of live threads (the scheduler allows at most as many).
pub const SLOTS: usize = 128;
const L2_SPAN: usize = 2 * 1024 * 1024;
/// 2 MiB regions of the arena (the arena is mapped with 4 KiB pages, see `mmu::init`).
pub const L2_ENTRIES: usize = (SLOTS * SLOT_BYTES).div_ceil(L2_SPAN);
/// Physical (= virtual) start of the arena: the top of RAM, 2 MiB aligned.
pub const ARENA_BASE: usize = RAM_BASE + RAM_SIZE - L2_ENTRIES * L2_SPAN;
const ARENA_END: usize = ARENA_BASE + SLOTS * SLOT_BYTES;

const _: () = assert!(ARENA_BASE.is_multiple_of(L2_SPAN));
const _: () = assert!(
    crate::sched::MAX_THREADS <= SLOTS,
    "more threads than kernel stack slots"
);

/// Frames the frame allocator must not hand out (the arena proper).
pub const ARENA_FRAMES: usize = SLOTS * SLOT_PAGES;

/// True when pa lies in a slot's guard page (the arena is identity mapped).
pub const fn is_guard(pa: usize) -> bool {
    pa >= ARENA_BASE && pa < ARENA_END && (pa - ARENA_BASE) % SLOT_BYTES < PAGE
}

/// True when pa lies in the 2 MiB regions that `mmu::init` maps with 4 KiB pages for the arena.
pub const fn in_arena_window(pa: usize) -> bool {
    pa >= ARENA_BASE && pa < ARENA_BASE + L2_ENTRIES * L2_SPAN
}

/// Slot whose guard page contains addr, if any.
pub fn guard_slot(addr: usize) -> Option<usize> {
    is_guard(addr).then(|| (addr - ARENA_BASE) / SLOT_BYTES)
}

/// Bit i set = slot i in use.
static USED: Mutex<u128> = Mutex::new(0);

/// The scheduler reaps (drops) stacks inside the timer IRQ path, so the bitmap is only touched with
/// IRQs masked: a thread preempted while holding the lock would deadlock the reaper.
fn with_used<R>(f: impl FnOnce(&mut u128) -> R) -> R {
    crate::sched::without_irq(|| f(&mut USED.lock()))
}

/// An owned kernel stack; the slot is released on drop.
pub struct KStack {
    slot: usize,
}

impl KStack {
    /// Takes a free slot and zeroes its stack. None when all SLOTS slots are in use.
    pub fn alloc() -> Option<KStack> {
        let slot = with_used(|u| {
            let slot = (!*u).trailing_zeros() as usize;
            if slot >= SLOTS {
                return None;
            }
            *u |= 1u128 << slot;
            Some(slot)
        })?;
        let s = KStack { slot };
        // SAFETY: the slot was just claimed exclusively; its stack pages are mapped RW and lie inside the arena.
        unsafe { core::ptr::write_bytes(s.base() as *mut u8, 0, STACK_PAGES * PAGE) };
        Some(s)
    }
    /// Lowest usable address (just above the guard page).
    fn base(&self) -> usize {
        ARENA_BASE + self.slot * SLOT_BYTES + PAGE
    }
    /// One past the highest usable address; stacks grow down from here.
    pub fn top(&self) -> usize {
        self.base() + STACK_PAGES * PAGE
    }
    /// Address of this stack's guard page.
    pub fn guard(&self) -> usize {
        self.base() - PAGE
    }
}

impl Drop for KStack {
    fn drop(&mut self) {
        with_used(|u| {
            assert!(
                *u >> self.slot & 1 == 1,
                "double free of kernel stack slot {}",
                self.slot
            );
            *u &= !(1u128 << self.slot);
        });
    }
}

pub fn free_slots() -> usize {
    with_used(|u| SLOTS - u.count_ones() as usize)
}

/// Boot-time checks: slots exhaust and recycle, guard pages are really unmapped, stacks are mapped.
pub fn selftest() {
    use super::mmu;
    use alloc::vec::Vec;
    let free = free_slots();
    let mut held: Vec<KStack> = Vec::new();
    while let Some(s) = KStack::alloc() {
        held.push(s);
    }
    assert_eq!(held.len(), free, "slot count does not match free_slots");
    assert!(
        KStack::alloc().is_none(),
        "allocation succeeded with no free slot"
    );
    for s in &held {
        assert!(
            !mmu::is_mapped(s.guard()),
            "guard page below {:#x} is mapped",
            s.top()
        );
        assert!(
            mmu::is_mapped(s.guard() + PAGE),
            "stack bottom is not mapped"
        );
        assert!(mmu::is_mapped(s.top() - 1), "stack top is not mapped");
        assert!(s.top().is_multiple_of(16));
        assert_eq!(guard_slot(s.guard()), Some(s.slot));
        assert_eq!(guard_slot(s.guard() + PAGE), None);
    }
    drop(held);
    assert_eq!(free_slots(), free, "stack slots leaked");
    assert!(
        !mmu::is_mapped(mmu::boot_guard()),
        "boot stack guard page is mapped"
    );
    assert!(
        mmu::is_mapped(mmu::boot_guard() + PAGE),
        "boot stack is not mapped"
    );
    crate::println!("selftest: kernel stack guard pages OK ({SLOTS} slots, boot stack guarded)");
}
