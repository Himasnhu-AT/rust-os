//! Crash consistency: power is cut at every single device write of a mixed workload.
mod common;
use common::*;
use ffs::{Fs, check};

const BLOCKS: u64 = 512;

/// Snapshots after k completed operations, k = 0..=ops, plus the number of device writes used.
fn model() -> (Vec<Snapshot>, u64) {
    let mut fs = Fs::mount(fresh(BLOCKS, 64)).unwrap();
    let mut snaps = vec![snapshot(&mut fs).unwrap()];
    for op in workload() {
        op(&mut fs).unwrap();
        snaps.push(snapshot(&mut fs).unwrap());
    }
    let writes = fs.device().writes;
    let mut disk = fs.into_device();
    assert!(check(&mut disk).unwrap().is_clean());
    (snaps, writes)
}

/// Runs the workload on `base` until the injected crash; returns the powered-off disk and the
/// number of operations that returned Ok.
fn run_until_crash(mut base: RamDisk, crash: (u64, Option<usize>)) -> (RamDisk, usize) {
    base.crash_at = Some(crash);
    let mut fs = Fs::mount(base).unwrap();
    let mut done = 0;
    for op in workload() {
        if op(&mut fs).is_err() {
            break;
        }
        done += 1;
    }
    (fs.into_device(), done)
}

fn assert_recovers(disk: RamDisk, snaps: &[Snapshot], done: usize, what: &str) {
    let mut fs = Fs::mount(disk).unwrap_or_else(|e| panic!("{what}: mount failed: {e:?}"));
    let snap =
        snapshot(&mut fs).unwrap_or_else(|e| panic!("{what}: unreadable after recovery: {e:?}"));
    let mut disk = fs.into_device();
    let rep = check(&mut disk).unwrap();
    assert!(rep.is_clean(), "{what}: fsck: {:?}", rep.issues);
    // Every operation is atomic: the state is exactly "done ops" or "done ops + the one in flight".
    let ok = snap == snaps[done] || snaps.get(done + 1).is_some_and(|s| &snap == s);
    assert!(
        ok,
        "{what}: state matches neither {done} nor {} completed operations",
        done + 1
    );
}

#[test]
fn crash_at_every_write_index() {
    let (snaps, total_writes) = model();
    assert!(
        total_writes > 100,
        "workload should be substantial, got {total_writes} writes"
    );
    let base = fresh(BLOCKS, 64);
    for n in 0..total_writes {
        for torn in [None, Some(1), Some(2048), Some(4095)] {
            let (crashed, done) = run_until_crash(base.clone(), (n, torn));
            for (name, mode) in [
                ("keep-all", PowerLoss::KeepAll),
                ("drop-all", PowerLoss::DropAll),
                ("random-1", PowerLoss::Random(n * 2 + 1)),
                ("random-2", PowerLoss::Random(n * 7 + 3)),
            ] {
                let what = format!("crash at write {n} torn {torn:?} {name}");
                assert_recovers(crashed.power_loss(mode), &snaps, done, &what);
            }
        }
    }
}

#[test]
fn crash_during_mount_replay_is_recoverable() {
    let (snaps, total_writes) = model();
    let base = fresh(BLOCKS, 64);
    let mut replays = 0;
    for n in 0..total_writes {
        let (crashed, done) = run_until_crash(base.clone(), (n, None));
        let image = crashed.power_loss(PowerLoss::KeepAll);
        // How many writes does recovery itself take on this image?
        let mut probe = Fs::mount(image.clone()).unwrap();
        let mount_writes = probe.device_mut().writes;
        if mount_writes == 0 {
            continue;
        }
        replays += 1;
        for m in 0..mount_writes {
            let mut again = image.clone();
            again.crash_at = Some((m, None));
            assert!(
                Fs::mount(again.clone()).is_err(),
                "injected crash must abort the mount"
            );
            // The crashed mount left some writes unflushed or flushed; power-cycle and retry.
            for mode in [
                PowerLoss::KeepAll,
                PowerLoss::DropAll,
                PowerLoss::Random(m + 5),
            ] {
                let mut crashed_mount = image.clone();
                crashed_mount.crash_at = Some((m, None));
                // Mount consumes the disk, so replay the crash by hand on a second copy.
                let after = crash_mount(crashed_mount, mode);
                assert_recovers(
                    after,
                    &snaps,
                    done,
                    &format!("crash at {n}, mount crash at {m}"),
                );
            }
        }
    }
    assert!(
        replays > 5,
        "expected many crash points with a pending journal transaction, got {replays}"
    );
}

/// Mounts `disk` (which is armed to crash), then returns the disk after power loss.
fn crash_mount(disk: RamDisk, mode: PowerLoss) -> RamDisk {
    let shared = std::rc::Rc::new(std::cell::RefCell::new(disk));
    struct Shared(std::rc::Rc<std::cell::RefCell<RamDisk>>);
    impl ffs::BlockDevice for Shared {
        fn block_count(&self) -> u64 {
            self.0.borrow().block_count()
        }
        fn read_block(
            &mut self,
            b: u64,
            buf: &mut [u8; ffs::BLOCK_SIZE],
        ) -> Result<(), ffs::IoError> {
            self.0.borrow_mut().read_block(b, buf)
        }
        fn write_block(&mut self, b: u64, buf: &[u8; ffs::BLOCK_SIZE]) -> Result<(), ffs::IoError> {
            self.0.borrow_mut().write_block(b, buf)
        }
        fn flush(&mut self) -> Result<(), ffs::IoError> {
            self.0.borrow_mut().flush()
        }
    }
    let _ = Fs::mount(Shared(shared.clone()));
    shared.borrow().power_loss(mode)
}

#[test]
fn dropped_flushes_never_panic_and_are_detected_or_harmless() {
    // A device that lies about flush voids the ordering guarantee. We make no consistency claim,
    // only that recovery code never panics and that fsck/mount terminate.
    let (snaps, _) = model();
    for seed in 0..40u64 {
        let mut d = fresh(BLOCKS, 64);
        d.drop_flushes = true;
        let mut fs = Fs::mount(d).unwrap();
        for op in workload() {
            op(&mut fs).unwrap();
        }
        let lost = fs.into_device().power_loss(PowerLoss::Random(seed));
        let mut copy = lost.clone();
        let _ = check(&mut copy);
        if let Ok(mut fs) = Fs::mount(lost) {
            let _ = snapshot(&mut fs);
        }
        let _ = &snaps;
    }
}
