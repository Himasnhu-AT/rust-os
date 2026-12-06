//! Bridge between the shell (fsh) and the kernel: time, memory, processes, power, kernel log.
use crate::mm::{self, frame};
use alloc::{string::String, vec::Vec};
use fsh::{Host, MemInfo, Proc};

/// PL031 real-time clock on the QEMU virt machine (seconds since the Unix epoch).
const RTC: usize = 0x0901_0000;

static KLOG: spin::Mutex<Vec<String>> = spin::Mutex::new(Vec::new());

/// Appends a line to the kernel log (shown by 'dmesg').
pub fn klog(msg: &str) {
    let mut l = KLOG.lock();
    if l.len() >= 200 {
        l.remove(0);
    }
    let t = crate::desktop::uptime_ms();
    l.push(alloc::format!("[{:>5}.{:03}] {msg}", t / 1000, t % 1000));
}

pub fn unix_time() -> u64 {
    // SAFETY: the RTC data register is a device MMIO word inside the identity-mapped device region.
    let v = unsafe { core::ptr::read_volatile(RTC as *const u32) };
    v as u64
}

pub struct KernelHost {
    pub screen: (u32, u32),
    pub procs: Vec<Proc>,
    pub killed: Vec<u32>,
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
        KLOG.lock().clone()
    }
    fn processes(&self) -> Vec<Proc> {
        self.procs.clone()
    }
    fn kill(&mut self, pid: u32) -> bool {
        if pid > 1 && self.procs.iter().any(|p| p.pid == pid) {
            self.killed.push(pid);
            true
        } else {
            false
        }
    }
    fn power(&mut self, _reboot: bool) {
        klog("power off requested");
        crate::semihosting::exit(0);
    }
    fn spawn_demo(&mut self, name: &str) -> Option<u32> {
        crate::proc::spawn_demo(name).map(|id| 500 + id)
    }
    fn sleep_ms(&mut self, ms: u64) {
        let end = crate::desktop::uptime_ms() + ms;
        while crate::desktop::uptime_ms() < end {
            core::hint::spin_loop();
        }
    }
}

/// Locates the device tree: x0 if the loader provided one, otherwise a scan of RAM (QEMU places the
/// blob somewhere in RAM when booting a bare ELF and leaves x0 empty). Logs what it describes.
pub fn probe_dtb(x0: usize) {
    let (ram_lo, ram_hi) = (mm::RAM_BASE, mm::RAM_BASE + mm::RAM_SIZE);
    let image = (mm::RAM_BASE, mm::kernel_end());
    let candidates = core::iter::once(x0).chain((ram_lo..ram_hi).step_by(4096));
    for base in candidates {
        if base == 0
            || base % 8 != 0
            || !(ram_lo..ram_hi - 8).contains(&base)
            || (image.0..image.1).contains(&base) && base >= 0x4008_0000
        {
            continue;
        }
        // SAFETY: base lies inside RAM that is mapped read/write; only 8 bytes are read here.
        let head = unsafe { core::slice::from_raw_parts(base as *const u8, 8) };
        if head[..4] != [0xd0, 0x0d, 0xfe, 0xed] {
            continue;
        }
        let total = u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as usize;
        if !(64..=(1 << 20)).contains(&total) || base + total > ram_hi {
            continue;
        }
        // SAFETY: range checked above to be inside mapped RAM.
        let blob = unsafe { core::slice::from_raw_parts(base as *const u8, total) };
        if let Ok(f) = fdt::Fdt::parse(blob) {
            let mem = f.memory();
            crate::println!(
                "dtb: {} bytes at {:#x}, model '{}', {} cpu(s), memory {:?}",
                total,
                base,
                f.string("", "model").unwrap_or("?"),
                f.cpu_count(),
                mem
            );
            if let Some((b, s)) = mem
                && (b as usize != mm::RAM_BASE || s as usize != mm::RAM_SIZE)
            {
                crate::println!(
                    "dtb: warning: RAM differs from the built-in layout (run QEMU with -m 512M)"
                );
            }
            return;
        }
    }
    crate::println!("dtb: not found (x0={x0:#x})");
}
