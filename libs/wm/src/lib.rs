//! Window manager core for Ferrite OS: the window protocol (strict wire codec), overflow-safe
//! geometry and damage regions, and the compositor state machine (z-order, focus, input routing,
//! repainting through `gfx`). Pure logic with no hardware access, so it is tested on the host; a
//! compositor server only moves messages and owns the framebuffer.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod comp;
pub mod geom;
pub mod proto;
pub mod scene;

pub use comp::{ClientId, Compositor, Part, WindowId, WindowInfo};
pub use geom::{Rect, Region};
