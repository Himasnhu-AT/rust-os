//! Multi-CPU support: the CPU table, per-CPU identity, and bringing up the secondary CPUs.
//!
//! The device tree names the CPUs (their MPIDR affinity values); CPU 0 is the one that booted, the
//! others are started one by one with PSCI CPU_ON at `secondary_start` (boot.rs), which turns the
//! MMU on with the boot CPU's own translation settings and enters [secondary_entry] on a private
//! boot stack. A CPU's index is kept in TPIDR_EL1 ([cpu_id]). docs/SMP.md has the locking rules.
use crate::mm::{self, mmu};
use core::arch::asm;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

pub use smp::MAX_CPUS;

/// Boot stack of a secondary CPU. It becomes the stack of that CPU's idle thread, which only runs
/// the scheduler and interrupt handlers. There is no guard page (a static in the image cannot be
/// remapped); thread stacks, which run everything else, have guard pages (mm/kstack.rs).
const STACK_BYTES: usize = 32 * 1024;

#[repr(C, align(4096))]
struct Stack(UnsafeCell<[u8; STACK_BYTES]>);
// SAFETY: a stack is used by exactly one CPU (index = cpu - 1) from the moment it is started; the
// boot CPU only takes its address.
unsafe impl Sync for Stack {}

/// What a starting CPU needs, read by it with the MMU and caches off (see `secondary_start`).
#[repr(C, align(64))]
struct CpuBoot(UnsafeCell<[u64; 16]>);
// SAFETY: written only by the boot CPU before it issues CPU_ON for the CPU that reads it (and cleaned
// to memory first), never written again.
unsafe impl Sync for CpuBoot {}

static STACKS: [Stack; MAX_CPUS - 1] =
    [const { Stack(UnsafeCell::new([0; STACK_BYTES])) }; MAX_CPUS - 1];
static BOOT: [CpuBoot; MAX_CPUS] = [const { CpuBoot(UnsafeCell::new([0; 16])) }; MAX_CPUS];

/// MPIDR affinity value (as in the device tree `reg`) of each CPU; index 0 is the boot CPU.
static MPIDR: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// CPUs the device tree describes (at most MAX_CPUS).
static CONFIGURED: AtomicUsize = AtomicUsize::new(1);
/// Bit i set = CPU i has finished its bring-up and takes interrupts.
static ONLINE: AtomicU64 = AtomicU64::new(1);

/// Index of the CPU running this code (0 = the boot CPU). Callers that must not be moved to another
/// CPU in the middle (everything that uses the result for per-CPU data) run with IRQs masked.
pub fn cpu_id() -> usize {
    let id: u64;
    // SAFETY: reading TPIDR_EL1 has no side effects; the kernel stores the CPU index there.
    unsafe { asm!("mrs {}, tpidr_el1", out(reg) id, options(nomem, nostack, preserves_flags)) };
    id as usize
}

/// MPIDR affinity value of CPU `cpu`.
pub fn mpidr(cpu: usize) -> u64 {
    MPIDR[cpu].load(Ordering::Relaxed)
}

/// Number of CPUs that are online.
pub fn online_count() -> usize {
    ONLINE.load(Ordering::Acquire).count_ones() as usize
}

/// True if CPU `cpu` is online.
pub fn is_online(cpu: usize) -> bool {
    cpu < MAX_CPUS && ONLINE.load(Ordering::Acquire) >> cpu & 1 == 1
}

/// Number of CPUs the machine has (online or not yet started).
pub fn configured() -> usize {
    CONFIGURED.load(Ordering::Relaxed)
}

fn read_mpidr() -> u64 {
    let m: u64;
    // SAFETY: reading MPIDR_EL1 has no side effects.
    unsafe { asm!("mrs {}, mpidr_el1", out(reg) m, options(nomem, nostack, preserves_flags)) };
    m & 0xff_00ff_ffff
}

/// Records the CPUs from the device tree (before anything else runs on another CPU). The boot CPU
/// becomes index 0, the others follow in device-tree order. Panics when the boot CPU is not listed:
/// the device tree and the hardware disagree and nothing sensible can be done.
pub fn discover(ids: &[u64], total: usize) {
    let boot = read_mpidr();
    assert!(
        ids.contains(&boot),
        "the boot CPU (MPIDR {boot:#x}) is not in the device tree's CPU list {ids:x?}"
    );
    MPIDR[0].store(boot, Ordering::Relaxed);
    let mut n = 1;
    for &id in ids.iter().filter(|&&id| id != boot) {
        MPIDR[n].store(id, Ordering::Relaxed);
        n += 1;
    }
    CONFIGURED.store(n, Ordering::Relaxed);
    if total > ids.len() {
        crate::println!(
            "smp: the device tree lists {total} CPUs; only the first {} are used, the rest stay off",
            ids.len()
        );
    }
}

