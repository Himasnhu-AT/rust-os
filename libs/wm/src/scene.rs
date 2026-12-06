//! A fixed compositor scene rendered into an in-memory framebuffer and reduced to a checksum.
//! The host tests and the boot-tested EL0 program `wm-demo` run exactly this code and compare against
//! the same constant, so the compositor's pixels are pinned both on the host and on aarch64.

use crate::Compositor;
use crate::proto::{Reply, Request};
use gfx::{Canvas, rgb};

/// FNV-1a over the little-endian bytes of every framebuffer pixel.
pub fn fnv1a(fb: &Canvas<alloc::vec::Vec<u32>>) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for p in &fb.px {
        for b in p.to_le_bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

/// Builds the scene (two windows, one focused and drawn into, cursor over the second) and renders it.
/// Returns the framebuffer, or a description of the step that failed.
pub fn render_demo() -> Result<Canvas<alloc::vec::Vec<u32>>, &'static str> {
    let mut c = Compositor::new(128, 96).map_err(|_| "screen")?;
    let a = c.create(1, 60, 40, "files").map_err(|_| "create a")?;
    let b = c.create(2, 50, 30, "term").map_err(|_| "create b")?;
    {
        let s = c.surface_mut(1, a).map_err(|_| "surface a")?;
        s.rect(0, 0, 60, 40, rgb(0xe0, 0xe0, 0xe0));
    }
    {
        let s = c.surface_mut(2, b).map_err(|_| "surface b")?;
        s.rect(0, 0, 50, 30, rgb(0x10, 0x10, 0x10));
        s.text(2, 2, "ok", rgb(0, 0xff, 0), 1);
    }
    for (client, id, w, h) in [(1, a, 60, 40), (2, b, 50, 30)] {
        match c.handle(
            client,
            &Request::Damage {
                id,
                x: 0,
                y: 0,
                w,
                h,
            },
        ) {
            Ok(Reply::Ok) => {}
            _ => return Err("damage"),
        }
    }
    c.pointer(70, 50, 0);
    let mut fb = Canvas::new(128, 96, 0);
    c.render(&mut fb).map_err(|_| "render")?;
    Ok(fb)
}

/// Checksum of [`render_demo`], or 0 if building the scene failed (0 never equals [`DEMO_CHECKSUM`]).
pub fn demo_checksum() -> u64 {
    render_demo().map_or(0, |fb| fnv1a(&fb))
}

/// The expected checksum, pinned by `libs/wm/tests/comp.rs` and checked at boot by `wm-demo`.
pub const DEMO_CHECKSUM: u64 = 6735513625086745327;
