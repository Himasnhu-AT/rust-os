//! Bridge between the shell (fsh) and the kernel: time, memory, processes, power, kernel log.
use crate::mm::{self, frame};
use alloc::{string::String, vec::Vec};
use fsh::{Host, MemInfo, Proc};

/// PL031 real-time clock on the QEMU virt machine (seconds since the Unix epoch).
const RTC: usize = mm::mmio(0x0901_0000);

static KLOG: spin::Mutex<Vec<String>> = spin::Mutex::new(Vec::new());

/// Appends a line to the kernel log (shown by 'dmesg').
pub fn klog(msg: &str) {
    crate::sched::without_irq(|| klog_locked(msg))
}

fn klog_locked(msg: &str) {
    let mut l = KLOG.lock();
    if l.len() >= 200 {
        l.remove(0);
    }
    let t = crate::desktop::uptime_ms();
    l.push(alloc::format!("[{:>5}.{:03}] {msg}", t / 1000, t % 1000));
}

pub fn unix_time() -> u64 {
    // SAFETY: the RTC data register is a device MMIO word inside the kernel's mapped device region.
    let v = unsafe { core::ptr::read_volatile(RTC as *const u32) };
    v as u64
}

pub struct KernelHost {
    pub screen: (u32, u32),
    /// The desktop's windows as processes; kernel threads are added when the list is asked for.
    pub procs: Vec<Proc>,
    pub killed: Vec<u32>,
}

/// Kernel threads as the processes `ps` shows (pid 500 + thread id), then the kernel itself.
fn kernel_procs() -> Vec<Proc> {
    crate::sched::snapshot()
        .into_iter()
        .map(|(id, name, st, ticks)| Proc {
            pid: 500 + id,
            name,
            state: match st {
                crate::sched::State::Running | crate::sched::State::Ready => 'R',
                crate::sched::State::Sleeping(_) | crate::sched::State::Blocked => 'S',
                crate::sched::State::Dead => 'Z',
            },
            mem_kib: 64 + ticks / 1000,
        })
        .chain(core::iter::once(Proc {
            pid: 1,
            name: "kernel".into(),
            state: 'R',
            mem_kib: 1024,
        }))
        .collect()
}

impl Host for KernelHost {
    fn uptime_ms(&self) -> u64 {
        crate::desktop::uptime_ms()
    }
    fn unix_time(&self) -> u64 {
        unix_time()
    }
    fn mem(&self) -> MemInfo {
        let (free, total) = (frame::free_count(), frame::total());
        MemInfo {
            total_kib: (total * mm::PAGE / 1024) as u64,
            free_kib: (free * mm::PAGE / 1024) as u64,
            heap_used_kib: (crate::ALLOC.used() / 1024) as u64,
            heap_total_kib: (mm::HEAP_FRAMES * mm::PAGE / 1024) as u64,
        }
    }
    fn screen(&self) -> (u32, u32) {
        self.screen
    }
    fn kernel_log(&self) -> Vec<String> {
        crate::sched::without_irq(|| KLOG.lock().clone())
    }
    fn processes(&self) -> Vec<Proc> {
        let mut all = self.procs.clone();
        all.extend(kernel_procs());
        all
    }
    fn kill(&mut self, pid: u32) -> bool {
        if pid > 1 && self.processes().iter().any(|p| p.pid == pid) {
            self.killed.push(pid);
            true
        } else {
            false
        }
    }
    fn power(&mut self, reboot: bool) {
        // PSCI does not return on success; a failure is reported to the log and the shell goes on
        let e = if reboot {
            crate::power::restart()
        } else {
            crate::power::power_off()
        };
        klog(&alloc::format!("power request failed: {e}"));
    }
    fn spawn_demo(&mut self, name: &str) -> Result<u32, String> {
        crate::proc::spawn_demo(name)
            .map(|id| 500 + id)
            .map_err(|e| alloc::format!("{e}"))
    }
    fn sleep_ms(&mut self, ms: u64) {
        crate::sched::sleep_ms(ms);
    }
}

static LOGIN_TEST: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static LOGIN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static PERSIST_CHECK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// `ferrite.persist-check=1` was given: this is the second boot of the persistence test.
pub fn persist_check() -> bool {
    PERSIST_CHECK.load(core::sync::atomic::Ordering::Relaxed)
}

