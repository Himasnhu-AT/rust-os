//! Physical frame allocator: one bit per 4 KiB frame.
use super::{PAGE, RAM_BASE, RAM_SIZE};
use spin::Mutex;

const FRAMES: usize = RAM_SIZE / PAGE;
const WORDS: usize = FRAMES / 64;

struct Frames {
    bits: [u64; WORDS], // 1 = used
    free: usize,
}

static FRAMES_ALLOC: Mutex<Frames> = Mutex::new(Frames {
    bits: [!0; WORDS],
    free: 0,
});

impl Frames {
    fn is_used(&self, i: usize) -> bool {
        self.bits[i / 64] >> (i % 64) & 1 == 1
    }
    fn set(&mut self, i: usize, used: bool) {
        let m = 1u64 << (i % 64);
        if used {
            self.bits[i / 64] |= m
        } else {
            self.bits[i / 64] &= !m
        }
    }
}

/// Marks everything from first_free to the end of RAM as free.
pub fn init(first_free: usize) {
    let mut f = FRAMES_ALLOC.lock();
    let start = (first_free - RAM_BASE).div_ceil(PAGE);
    for i in start..FRAMES {
        f.set(i, false);
    }
    f.free = FRAMES - start;
}

pub fn free_count() -> usize {
    FRAMES_ALLOC.lock().free
}
pub const fn total() -> usize {
    FRAMES
}

/// Allocates n physically contiguous zeroed frames; returns the physical address.
pub fn alloc_contig(n: usize) -> Option<usize> {
    let mut f = FRAMES_ALLOC.lock();
    let mut run = 0;
    for i in 0..FRAMES {
        if f.is_used(i) {
            run = 0;
            continue;
        }
        run += 1;
        if run == n {
            let first = i + 1 - n;
            for j in first..=i {
                f.set(j, true);
            }
            f.free -= n;
            let addr = RAM_BASE + first * PAGE;
            // SAFETY: frames were free, so nothing else references them; identity-mapped RW.
            unsafe { core::ptr::write_bytes(addr as *mut u8, 0, n * PAGE) };
            return Some(addr);
        }
    }
    None
}

pub fn alloc() -> Option<usize> {
    alloc_contig(1)
}

pub fn free(addr: usize) {
    let mut f = FRAMES_ALLOC.lock();
    let i = (addr - RAM_BASE) / PAGE;
    assert!(f.is_used(i), "double free of frame {addr:#x}");
    f.set(i, false);
    f.free += 1;
}
