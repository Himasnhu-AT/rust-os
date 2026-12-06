//! Memory management: MMU (W^X identity map), frame allocator, kernel heap.
pub mod frame;
pub mod kstack;
pub mod mmu;
pub mod uspace;

pub const RAM_BASE: usize = 0x4000_0000;
/// Matches QEMU "-m 512M". Replaced by device-tree parsing later.
pub const RAM_SIZE: usize = 512 * 1024 * 1024;
pub const PAGE: usize = 4096;
pub const HEAP_FRAMES: usize = 32768; // 128 MiB

unsafe extern "C" {
    static __kernel_end: u8;
}

pub fn kernel_end() -> usize {
    core::ptr::addr_of!(__kernel_end) as usize
}

pub fn init() {
    mmu::init();
    frame::init(kernel_end());
    frame::reserve(kstack::ARENA_BASE, kstack::ARENA_FRAMES);
    let base = frame::alloc_contig(HEAP_FRAMES).expect("heap frames");
    // SAFETY: the range was just reserved exclusively for the heap and is mapped RW.
    unsafe { crate::ALLOC.init(base as *mut u8, HEAP_FRAMES * PAGE) };
    crate::println!(
        "mm: MMU on (W^X), {} MiB RAM, {} frames free, heap {} MiB at {:#x}",
        RAM_SIZE >> 20,
        frame::free_count(),
        (HEAP_FRAMES * PAGE) >> 20,
        base
    );
}
