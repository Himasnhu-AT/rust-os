//! Identity-mapped page tables with W^X for the kernel image, then turns the MMU on.
//! 0x0000_0000..0x4000_0000 = device memory (UART, fw_cfg, virtio-mmio), RAM above = normal WB.
use super::{RAM_BASE, kstack};
use core::{arch::asm, cell::UnsafeCell};

#[repr(C, align(4096))]
struct Table(UnsafeCell<[u64; 512]>);
// SAFETY: tables are only written during single-core early init.
unsafe impl Sync for Table {}
impl Table {
    const fn new() -> Self {
        Table(UnsafeCell::new([0; 512]))
    }
    fn ptr(&self) -> *mut u64 {
        self.0.get() as *mut u64
    }
}

static L1: Table = Table::new();
static L2: Table = Table::new();
static L3: [Table; 4] = [Table::new(), Table::new(), Table::new(), Table::new()];
/// 4 KiB-page tables for the kernel stack arena (guard pages stay unmapped, see mm::kstack).
static ARENA_L3: [Table; kstack::L2_ENTRIES] = [const { Table::new() }; kstack::L2_ENTRIES];

const BLOCK: u64 = 0b01;
const TABLE: u64 = 0b11;
const ATTR_NORMAL: u64 = 1 << 2; // MAIR index 1
const AP_RO: u64 = 0b10 << 6;
const SH_INNER: u64 = 3 << 8;
const AF: u64 = 1 << 10;
const PXN: u64 = 1 << 53;
const UXN: u64 = 1 << 54;
pub(super) const DESC_TABLE: u64 = TABLE;
pub(super) const DESC_PAGE_ATTRS: u64 = TABLE | ATTR_NORMAL | SH_INNER | AF;
pub(super) const DESC_PXN: u64 = PXN;
pub(super) const DESC_UXN: u64 = UXN;

/// Physical address of the kernel's level-1 table (the TTBR0 root used by kernel threads).
pub fn kernel_root() -> usize {
    L1.ptr() as usize
}

/// Level-1 entry `i` of the kernel table; user address spaces share entries 0 and 1 (devices + RAM).
pub fn kernel_l1_entry(i: usize) -> u64 {
    // SAFETY: the table is only written during early boot; afterwards it is read-only data.
    unsafe { L1.ptr().add(i).read() }
}

/// Installs a new TTBR0 root and flushes the TLB.
pub fn switch_root(root: usize) {
    // SAFETY: root is a valid level-1 table that maps the kernel identically (so this code keeps running).
    unsafe {
        asm!(
            "msr ttbr0_el1, {r}",
            "isb",
            "tlbi vmalle1",
            "dsb nsh",
            "isb",
            r = in(reg) root as u64,
            options(nostack)
        )
    };
}

unsafe extern "C" {
    static __text_start: u8;
    static __text_end: u8;
    static __rodata_start: u8;
    static __rodata_end: u8;
    static __kernel_end: u8;
    static __boot_guard: u8;
}

/// Address of the unmapped guard page below the boot stack.
pub fn boot_guard() -> usize {
    (&raw const __boot_guard) as usize
}

/// True when a kernel (EL1) read of va translates; probes the live page tables with AT.
pub fn is_mapped(va: usize) -> bool {
    let par: u64;
    // SAFETY: AT only performs a translation and reports the result in PAR_EL1; it never faults.
    unsafe {
        asm!(
            "at s1e1r, {va}",
            "isb",
            "mrs {par}, par_el1",
            va = in(reg) va as u64,
            par = out(reg) par,
            options(nostack)
        )
    };
    par & 1 == 0 // PAR_EL1.F = 1 means the translation aborted
}

/// Address of the first read-only data page (used by the W^X fault test).
#[cfg(feature = "fault-test")]
pub fn rodata_start() -> usize {
    (&raw const __rodata_start) as usize
}

fn sym(p: *const u8) -> u64 {
    p as u64
}

