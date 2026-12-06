//! Per-process address spaces: a private level-1 table that shares the kernel mappings (EL1-only)
//! and adds user pages (EL0 accessible) in the window starting at USER_BASE.
use super::{PAGE, frame, mmu};
use alloc::vec::Vec;

/// First user virtual address (L1 index 4 = 4 GiB). Everything below is kernel-only.
pub const USER_BASE: usize = 0x1_0000_0000;
/// One past the last user address (one 1 GiB L1 slot).
pub const USER_END: usize = USER_BASE + (1 << 30);

const AP_EL0_RW: u64 = 0b01 << 6;
const AP_EL0_RO: u64 = 0b11 << 6;

#[allow(dead_code, clippy::enum_variant_names)] // ReadOnly/write are used by the ELF loader next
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

pub struct AddrSpace {
    l1: usize,
    /// Frames holding page tables and mapped pages; freed on drop.
    owned: Vec<usize>,
}

fn zero_frame() -> Option<usize> {
    let f = frame::alloc()?;
    // SAFETY: f is a freshly allocated frame inside identity-mapped RAM.
    unsafe { core::ptr::write_bytes(f as *mut u8, 0, PAGE) };
    Some(f)
}

impl AddrSpace {
    pub fn new() -> Option<AddrSpace> {
        let l1 = zero_frame()?;
        for i in 0..2 {
            // SAFETY: l1 is a private zeroed frame; entries 0/1 are the shared kernel mappings.
            unsafe { (l1 as *mut u64).add(i).write(mmu::kernel_l1_entry(i)) };
        }
        Some(AddrSpace {
            l1,
            owned: alloc::vec![l1],
        })
    }

    pub fn root(&self) -> usize {
        self.l1
    }

    fn next_table(&mut self, table: usize, idx: usize, create: bool) -> Option<usize> {
        let slot = (table as *mut u64).wrapping_add(idx);
        // SAFETY: table is a page-table frame we own (or the shared kernel one, read only here).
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
        let slot = (l3 as *mut u64).wrapping_add((va >> 12) & 0x1ff);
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
                unsafe { core::ptr::copy_nonoverlapping(data.as_ptr().add(lo), f as *mut u8, n) };
            }
            self.map_page(va + lo, f, perm)?;
        }
        Ok(())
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
            let e = unsafe { (t as *const u64).add(idx).read() };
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
            // SAFETY: pa..pa+n is inside a mapped user frame (identity-mapped for the kernel).
            out.extend_from_slice(unsafe { core::slice::from_raw_parts(pa as *const u8, n) });
            cur += n;
        }
        Some(out)
    }

    /// Copies bytes into user memory; fails unless every page is mapped writable for EL0.
    #[allow(dead_code)]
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
            unsafe { core::ptr::copy_nonoverlapping(data.as_ptr().add(off), pa as *mut u8, n) };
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
