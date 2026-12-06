//! Minimal virtio-mmio transport (legacy v1 and modern v2), polled, shared by all virtio drivers.
use alloc::vec::Vec;
use core::sync::atomic::{Ordering, fence};

pub const MMIO_BASE: usize = crate::mm::mmio(0x0a00_0000);
pub const SLOTS: usize = 32;
pub const STRIDE: usize = 0x200;

pub fn rd(base: usize, off: usize) -> u32 {
    // SAFETY: virtio-mmio register inside the device-mapped window (physical 0x0a00_0000..0x0a00_4000).
    unsafe { ((base + off) as *const u32).read_volatile() }
}
pub fn wr(base: usize, off: usize, v: u32) {
    // SAFETY: virtio-mmio register inside the device-mapped window.
    unsafe { ((base + off) as *mut u32).write_volatile(v) }
}

/// Returns the base addresses of every virtio-mmio device with this device id.
pub fn find(device_id: u32) -> Vec<usize> {
    (0..SLOTS)
        .map(|i| MMIO_BASE + i * STRIDE)
        .filter(|&b| rd(b, 0) == 0x7472_6976 && rd(b, 8) == device_id)
        .collect()
}

#[derive(Clone, Copy)]
pub struct Transport {
    pub base: usize,
    pub version: u32,
}

impl Transport {
    /// Reset + feature negotiation (we accept no optional features except VERSION_1).
    pub fn begin(base: usize) -> Option<Self> {
        Self::begin_with(base, 0).map(|(t, _, _)| t)
    }

    /// Like `begin`, but also accepts the device-specific feature bits (0..32) in `want` that the
    /// device offers. Returns the transport, the offered low feature word and the accepted one.
    pub fn begin_with(base: usize, want: u32) -> Option<(Self, u32, u32)> {
        let version = rd(base, 4);
        wr(base, 0x70, 0);
        wr(base, 0x70, 1 | 2); // ACKNOWLEDGE | DRIVER
        let (offered, accepted);
        if version == 2 {
            wr(base, 0x14, 0);
            offered = rd(base, 0x10);
            accepted = offered & want;
            wr(base, 0x24, 1);
            wr(base, 0x20, 1); // VIRTIO_F_VERSION_1
            wr(base, 0x24, 0);
            wr(base, 0x20, accepted);
            wr(base, 0x70, 1 | 2 | 8); // FEATURES_OK
            if rd(base, 0x70) & 8 == 0 {
                return None;
            }
        } else {
            // legacy: a single 32-bit feature word, no FEATURES_OK handshake
            offered = rd(base, 0x10);
            accepted = offered & want;
            if want != 0 {
                wr(base, 0x20, accepted);
            }
        }
        Some((Transport { base, version }, offered, accepted))
    }

    /// Queue memory layout: descriptors at ring, avail ring right after, used ring at ring + 4096.
    /// `ring` is the queue memory's physical (device-visible) address.
    pub fn setup_queue(&self, idx: u32, n: usize, ring: usize) -> bool {
        let b = self.base;
        wr(b, 0x30, idx);
        if rd(b, 0x34) < n as u32 {
            return false;
        }
        wr(b, 0x38, n as u32);
        let avail = ring + n * 16;
        if self.version == 1 {
            wr(b, 0x28, 4096);
            wr(b, 0x3c, 4096);
            wr(b, 0x40, (ring / 4096) as u32);
        } else {
            wr(b, 0x80, ring as u32);
            wr(b, 0x84, 0);
            wr(b, 0x90, avail as u32);
            wr(b, 0x94, 0);
            wr(b, 0xa0, (ring + 4096) as u32);
            wr(b, 0xa4, 0);
            wr(b, 0x44, 1);
        }
        true
    }

    pub fn driver_ok(&self) {
        let s = if self.version == 2 {
            1 | 2 | 8 | 4
        } else {
            1 | 2 | 4
        };
        fence(Ordering::SeqCst);
        wr(self.base, 0x70, s);
    }

    pub fn notify(&self, queue: u32) {
        fence(Ordering::SeqCst);
        wr(self.base, 0x50, queue);
    }

    pub fn ack_interrupts(&self) {
        let s = rd(self.base, 0x60);
        if s != 0 {
            wr(self.base, 0x64, s);
        }
    }
}
