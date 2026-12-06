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
        // Sun 6 Dec 2026 14:03:09 UTC
        unix_time: 1_796_565_789,
        net: crate::Net::Up { ip: [10, 0, 2, 15] },
        ..Stats::default()
    }
}

/// Builds the demo desktop (three windows, a typed command, the pointer over a dock icon) in the
/// state `tick` leaves it at 12 min 34.25 s after boot.
pub fn demo_desk() -> Desk {
    demo_desk_at(1)
}

/// The demo desktop on a screen `scale` times denser: the same logical layout, drawn natively.
pub fn demo_desk_at(scale: i32) -> Desk {
    let mut d = Desk::new(DEMO_W, DEMO_H, scale, "0.1.0");
    let cols = d.term_cols();
    for (text, err) in [
        (
            "Ferrite OS 0.1.0 - fsh with 40 commands. Type 'help'.",
            false,
        ),
        ("alice@ferrite:~$ ls -l", false),
        (
            "drwxr-xr-x        0 docs\n-rw-r--r--       24 notes.txt\n-rw-r--r--     2048 caf\u{e9}.txt",
            false,
        ),
        ("alice@ferrite:~$ cat missing", false),
        ("cat: missing: no such file or directory", true),
        ("alice@ferrite:~$ echo \u{65e5}\u{672c} wide", false),
        ("\u{65e5}\u{672c} wide", false),
    ] {
        d.term.push_text(text, err, cols);
    }
    d.term.prompt = "alice@ferrite:~$ ".into();
    d.term.input = "uname -a".into();
    d.frames = 1_234;
    d.adopt_session_unchecked(
        "alice",
        perm::Cred::new(1000, 100, &[10]).expect("demo credential"),
    );
    d.tick(754_250, demo_stats);
    let (x, y, w, h) = d.dock_icon(1);
    d.pointer_to(x + w / 2, y + h / 2);
    d.open(Kind::Terminal);
    d
}

/// Renders the demo desktop in full.
pub fn render_demo() -> Canvas<Vec<u32>> {
    render_demo_at(1)
}

/// Renders the demo desktop in full at the given scale (a canvas `scale` times larger).
pub fn render_demo_at(scale: i32) -> Canvas<Vec<u32>> {
    let mut d = demo_desk_at(scale);
    let mut fb = Canvas::new(DEMO_W * scale, DEMO_H * scale, 0);
    d.render_full(&mut fb);
    fb
}

/// Checksum of [`render_demo`].
pub fn demo_checksum() -> u64 {
    fnv1a(&render_demo())
}

/// Checksum of the 2x render: [`render_demo_at`] with scale 2 (native 2x fonts and shapes).
pub fn demo_checksum_2x() -> u64 {
    fnv1a(&render_demo_at(2))
}

/// The expected checksum, pinned by `libs/deskui/tests/render.rs` and checked at boot by `wm-demo`.
pub const DESK_CHECKSUM: u64 = 11151975323139616209;

/// The expected 2x checksum, pinned by `libs/deskui/tests/hidpi.rs`.
pub const DESK_CHECKSUM_2X: u64 = 7825058523928899269;
