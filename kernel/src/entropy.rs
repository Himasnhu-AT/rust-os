//! Random bytes for user programs (SYS_GETRANDOM): a ChaCha20 key-erasure generator
//! (`net::rng::EntropyPool`) seeded once at boot from virtio-rng. Without a working virtio-rng
//! device the pool stays empty and the syscall returns ENOTSUP: there is no timer or counter
//! fallback, because a guessable seed would turn TLS into theatre.
use crate::sched;
use net::rng::{EntropyError, EntropyPool, MAX_REQUEST};
use spin::Mutex;

static POOL: Mutex<EntropyPool> = Mutex::new(EntropyPool::unseeded());

/// Seeds the pool from virtio-rng (a second draw, independent of the one that seeds TCP).
/// Prints what happened; a missing source is not an error here, it is reported by every request.
pub fn init() {
    match crate::virtio_rng::seed() {
        Ok(mut s) => {
            let d = sched::irq_save();
            let r = POOL.lock().seed(s);
            sched::irq_restore(d);
            s.fill(0);
            core::hint::black_box(&s);
            match r {
                Ok(()) => crate::println!("entropy: SYS_GETRANDOM seeded from virtio-rng"),
                Err(e) => crate::println!("entropy: SYS_GETRANDOM disabled: seed refused ({e:?})"),
            }
        }
        Err(e) => crate::println!(
            "entropy: SYS_GETRANDOM disabled: no entropy source ({e:?}); attach -device virtio-rng-device"
        ),
    }
}

/// Fills `out` (1..=MAX_REQUEST bytes) with random bytes. Errors map to errno values in syscall.rs.
pub fn fill(out: &mut [u8]) -> Result<(), EntropyError> {
    let d = sched::irq_save();
    let r = POOL.lock().fill(out);
    sched::irq_restore(d);
    r
}

pub const MAX: usize = MAX_REQUEST;