/// `ferrite.login-test=1` was given: run the scripted login scenario (it needs console input).
pub fn login_test() -> bool {
    LOGIN_TEST.load(core::sync::atomic::Ordering::Relaxed)
}

static POWER_TEST: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// `ferrite.power-test=off|reset` was given: end the headless boot through the firmware.
pub fn power_test() -> Option<fdt::PowerTest> {
    match POWER_TEST.load(core::sync::atomic::Ordering::Relaxed) {
        1 => Some(fdt::PowerTest::Off),
        2 => Some(fdt::PowerTest::Reset),
        _ => None,
    }
}

/// `ferrite.login=1` was given: start the interactive login on the console.
pub fn login() -> bool {
    LOGIN.load(core::sync::atomic::Ordering::Relaxed)
}

/// Reads the device tree the loader passed in x0 and checks it against the memory layout the kernel
/// was built for. QEMU passes the blob when the kernel is booted as an arm64 Image (see boot.rs); a
/// missing or different layout is a configuration error, so this panics instead of guessing.
pub fn probe_dtb(x0: usize) {
    let (ram_lo, ram_hi) = (mm::RAM_BASE, mm::RAM_BASE + mm::RAM_SIZE);
    assert!(
        x0 != 0,
        "no device tree: x0 is 0 (boot the kernel image with QEMU -kernel; ELF boots pass no DTB)"
    );
    assert!(
        x0.is_multiple_of(8) && (ram_lo..ram_hi - 8).contains(&x0),
        "device tree pointer {x0:#x} is outside RAM"
    );
    // x0 is a physical address; the blob is read through the linear map.
    let blob_va = mm::phys_to_virt(x0);
    // SAFETY: x0 lies inside RAM that is mapped read/write; only the 8-byte header is read here.
    let head = unsafe { core::slice::from_raw_parts(blob_va as *const u8, 8) };
    assert!(
        head[..4] == [0xd0, 0x0d, 0xfe, 0xed],
        "device tree magic missing at {x0:#x}"
    );
    let total = u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as usize;
    assert!(
        (64..=(1 << 20)).contains(&total) && x0 + total <= ram_hi,
        "device tree size {total} is implausible"
    );
    // SAFETY: range checked above to be inside mapped RAM.
    let blob = unsafe { core::slice::from_raw_parts(blob_va as *const u8, total) };
    let f = fdt::Fdt::parse(blob).expect("device tree is malformed");
    let bootargs = f.string("chosen", "bootargs").unwrap_or("");
    let opts = fdt::BootOptions::parse(bootargs)
        .unwrap_or_else(|e| panic!("bad boot argument in '{bootargs}': {e:?}"));
    LOGIN_TEST.store(opts.login_test, core::sync::atomic::Ordering::Relaxed);
    LOGIN.store(opts.login, core::sync::atomic::Ordering::Relaxed);
    POWER_TEST.store(
        match opts.power_test {
            None => 0,
            Some(fdt::PowerTest::Off) => 1,
            Some(fdt::PowerTest::Reset) => 2,
        },
        core::sync::atomic::Ordering::Relaxed,
    );
    PERSIST_CHECK.store(opts.persist_check, core::sync::atomic::Ordering::Relaxed);
    crate::power::set_conduit(f.string("psci", "method"));
    let mut cpu_ids = [0u64; crate::cpu::MAX_CPUS];
    let (cpus, total) = match f.cpu_ids(&mut cpu_ids) {
        Ok(n) => (n, n),
        // more CPUs than the kernel has tables for: the first MAX_CPUS are used, and discover() says so
        Err(fdt::CpuListError::TooMany(n)) => (crate::cpu::MAX_CPUS, n),
        Err(e) => panic!("device tree CPU list is unusable: {e:?}"),
    };
    crate::cpu::discover(&cpu_ids[..cpus], total);
    let (base, size) = f.memory().expect("device tree has no memory node");
    crate::println!(
        "dtb: {} bytes at {:#x}, model '{}', {} cpu(s), memory {:?}",
        total,
        x0,
        f.string("", "model").unwrap_or("unknown"),
        f.cpu_count(),
        (base, size)
    );
    assert!(
        base as usize == mm::RAM_BASE && size as usize == mm::RAM_SIZE,
        "RAM layout {base:#x}+{size:#x} differs from the built-in {:#x}+{:#x}: run QEMU with -m 512M (dynamic RAM sizing is not implemented)",
        mm::RAM_BASE,
        mm::RAM_SIZE
    );
}
