//! A fixed desktop rendered into memory and reduced to a checksum. The host tests and the boot-tested
//! EL0 program `wm-demo` run exactly this code and compare against the same constant, so the
//! desktop's pixels are pinned on the host and on aarch64 (all drawing is integer arithmetic).
use crate::desk::{Desk, Kind, Stats};
use alloc::vec::Vec;
use gfx::Canvas;

pub const DEMO_W: i32 = 1152;
pub const DEMO_H: i32 = 720;

/// FNV-1a over the little-endian bytes of every pixel.
pub fn fnv1a(fb: &Canvas<Vec<u32>>) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for p in &fb.px {
        for b in p.to_le_bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

pub use crate::paint::{monitor_bars, monitor_rows};

/// Number of About rows and the content height (below the title bar) their text needs in a window
/// `win_w` wide, including the title bar: what `Desk` sizes the About window to.
pub fn about_layout(f: &gfx::Fonts, scale: i32, win_w: i32) -> (usize, i32) {
    crate::paint::about_rows_and_height(f, scale, win_w)
}

/// The fixed statistics shown by the demo's System Monitor.
pub fn demo_stats() -> Stats {
    Stats {
        uptime_s: 754,
        frames_used: 11_800,
        frames_total: 131_072,
        heap_used_kib: 1_340,
        heap_total_kib: 8_192,
        tasks: 7,
        ..Stats::default()
    }
}

/// Builds the demo desktop (three windows, a typed command, the pointer over a dock icon) in the
/// state `tick` leaves it at 12 min 34.25 s after boot.
pub fn demo_desk() -> Desk {
    let mut d = Desk::new(DEMO_W, DEMO_H, 1, "0.1.0");
    let cols = d.term_cols();
    for (text, err) in [
        (
            "Ferrite OS 0.1.0 - fsh with 40 commands. Type 'help'.",
            false,
        ),
        ("user@ferrite:/home/user$ ls -l", false),
        (
            "drwxr-xr-x        0 docs\n-rw-r--r--       24 notes.txt\n-rw-r--r--     2048 caf\u{e9}.txt",
            false,
        ),
        ("user@ferrite:/home/user$ cat missing", false),
        ("cat: missing: no such file or directory", true),
        ("user@ferrite:/home/user$ echo \u{65e5}\u{672c} wide", false),
        ("\u{65e5}\u{672c} wide", false),
    ] {
        d.term.push_text(text, err, cols);
    }
    d.term.prompt = "user@ferrite:/home/user$ ".into();
    d.term.input = "uname -a".into();
    d.frames = 1_234;
    d.tick(754_250, demo_stats);
    let (x, y, w, h) = d.dock_icon(1);
    d.pointer_to(x + w / 2, y + h / 2);
    d.open(Kind::Terminal);
    d
}

/// Renders the demo desktop in full.
pub fn render_demo() -> Canvas<Vec<u32>> {
    let mut d = demo_desk();
    let mut fb = Canvas::new(DEMO_W, DEMO_H, 0);
    d.render_full(&mut fb);
    fb
}

/// Checksum of [`render_demo`].
pub fn demo_checksum() -> u64 {
    fnv1a(&render_demo())
}

/// The expected checksum, pinned by `libs/deskui/tests/render.rs` and checked at boot by `wm-demo`.
pub const DESK_CHECKSUM: u64 = 12699787732881517089;
