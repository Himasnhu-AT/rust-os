//! Per-process address spaces: a private level-1 table (TTBR0) holding only user pages (EL0
//! accessible) in the window starting at USER_BASE. The kernel is in TTBR1 and shared by all.
use super::{PAGE, frame, mmu, phys_to_virt};
use alloc::{sync::Arc, vec::Vec};
use sandbox::quota::{Charge, Meter, Refused};

/// First user virtual address (L1 index 4 = 4 GiB). Everything else in the low half is unmapped.
pub const USER_BASE: usize = 0x1_0000_0000;
/// One past the last user address (one 1 GiB L1 slot).
pub const USER_END: usize = USER_BASE + (1 << 30);

const AP_EL0_RW: u64 = 0b01 << 6;
const AP_EL0_RO: u64 = 0b11 << 6;

#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Perm {
    ReadOnly,
    ReadWrite,
    ReadExec,
}

#[derive(Debug)]
pub enum MapError {
    OutOfMemory,
    BadAddress,
    Overlap,
}

/// Physical frames shared between processes; freed when the last capability and mapping is gone.
pub struct Shm {
    pub frames: Vec<usize>,
    /// The pages are charged to the creating job until the last user lets go.
    _charge: Charge<Arc<Meter>>,
}

/// Why shared memory could not be created.
#[derive(Debug)]
pub enum ShmError {
    Quota(Refused),
    NoMemory,
}

static LIVE_SHM: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

pub fn live_shm() -> usize {
    LIVE_SHM.load(core::sync::atomic::Ordering::Relaxed)
}

impl Shm {
    /// Creates `pages` zeroed pages, charged to `meter`. Unprivileged jobs (`reserve`) can never take
    /// the last frames of the machine.
    pub fn new(pages: usize, meter: &Arc<Meter>, reserve: bool) -> Result<Shm, ShmError> {
        let charge = Charge::new(meter.clone(), pages, frame::free_count(), reserve)
            .map_err(ShmError::Quota)?;
        let mut frames = Vec::new();
        for _ in 0..pages {
            match zero_frame() {
                Some(f) => frames.push(f),
                None => {
                    for f in frames {
                        frame::free(f);
                    }
                    return Err(ShmError::NoMemory);
                }
            }
        }
        LIVE_SHM.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        Ok(Shm {
            frames,
            _charge: charge,
        })
    }
}

impl Drop for Shm {
    fn drop(&mut self) {
        LIVE_SHM.fetch_sub(1, core::sync::atomic::Ordering::Relaxed);
        for &f in &self.frames {
            frame::free(f);
        }
    }
}

/// Window of user addresses where shared memory can be mapped.
pub const SHM_BASE: usize = USER_BASE + 0x1000_0000;
pub const SHM_END: usize = USER_BASE + 0x2000_0000;

pub struct AddrSpace {
    l1: usize,
    /// Shared-memory objects mapped here; keeps the frames alive while mapped.
    pins: Vec<(usize, Arc<Shm>)>,
    /// Frames holding page tables and mapped pages; freed on drop.
    owned: Vec<usize>,
}

fn zero_frame() -> Option<usize> {
    let f = frame::alloc()?;
    // SAFETY: f is a freshly allocated frame inside RAM, mapped RW in the kernel's linear map.
    unsafe { core::ptr::write_bytes(phys_to_virt(f) as *mut u8, 0, PAGE) };
    Some(f)
}

impl AddrSpace {
    pub fn new() -> Option<AddrSpace> {
        // The kernel lives in TTBR1, so a user root starts empty: nothing of the kernel is reachable
        // through TTBR0.
        let l1 = zero_frame()?;
        Some(AddrSpace {
            l1,
            pins: Vec::new(),
            owned: alloc::vec![l1],
        })
    }

    /// Level-1 entry i of this space's root (for the boot self-test).
    pub fn l1_entry(&self, i: usize) -> u64 {
        assert!(i < 512, "level-1 index {i} out of range");
        // SAFETY: l1 is a table frame owned by this space, mapped RW in the linear map; i < 512.
        unsafe { (phys_to_virt(self.l1) as *const u64).add(i).read() }
    }

