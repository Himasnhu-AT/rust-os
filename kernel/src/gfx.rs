//! Software 2D renderer: the drawing code lives in the host-tested `gfx` crate; the kernel's
//! canvas is that crate's `Canvas` backed by a heap `Vec` that `display` copies to the framebuffer.
use alloc::vec::Vec;

pub type Canvas = ::gfx::Canvas<Vec<u32>>;
