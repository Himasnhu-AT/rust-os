//! virtio-input (keyboard / tablet / mouse) over virtio-mmio, polled.
use crate::mm::frame;
use alloc::vec::Vec;
use core::sync::atomic::{Ordering, fence};

const MMIO_BASE: usize = 0x0a00_0000;
const QN: usize = 64; // QEMU virtio-input allows at most 64

#[derive(Clone, Copy)]
pub struct Event {
    pub kind: u16,
    pub code: u16,
    pub value: u32,
}

pub struct Dev {
    base: usize,
    q: usize,
    last_used: u16,
    avail_idx: u16,
}

fn rd(base: usize, off: usize) -> u32 {
    // SAFETY: virtio-mmio register inside the device-mapped window.
    unsafe { ((base + off) as *const u32).read_volatile() }
}
fn wr(base: usize, off: usize, v: u32) {
    // SAFETY: virtio-mmio register inside the device-mapped window.
    unsafe { ((base + off) as *mut u32).write_volatile(v) }
}

pub fn init() -> Vec<Dev> {
    let mut devs = Vec::new();
    for i in 0..32 {
        let base = MMIO_BASE + i * 0x200;
        if rd(base, 0) != 0x7472_6976 || rd(base, 8) != 18 {
            continue;
        }
        if let Some(d) = setup(base) {
            devs.push(d);
        }
    }
    crate::println!("input: {} virtio-input device(s)", devs.len());
    devs
}

fn setup(base: usize) -> Option<Dev> {
    let version = rd(base, 4);
    wr(base, 0x70, 0);
    wr(base, 0x70, 1 | 2); // ACKNOWLEDGE | DRIVER
    if version == 2 {
        wr(base, 0x24, 1);
        wr(base, 0x20, 1); // VIRTIO_F_VERSION_1
        wr(base, 0x70, 1 | 2 | 8);
        if rd(base, 0x70) & 8 == 0 {
            return None;
        }
    }
    let q = frame::alloc_contig(3)?; // desc+avail | used | event buffers (64-entry queue)
    let (avail, bufs) = (q + QN * 16, q + 8192);
    wr(base, 0x30, 0);
    if rd(base, 0x34) < QN as u32 {
        return None;
    }
    wr(base, 0x38, QN as u32);
    // SAFETY: q..q+12288 was just allocated for exclusive use by this queue.
    unsafe {
        for i in 0..QN {
            let d = (q + i * 16) as *mut u64;
            d.write((bufs + i * 8) as u64);
            ((d as usize + 8) as *mut u32).write(8);
            ((d as usize + 12) as *mut u16).write(2); // VRING_DESC_F_WRITE
            ((avail + 4 + i * 2) as *mut u16).write(i as u16);
        }
        ((avail + 2) as *mut u16).write(QN as u16);
    }
    if version == 1 {
        wr(base, 0x28, 4096);
        wr(base, 0x3c, 4096);
        wr(base, 0x40, (q / 4096) as u32);
        wr(base, 0x70, 1 | 2 | 4);
    } else {
        wr(base, 0x80, q as u32);
        wr(base, 0x84, 0);
        wr(base, 0x90, avail as u32);
        wr(base, 0x94, 0);
        wr(base, 0xa0, (q + 4096) as u32);
        wr(base, 0xa4, 0);
        wr(base, 0x44, 1);
        wr(base, 0x70, 1 | 2 | 8 | 4);
    }
    fence(Ordering::SeqCst);
    wr(base, 0x50, 0);
    Some(Dev {
        base,
        q,
        last_used: 0,
        avail_idx: QN as u16,
    })
}

impl Dev {
    pub fn poll(&mut self, mut f: impl FnMut(Event)) {
        let used = self.q + 4096;
        let avail = self.q + QN * 16;
        let mut requeued = false;
        loop {
            fence(Ordering::SeqCst);
            // SAFETY: reading the used ring the device writes into our queue memory.
            let idx = unsafe { ((used + 2) as *const u16).read_volatile() };
            if idx == self.last_used {
                break;
            }
            // SAFETY: indices are masked into the QN-entry rings allocated in setup().
            unsafe {
                let slot = self.last_used as usize % QN;
                let id = ((used + 4 + slot * 8) as *const u32).read_volatile() as usize % QN;
                let b = self.q + 8192 + id * 8;
                f(Event {
                    kind: (b as *const u16).read_volatile(),
                    code: ((b + 2) as *const u16).read_volatile(),
                    value: ((b + 4) as *const u32).read_volatile(),
                });
                ((avail + 4 + (self.avail_idx as usize % QN) * 2) as *mut u16)
                    .write_volatile(id as u16);
            }
            self.avail_idx = self.avail_idx.wrapping_add(1);
            self.last_used = self.last_used.wrapping_add(1);
            requeued = true;
            fence(Ordering::SeqCst);
            // SAFETY: publishes the new avail index to the device.
            unsafe { ((avail + 2) as *mut u16).write_volatile(self.avail_idx) };
        }
        if requeued {
            wr(self.base, 0x50, 0);
        }
        if rd(self.base, 0x60) != 0 {
            wr(self.base, 0x64, rd(self.base, 0x60));
        }
    }
}

/// Linux evdev key code to ASCII (US layout).
pub fn key_char(code: u16, shift: bool) -> Option<char> {
    let (n, s): (char, char) = match code {
        2..=10 => (
            ((b'1' + (code - 2) as u8) as char),
            b"!@#$%^&*(".get((code - 2) as usize).copied()? as char,
        ),
        11 => ('0', ')'),
        12 => ('-', '_'),
        13 => ('=', '+'),
        16..=25 => {
            let c = b"qwertyuiop"[(code - 16) as usize] as char;
            (c, c.to_ascii_uppercase())
        }
        30..=38 => {
            let c = b"asdfghjkl"[(code - 30) as usize] as char;
            (c, c.to_ascii_uppercase())
        }
        44..=50 => {
            let c = b"zxcvbnm"[(code - 44) as usize] as char;
            (c, c.to_ascii_uppercase())
        }
        39 => (';', ':'),
        40 => ('\'', '"'),
        51 => (',', '<'),
        52 => ('.', '>'),
        53 => ('/', '?'),
        57 => (' ', ' '),
        _ => return None,
    };
    Some(if shift { s } else { n })
}