    pub fn root(&self) -> usize {
        self.l1
    }

    fn next_table(&mut self, table: usize, idx: usize, create: bool) -> Option<usize> {
        let slot = (phys_to_virt(table) as *mut u64).wrapping_add(idx);
        // SAFETY: table is a page-table frame we own, mapped RW in the linear map.
        let e = unsafe { slot.read() };
        if e & 1 != 0 {
            return Some((e & 0x0000_ffff_ffff_f000) as usize);
        }
        if !create {
            return None;
        }
        let t = zero_frame()?;
        self.owned.push(t);
        // SAFETY: slot lies inside our own table frame.
        unsafe { slot.write(t as u64 | mmu::DESC_TABLE) };
        Some(t)
    }

    /// Maps one page at va to the physical frame pa with the given user permissions.
    pub fn map_page(&mut self, va: usize, pa: usize, perm: Perm) -> Result<(), MapError> {
        if !(USER_BASE..USER_END).contains(&va) || !va.is_multiple_of(PAGE) {
            return Err(MapError::BadAddress);
        }
        let l1i = (va >> 30) & 0x1ff;
        let l2 = self
            .next_table(self.l1, l1i, true)
            .ok_or(MapError::OutOfMemory)?;
        let l3 = self
            .next_table(l2, (va >> 21) & 0x1ff, true)
            .ok_or(MapError::OutOfMemory)?;
        let slot = (phys_to_virt(l3) as *mut u64).wrapping_add((va >> 12) & 0x1ff);
        // SAFETY: slot is inside a table frame we own.
        if unsafe { slot.read() } & 1 != 0 {
            return Err(MapError::Overlap);
        }
        let attrs = match perm {
            Perm::ReadOnly => AP_EL0_RO | mmu::DESC_UXN,
            Perm::ReadWrite => AP_EL0_RW | mmu::DESC_UXN,
            Perm::ReadExec => AP_EL0_RO,
        };
        // SAFETY: as above; the kernel never executes user pages (PXN).
        unsafe { slot.write(pa as u64 | mmu::DESC_PAGE_ATTRS | mmu::DESC_PXN | attrs) };
        Ok(())
    }

