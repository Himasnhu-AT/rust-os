//! Negative boot tests, each behind its own cargo feature. A build with one of these features
//! deliberately breaks a kernel rule once boot has finished; scripts/fault-tests.sh boots it and
//! checks for the specific diagnostic and the semihosting exit status.
//!
//! - stack-overflow-test: a kernel thread recurses until it overflows its stack (expects the
//!   "kernel stack overflow in thread" report, exit status 2).
//! - stack-overflow-test-boot: same on the boot stack of kmain.
//! - heap-exhaust-test: allocates more than the heap holds (expects the allocation-failure panic,
//!   exit status 1).

/// Runs the test selected by the enabled feature. Never returns when a feature is on.
pub fn run() {
    #[cfg(feature = "stack-overflow-test-boot")]
    {
        crate::println!("negtest: recursing on the boot stack until it overflows...");
        let n = recurse(0);
        crate::println!("negtest: boot stack overflow NOT DETECTED ({n})");
    }
    #[cfg(all(
        feature = "stack-overflow-test",
        not(feature = "stack-overflow-test-boot")
    ))]
    {
        crate::sched::spawn("overflow-test", overflow_thread, 0).expect("spawn overflow-test");
        // the thread dies with the kernel; if it does not, the missing diagnostic fails the test
        loop {
            crate::irq::wait();
        }
    }
    #[cfg(feature = "heap-exhaust-test")]
    {
        crate::println!("negtest: allocating more than the heap holds...");
        let v: alloc::vec::Vec<u8> =
            alloc::vec::Vec::with_capacity(crate::mm::HEAP_FRAMES * crate::mm::PAGE + 1);
        // black_box: the optimiser may otherwise drop an allocation whose contents are never used
        let v = core::hint::black_box(v);
        crate::println!("negtest: heap exhaustion NOT DETECTED ({})", v.capacity());
    }
}

/// Recurses with a frame that cannot be optimised away, below one page so the guard page is hit.
#[cfg(feature = "stack-overflow-test")]
#[inline(never)]
fn recurse(depth: u64) -> u64 {
    let mut pad = [0u8; 512];
    // volatile so the compiler cannot drop the array or turn the recursion into a loop
    // SAFETY: index 0 of a 512-byte local array.
    unsafe { core::ptr::write_volatile(pad.as_mut_ptr(), depth as u8) };
    let r = recurse(core::hint::black_box(depth + 1));
    // SAFETY: as above; reading after the call keeps the frame live across it.
    r + u64::from(unsafe { core::ptr::read_volatile(pad.as_ptr()) })
}

#[cfg(all(
    feature = "stack-overflow-test",
    not(feature = "stack-overflow-test-boot")
))]
extern "C" fn overflow_thread(_: usize) {
    crate::println!("negtest: recursing in a kernel thread until its stack overflows...");
    let n = recurse(0);
    crate::println!("negtest: thread stack overflow NOT DETECTED ({n})");
    crate::semihosting::exit(0)
}
