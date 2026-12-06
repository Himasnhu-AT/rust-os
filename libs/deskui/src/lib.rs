//! The Ferrite desktop shell as a library: window manager state, layout, theme, damage tracking and
//! painting for the top bar, windows, dock and pointer, plus the Terminal / System Monitor / About
//! window contents. Pure code with no hardware access: the kernel feeds it input events, the time
//! and system statistics, and presents the rectangles it repainted. Because it is deterministic
//! integer code it is unit-tested on the host and its rendering is pinned by a checksum that the
//! boot test also checks on aarch64 (`scene`).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod desk;
pub mod gx;
mod icons;
mod paint;
pub mod scene;
pub mod term;
pub mod theme;

pub use desk::{Desk, Kind, Stats, Win, fmt_mib, fmt_uptime};
pub use term::TermBuf;
pub use wm::Rect;