#[allow(clippy::needless_range_loop)]
pub fn init() {
    let (ts, te) = (sym(&raw const __text_start), sym(&raw const __text_end));
    let (rs, re) = (sym(&raw const __rodata_start), sym(&raw const __rodata_end));
    let ke = sym(&raw const __kernel_end);
    const BASE: u64 = super::RAM_BASE as u64;
    assert!(
        ke <= BASE + 8 * 1024 * 1024,
        "kernel image larger than 8 MiB"
    );

    // SAFETY: single-core early boot, tables are private statics, MMU still off.
    unsafe {
        // 0..1GiB: device nGnRE (MAIR index 0), never executable.
        L1.ptr().write(BLOCK | AF | PXN | UXN);
        L1.ptr().add(1).write(L2.ptr() as u64 | TABLE);
        for b in 0..4 {
            L2.ptr().add(b).write(L3[b].ptr() as u64 | TABLE);
            for j in 0..512 {
                let pa = BASE + ((b * 512 + j) as u64) * 4096;
                if pa as usize == boot_guard() {
                    continue; // left invalid: a boot stack overflow faults here
                }
                let perm = if (ts..te).contains(&pa) {
                    AP_RO | UXN // kernel text: read + execute
                } else if (rs..re).contains(&pa) {
                    AP_RO | PXN | UXN // rodata: read only
                } else {
                    PXN | UXN // data/bss/stack/heap: read + write, never execute
                };
                L3[b]
                    .ptr()
                    .add(j)
                    .write(pa | TABLE | ATTR_NORMAL | SH_INNER | AF | perm);
            }
        }
        let arena_first = (kstack::ARENA_BASE - RAM_BASE) / (2 * 1024 * 1024);
        for (k, t) in ARENA_L3.iter().enumerate() {
            L2.ptr().add(arena_first + k).write(t.ptr() as u64 | TABLE);
            for j in 0..512 {
                let pa = kstack::ARENA_BASE + (k * 512 + j) * 4096;
                if kstack::is_guard(pa) {
                    continue; // left invalid: a stack overflow faults here
                }
                t.ptr()
                    .add(j)
                    .write(pa as u64 | TABLE | ATTR_NORMAL | SH_INNER | AF | PXN | UXN);
            }
        }
        for i in 4..512 {
            if kstack::in_arena_window(RAM_BASE + i * 2 * 1024 * 1024) {
                continue;
            }
            let pa = BASE + (i as u64) * 2 * 1024 * 1024;
            L2.ptr()
                .add(i)
                .write(pa | BLOCK | ATTR_NORMAL | SH_INNER | AF | PXN | UXN);
        }

        let mair: u64 = 0x04 | (0xff << 8); // idx0 Device-nGnRE, idx1 Normal WB
        let mmfr0: u64;
        asm!("mrs {}, id_aa64mmfr0_el1", out(reg) mmfr0, options(nomem, nostack));
        let tcr: u64 = 25 | (1 << 8) | (1 << 10) | (3 << 12) | (1 << 23) | ((mmfr0 & 0xf) << 32);
        asm!(
            "msr mair_el1, {mair}",
            "msr tcr_el1, {tcr}",
            "msr ttbr0_el1, {ttbr}",
            "isb",
            "tlbi vmalle1",
            "dsb nsh",
            "isb",
            "mrs {t}, sctlr_el1",
            "orr {t}, {t}, #(1 << 0)",  // M: MMU
            "orr {t}, {t}, #(1 << 2)",  // C: data cache
            "orr {t}, {t}, #(1 << 12)", // I: instruction cache
            "orr {t}, {t}, #(1 << 19)", // WXN: writable implies never-executable
            "bic {t}, {t}, #(1 << 1)",  // A: no alignment trap
            "msr sctlr_el1, {t}",
            "isb",
            mair = in(reg) mair, tcr = in(reg) tcr, ttbr = in(reg) L1.ptr() as u64,
            t = out(reg) _,
            options(nostack)
        );
    }
}
