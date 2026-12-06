//! GICv3 interrupt controller + the EL1 physical timer (100 Hz tick).
use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

const GICD: usize = crate::mm::mmio(0x0800_0000);
const GICR: usize = crate::mm::mmio(0x080A_0000); // redistributor 0 (RD frame); SGI/PPI frame is +0x10000
const SGI: usize = GICR + 0x1_0000;
const TIMER_PPI: u32 = 30; // EL1 physical timer, non-secure
pub const HZ: u64 = 100;

static TICKS: AtomicU64 = AtomicU64::new(0);
static RELOAD: AtomicU64 = AtomicU64::new(0);

/// Timer ticks since boot (incremented by the IRQ handler).
pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

fn w32(addr: usize, v: u32) {
    // SAFETY: addr is a GICv3 MMIO register inside the kernel's mapped device region.
    unsafe { core::ptr::write_volatile(addr as *mut u32, v) }
}

fn r32(addr: usize) -> u32 {
    // SAFETY: addr is a GICv3 MMIO register inside the kernel's mapped device region.
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

/// Brings up the distributor, redistributor and CPU interface, then starts the periodic timer.
pub fn init() {
    // Distributor: affinity routing + group 1 enable.
    w32(GICD, (1 << 4) | (1 << 1) | 1);
    // Redistributor: wake the core.
    let waker = r32(GICR + 0x14);
    w32(GICR + 0x14, waker & !(1 << 1));
    let mut spins = 0u32;
    while r32(GICR + 0x14) & (1 << 2) != 0 {
        spins += 1;
        assert!(
            spins < 10_000_000,
            "GICv3 redistributor did not wake up (GICR_WAKER.ChildrenAsleep stuck)"
        );
    }
    // Timer PPI: group 1, priority, enable.
    w32(SGI + 0x80, r32(SGI + 0x80) | (1 << TIMER_PPI));
    // SAFETY: byte-wide write to the priority register of the timer PPI.
    unsafe { core::ptr::write_volatile((SGI + 0x400 + TIMER_PPI as usize) as *mut u8, 0x80) };
    w32(SGI + 0x100, 1 << TIMER_PPI);
    // CPU interface via system registers.
    // SAFETY: configures the GIC CPU interface (SRE, priority mask, group 1 enable) and the timer.
    unsafe {
        asm!(
            "mrs {t}, icc_sre_el1",
            "orr {t}, {t}, #1",
            "msr icc_sre_el1, {t}",
            "isb",
            "mov {t}, #0xff",
            "msr icc_pmr_el1, {t}",
            "mov {t}, #1",
            "msr icc_igrpen1_el1, {t}",
            "isb",
            t = out(reg) _,
            options(nomem, nostack)
        );
        let frq: u64;
        asm!("mrs {}, cntfrq_el0", out(reg) frq, options(nomem, nostack));
        let reload = frq / HZ;
        RELOAD.store(reload, Ordering::Relaxed);
        asm!(
            "msr cntp_tval_el0, {r}",
            "mov {t}, #1",
            "msr cntp_ctl_el0, {t}",
            "isb",
            r = in(reg) reload,
            t = out(reg) _,
            options(nomem, nostack)
        );
    }
}

/// Unmasks IRQs at the CPU.
pub fn enable() {
    // SAFETY: clears the I bit in DAIF; the vector table and handler are installed.
    unsafe { asm!("msr daifclr, #2", options(nomem, nostack)) };
}

/// Sleeps the core until the next interrupt.
pub fn wait() {
    // SAFETY: wfi just halts until an interrupt is pending.
    unsafe { asm!("wfi", options(nomem, nostack)) };
}

/// Called from the IRQ vector (interrupts masked).
#[unsafe(no_mangle)]
extern "C" fn irq_handler() {
    let intid: u64;
    // SAFETY: acknowledges the highest-priority pending interrupt.
    unsafe { asm!("mrs {}, icc_iar1_el1", out(reg) intid, options(nomem, nostack)) };
    let id = (intid & 0xffffff) as u32;
    if id == TIMER_PPI {
        // SAFETY: re-arms the one-shot countdown for the next tick.
        unsafe {
            asm!("msr cntp_tval_el0, {}", "isb", in(reg) RELOAD.load(Ordering::Relaxed), options(nomem, nostack))
        };
        TICKS.fetch_add(1, Ordering::Relaxed);
    }
    if id < 1020 {
        // SAFETY: signals end-of-interrupt for the INTID we acknowledged.
        unsafe { asm!("msr icc_eoir1_el1, {}", in(reg) intid, options(nomem, nostack)) };
    }
    // EOI first: the scheduler may switch away and not return here for a while.
    if id == TIMER_PPI {
        crate::console::poll_rx(); // interrupts are masked here, so the ring lock is free
        crate::sched::tick();
    }
}
