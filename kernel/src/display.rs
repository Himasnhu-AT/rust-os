//! Display abstraction: virtio-gpu (resizable, preferred) or ramfb (fixed size fallback).
//! The UI renders at a logical size and is pixel-doubled on large screens (scale 2).
use crate::{fwcfg, gfx::Canvas, gpu::Gpu, mm::frame};

pub const MAX_W: u32 = 3840;
pub const MAX_H: u32 = 2160;
pub const MIN_W: u32 = 640;
pub const MIN_H: u32 = 400;

enum Backend {
    Gpu(Gpu),
    Ramfb,
}

pub struct Display {
    backend: Backend,
    fb: *mut u32,
    /// Physical address of the framebuffer (what the devices scan out from).
    fb_pa: usize,
    pub w: u32, // physical size
    pub h: u32,
    pub scale: u32,
}

/// Integer UI scale for a physical size (2x on 4K/Retina-sized screens).
pub fn scale_for(w: u32, h: u32) -> u32 {
    if w >= 2560 && h >= 1400 { 2 } else { 1 }
}

impl Display {
    pub fn init() -> Option<Display> {
        let frames = (MAX_W as usize * MAX_H as usize * 4).div_ceil(4096);
        let backing = frame::alloc_contig(frames)?;
        let fb = crate::mm::phys_to_virt(backing) as *mut u32;
        if let Some(mut g) = Gpu::init() {
            let (w, h) = g.display_size().unwrap_or_else(|| {
                // the host has no enabled scanout yet (e.g. window not shown); we pick the mode ourselves
                crate::println!(
                    "display: host reported no usable size, creating a 1280x800 scanout"
                );
                (1280, 800)
            });
            let (w, h) = (w.clamp(MIN_W, MAX_W), h.clamp(MIN_H, MAX_H));
            let scale = scale_for(w, h);
            let (w, h) = (w / scale * scale, h / scale * scale);
            if g.set_mode(w, h, backing) {
                crate::println!(
                    "display: virtio-gpu {w}x{h} (ui scale {scale}x, follows host window)"
                );
                return Some(Display {
                    backend: Backend::Gpu(g),
                    fb,
                    fb_pa: backing,
                    w,
                    h,
                    scale,
                });
            }
        }
        if fwcfg::ramfb_init(backing as u64, 1280, 800) {
            crate::println!("display: ramfb 1280x800 (fixed size)");
            return Some(Display {
                backend: Backend::Ramfb,
                fb,
                fb_pa: backing,
                w: 1280,
                h: 800,
                scale: 1,
            });
        }
        None
    }

    pub fn logical(&self) -> (i32, i32) {
        ((self.w / self.scale) as i32, (self.h / self.scale) as i32)
    }

    /// Returns the new logical size if the host changed the display size.
    pub fn poll_resize(&mut self) -> Option<(i32, i32)> {
        let Backend::Gpu(g) = &mut self.backend else {
            return None;
        };
        if !g.take_display_event() {
            return None;
        }
        let (w, h) = g.display_size()?;
        let (w, h) = (w.clamp(MIN_W, MAX_W), h.clamp(MIN_H, MAX_H));
        let scale = scale_for(w, h);
        let (w, h) = (w / scale * scale, h / scale * scale);
        if (w, h) == (self.w, self.h) {
            return None;
        }
        if !g.set_mode(w, h, self.fb_pa) {
            return None;
        }
        crate::println!("display: resized to {w}x{h} (ui scale {scale}x)");
        (self.w, self.h, self.scale) = (w, h, scale);
        Some(self.logical())
    }

    /// Copies the canvas to the framebuffer (pixel-doubling when scale is 2) and flushes it.
    pub fn present(&mut self, c: &Canvas) {
        let (pw, lw) = (self.w as usize, c.w as usize);
        // SAFETY: fb has MAX_W*MAX_H pixels; c.w*c.h*scale^2 never exceeds the physical size w*h.
        unsafe {
            if self.scale == 1 {
                core::ptr::copy_nonoverlapping(c.px.as_ptr(), self.fb, lw * c.h as usize);
            } else {
                for y in 0..c.h as usize {
                    let row = self.fb.add(y * 2 * pw);
                    for x in 0..lw {
                        let p = c.px[y * lw + x];
                        row.add(x * 2).write(p);
                        row.add(x * 2 + 1).write(p);
                    }
                    core::ptr::copy_nonoverlapping(row, row.add(pw), pw);
                }
            }
        }
        if let Backend::Gpu(g) = &mut self.backend {
            g.flush(self.w, self.h);
        }
    }
}