fn read_sysreg(which: Sysreg) -> u64 {
    let v: u64;
    // SAFETY: reading an EL1 system register has no side effects.
    unsafe {
        match which {
            Sysreg::Mair => asm!("mrs {}, mair_el1", out(reg) v, options(nomem, nostack)),
            Sysreg::Tcr => asm!("mrs {}, tcr_el1", out(reg) v, options(nomem, nostack)),
            Sysreg::Ttbr1 => asm!("mrs {}, ttbr1_el1", out(reg) v, options(nomem, nostack)),
            Sysreg::Sctlr => asm!("mrs {}, sctlr_el1", out(reg) v, options(nomem, nostack)),
            Sysreg::Cpacr => asm!("mrs {}, cpacr_el1", out(reg) v, options(nomem, nostack)),
        }
    }
    v
}

#[derive(Clone, Copy)]
enum Sysreg {
    Mair,
    Tcr,
    Ttbr1,
    Sctlr,
    Cpacr,
}

unsafe extern "C" {
    fn secondary_start();
}

/// Starts every other CPU the device tree lists and waits for each to come online. A CPU that the
/// firmware refuses or that does not report in is a fatal error naming it: running with fewer
/// CPUs than the machine has, without saying so, would hide a broken bring-up.
pub fn start_secondaries() {
    let n = configured();
    for cpu in 1..n {
        let block = BOOT[cpu].0.get() as *mut u64;
        let stack_top = STACKS[cpu - 1].0.get() as usize + STACK_BYTES;
        let words: [u64; 9] = [
            read_sysreg(Sysreg::Mair),
            read_sysreg(Sysreg::Tcr),
            mmu::boot_root() as u64,
            read_sysreg(Sysreg::Ttbr1),
            read_sysreg(Sysreg::Sctlr),
            read_sysreg(Sysreg::Cpacr),
            stack_top as u64,
            cpu as u64,
            secondary_entry as extern "C" fn(usize) -> ! as usize as u64,
        ];
        for (i, w) in words.iter().enumerate() {
            // SAFETY: block points at this CPU's own 128-byte block (16 words); nothing reads it
            // before CPU_ON below.
            unsafe { block.add(i).write_volatile(*w) };
        }
        // SAFETY: cleans and invalidates the two cache lines of the block to the point of coherency,
        // so the new CPU, which reads it with caches off, sees the words just written; the dsb
        // completes the maintenance before CPU_ON hands the address over.
        unsafe {
            asm!("dc civac, {a}", "dc civac, {b}", "dsb sy", a = in(reg) block as usize, b = in(reg) block as usize + 64, options(nostack))
        };
        let entry = mm::virt_to_phys(secondary_start as unsafe extern "C" fn() as usize);
        let ctx = mm::virt_to_phys(block as usize);
        if let Err(e) = crate::power::cpu_on(mpidr(cpu), entry as u64, ctx as u64) {
            panic!("smp: cannot start CPU {cpu} (MPIDR {:#x}): {e}", mpidr(cpu));
        }
        await_online(cpu);
    }
    if n == 1 {
        crate::println!("smp: 1 CPU online (single-CPU machine)");
    } else {
        crate::println!(
            "smp: {} CPUs online (MPIDR {:x?})",
            online_count(),
            (0..n).map(mpidr).collect::<alloc::vec::Vec<_>>()
        );
    }
}

/// Waits for CPU `cpu` to mark itself online, at most two seconds of the system counter (a bound on
/// a hardware handshake, like the redistributor wake-up; nothing here sleeps).
fn await_online(cpu: usize) {
    let (start, freq): (u64, u64);
    // SAFETY: reading the counter registers has no side effects.
    unsafe {
        asm!("mrs {}, cntpct_el0", out(reg) start, options(nomem, nostack));
        asm!("mrs {}, cntfrq_el0", out(reg) freq, options(nomem, nostack));
    }
    while !is_online(cpu) {
        let now: u64;
        // SAFETY: as above.
        unsafe { asm!("mrs {}, cntpct_el0", out(reg) now, options(nomem, nostack)) };
        assert!(
            now - start < 2 * freq,
            "smp: CPU {cpu} (MPIDR {:#x}) did not come online within 2 s",
            mpidr(cpu)
        );
        core::hint::spin_loop();
    }
}

/// First Rust code of a secondary CPU (called from `secondary_start` on its boot stack, MMU on,
/// still running with the temporary identity map in TTBR0).
extern "C" fn secondary_entry(cpu: usize) -> ! {
    mmu::drop_identity();
    crate::trap::init();
    crate::irq::init_cpu(cpu);
    crate::sched::register_cpu(cpu);
    ONLINE.fetch_or(1 << cpu, Ordering::AcqRel);
    crate::irq::enable();
    // This boot context is now the CPU's idle thread; the scheduler switches away from it as soon as
    // there is work and back when there is none.
    loop {
        crate::irq::wait();
    }
}