    /// Allocates fresh zeroed frames for [va, va+len) and copies data into the start of the range.
    pub fn map_new(
        &mut self,
        va: usize,
        len: usize,
        perm: Perm,
        data: &[u8],
    ) -> Result<(), MapError> {
        let pages = len.div_ceil(PAGE);
        for p in 0..pages {
            let f = zero_frame().ok_or(MapError::OutOfMemory)?;
            self.owned.push(f);
            let lo = p * PAGE;
            if lo < data.len() {
                let n = (data.len() - lo).min(PAGE);
                // SAFETY: f is a private frame and n <= PAGE.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        data.as_ptr().add(lo),
                        phys_to_virt(f) as *mut u8,
                        n,
                    )
                };
            }
            self.map_page(va + lo, f, perm)?;
        }
        Ok(())
    }

    /// Frames this space owns: image, stack and page tables (what a job is charged for the process).
    pub fn owned_pages(&self) -> usize {
        self.owned.len()
    }

    /// Maps a shared-memory object at va (inside the SHM window). Fails if any page is already mapped.
    pub fn map_shm(&mut self, va: usize, shm: &Arc<Shm>, writable: bool) -> Result<(), MapError> {
        let len = shm.frames.len() * PAGE;
        if va < SHM_BASE
            || va.checked_add(len).is_none_or(|e| e > SHM_END)
            || !va.is_multiple_of(PAGE)
        {
            return Err(MapError::BadAddress);
        }
        if (0..shm.frames.len()).any(|i| self.translate(va + i * PAGE).is_some()) {
            return Err(MapError::Overlap);
        }
        let perm = if writable {
            Perm::ReadWrite
        } else {
            Perm::ReadOnly
        };
        for (i, &f) in shm.frames.iter().enumerate() {
            self.map_page(va + i * PAGE, f, perm)?;
        }
        self.pins.push((va, shm.clone()));
        Ok(())
    }

    /// Removes the shared-memory mapping that starts exactly at va; false if there is none. The
    /// pages become inaccessible at once; the frames are freed when the last capability and mapping
    /// of the object is gone.
    pub fn unmap_shm(&mut self, va: usize) -> bool {
        let Some(i) = self.pins.iter().position(|(v, _)| *v == va) else {
            return false;
        };
        let (_, shm) = self.pins.remove(i);
        for p in 0..shm.frames.len() {
            self.clear_page(va + p * PAGE);
        }
        // SAFETY: invalidates the cached translations of every CPU (inner-shareable broadcast) for the
        // address space that was just changed; barriers order the table writes before the
        // invalidation and the invalidation before any later access.
        unsafe {
            core::arch::asm!(
                "dsb ishst",
                "tlbi vmalle1is",
                "dsb ish",
                "isb",
                options(nostack)
            )
        };
        true
    }

    /// Clears the level-3 entry of a mapped page (no TLB maintenance: the caller does it).
    fn clear_page(&mut self, va: usize) {
        let mut t = self.l1;
        for shift in [30, 21] {
            let idx = (va >> shift) & 0x1ff;
            // SAFETY: t is a table frame owned by this space, idx < 512.
            let e = unsafe { (phys_to_virt(t) as *const u64).add(idx).read() };
            if e & 1 == 0 {
                return;
            }
            t = (e & 0x0000_ffff_ffff_f000) as usize;
        }
        let slot = (phys_to_virt(t) as *mut u64).wrapping_add((va >> 12) & 0x1ff);
        // SAFETY: slot is inside a level-3 table frame owned by this space.
        unsafe { slot.write(0) };
    }

    /// Physical address of a mapped user page, and whether it is writable.
    pub fn translate(&self, va: usize) -> Option<(usize, bool)> {
        if !(USER_BASE..USER_END).contains(&va) {
            return None;
        }
        let mut t = self.l1;
        for (shift, last) in [(30, false), (21, false), (12, true)] {
            let idx = (va >> shift) & 0x1ff;
            // SAFETY: t is a table frame owned by this space.
            let e = unsafe { (phys_to_virt(t) as *const u64).add(idx).read() };
            if e & 1 == 0 {
                return None;
            }
            if last {
                // user accessible only if AP[1] is set
                if e & (1 << 6) == 0 {
                    return None;
                }
                return Some((
                    (e & 0x0000_ffff_ffff_f000) as usize + (va & (PAGE - 1)),
                    e & (1 << 7) == 0,
                ));
            }
            t = (e & 0x0000_ffff_ffff_f000) as usize;
        }
        None
    }

    /// Copies len bytes from user memory; fails unless every page is mapped for EL0.
    pub fn read(&self, va: usize, len: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        let mut cur = va;
        let end = va.checked_add(len)?;
        while cur < end {
            let (pa, _) = self.translate(cur)?;
            let n = (PAGE - (cur & (PAGE - 1))).min(end - cur);
            // SAFETY: pa..pa+n is inside a mapped user frame (RAM, linear-mapped for the kernel).
            out.extend_from_slice(unsafe {
                core::slice::from_raw_parts(phys_to_virt(pa) as *const u8, n)
            });
            cur += n;
        }
        Some(out)
    }

    /// Copies bytes into user memory; fails unless every page is mapped writable for EL0.
    pub fn write(&self, va: usize, data: &[u8]) -> bool {
        let mut cur = va;
        let mut off = 0;
        while off < data.len() {
            let Some((pa, w)) = self.translate(cur) else {
                return false;
            };
            if !w {
                return false;
            }
            let n = (PAGE - (cur & (PAGE - 1))).min(data.len() - off);
            // SAFETY: pa..pa+n is inside a writable user frame.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    data.as_ptr().add(off),
                    phys_to_virt(pa) as *mut u8,
                    n,
                )
            };
            cur += n;
            off += n;
        }
        true
    }
}

impl Drop for AddrSpace {
    fn drop(&mut self) {
        for &f in &self.owned {
            frame::free(f);
        }
    }
}
