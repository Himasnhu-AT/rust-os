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
            heap_used_kib: (crate::ALLOC.lock().used() / 1024) as u64,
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
    fn sleep_ms(&mut self, ms: u64) {
        let end = crate::desktop::uptime_ms() + ms;
        while crate::desktop::uptime_ms() < end {
            core::hint::spin_loop();
        }
    }
}
