use deskui::theme::*;
use deskui::{Desk, Kind, Stats, TermBuf, fmt_mib, fmt_uptime};
use gfx::Canvas;

const VER: &str = "0.0.0-test";

fn stats(n: u64) -> Stats {
    Stats {
        uptime_s: n,
        frames_used: 1000 + n as usize,
        frames_total: 131_072,
        heap_used_kib: 900 + n as usize,
        heap_total_kib: 8192,
        tasks: 5,
        ..Stats::default()
    }
}

fn new_desk(w: i32, h: i32) -> (Desk, Canvas<Vec<u32>>) {
    let mut d = Desk::new(w, h, 1, VER);
    d.tick(1000, || stats(1));
    let mut c = Canvas::new(w, h, 0);
    d.render(&mut c);
    (d, c)
}

/// Renders the pending damage, then a full reference, and requires identical pixels.
fn check(d: &mut Desk, inc: &mut Canvas<Vec<u32>>, what: &str) -> u64 {
    let rects = d.render(inc);
    let area: u64 = rects.iter().map(|r| r.w as u64 * r.h as u64).sum();
    let mut full = Canvas::new(inc.w, inc.h, 0);
    d.render_full(&mut full);
    if let Some(i) = (0..inc.px.len()).find(|&i| inc.px[i] != full.px[i]) {
        panic!(
            "{what}: partial repaint differs from full repaint at ({}, {}): {:08x} vs {:08x}",
            i % inc.w as usize,
            i / inc.w as usize,
            inc.px[i],
            full.px[i]
        );
    }
    area
}

fn win(d: &Desk, k: Kind) -> deskui::Win {
    d.windows().iter().find(|w| w.kind == k).unwrap().clone()
}

#[test]
fn partial_repaint_equals_full_repaint() {
    let (mut d, mut c) = new_desk(1152, 720);
    check(&mut d, &mut c, "initial");
    // pointer sweeps across windows, dock and the bar
    for (i, (x, y)) in [
        (10, 10),
        (300, 200),
        (900, 100),
        (560, 690),
        (100, 700),
        (1100, 300),
    ]
    .into_iter()
    .enumerate()
    {
        d.pointer_to(x, y);
        check(&mut d, &mut c, &format!("pointer {i}"));
    }
    // drag the Terminal by its title bar, then raise About by clicking it, drag that over the Terminal
    let t = win(&d, Kind::Terminal);
    d.pointer_to(t.x + 200, t.y + 10);
    d.button(true);
    check(&mut d, &mut c, "grab terminal");
    for k in 1..=6 {
        d.pointer_to(t.x + 200 + 40 * k, t.y + 10 + 25 * k);
        check(&mut d, &mut c, &format!("drag {k}"));
    }
    d.button(false);
    check(&mut d, &mut c, "drop");
    let a = win(&d, Kind::About);
    d.pointer_to(a.x + 150, a.y + 12);
    d.button(true);
    check(&mut d, &mut c, "raise about");
    d.pointer_to(a.x - 300, a.y + 80);
    check(&mut d, &mut c, "drag about");
    d.button(false);
    // resize by the grip
    let t = win(&d, Kind::Terminal);
    d.pointer_to(t.x + t.w - 6, t.y + t.h - 6);
    d.button(true);
    d.pointer_to(t.x + t.w + 60, t.y + t.h + 30);
    check(&mut d, &mut c, "resize");
    d.pointer_to(t.x + t.w - 100, t.y + t.h - 80);
    check(&mut d, &mut c, "shrink");
    d.button(false);
    check(&mut d, &mut c, "release");
    // maximise and restore with the green button
    let t = win(&d, Kind::Terminal);
    d.pointer_to(Desk::max_button(&t).0, Desk::max_button(&t).1);
    d.button(true);
    d.button(false);
    check(&mut d, &mut c, "maximise");
    assert!(win(&d, Kind::Terminal).is_maximized());
    let t = win(&d, Kind::Terminal);
    d.pointer_to(Desk::max_button(&t).0, Desk::max_button(&t).1);
    d.button(true);
    d.button(false);
    check(&mut d, &mut c, "restore");
    // clock, caret, stats
    for ms in [1500, 2000, 2400, 3000, 61_000] {
        d.tick(ms, || stats(ms / 1000));
        check(&mut d, &mut c, &format!("tick {ms}"));
    }
    // typed text and scrollback in the terminal
    d.term
        .push_text("hello\nworld \u{65e5}", false, d.term_cols());
    d.term.input = "ls -l".into();
    d.damage_kind(Kind::Terminal);
    check(&mut d, &mut c, "terminal text");
    // dock: open a closed window, hover, close one
    d.pointer_to(10, 10);
    d.button(true);
    d.button(false);
    let t = win(&d, Kind::Terminal);
    d.pointer_to(Desk::close_button(&t).0, Desk::close_button(&t).1);
    d.button(true);
    d.button(false);
    check(&mut d, &mut c, "close");
    assert!(d.windows().iter().all(|w| w.kind != Kind::Terminal));
    let (ix, iy, iw, ih) = d.dock_icon(0);
    d.pointer_to(ix + iw / 2, iy + ih / 2);
    check(&mut d, &mut c, "hover dock");
    d.button(true);
    d.button(false);
    check(&mut d, &mut c, "reopen terminal");
    assert!(d.windows().iter().any(|w| w.kind == Kind::Terminal));
    // the host window changes size
    d.resize(900, 600, 1);
    let mut c2 = Canvas::new(900, 600, 0);
    check(&mut d, &mut c2, "resize screen");
    d.resize(1280, 800, 1);
    let mut c3 = Canvas::new(1280, 800, 0);
    check(&mut d, &mut c3, "grow screen");
}

#[test]
fn pointer_moves_repaint_only_the_pointer() {
    let (mut d, mut c) = new_desk(1152, 720);
    d.pointer_to(300, 300);
    d.render(&mut c);
    d.pointer_to(310, 304);
    let area = check(&mut d, &mut c, "small move");
    assert!(
        area <= 2 * 24 * 32,
        "repainted {area} px for a pointer move"
    );
    // far jump: two separate rectangles, still nothing like the screen
    d.pointer_to(900, 500);
    let area = check(&mut d, &mut c, "jump");
    assert!(area <= 2 * 24 * 32, "repainted {area} px");
    // no movement: nothing at all
    d.pointer_to(900, 500);
    assert!(!d.has_damage());
    assert!(d.render(&mut c).is_empty());
}

#[test]
fn timers_repaint_only_what_changed() {
    let (mut d, mut c) = new_desk(1152, 720);
    // same second, same blink phase: nothing
    d.tick(1100, || panic!("statistics are only read once a second"));
    assert!(!d.has_damage());
    // the caret blinks: a single line of the terminal
    d.tick(1500, || panic!("no new second"));
    let area = check(&mut d, &mut c, "blink");
    let t = win(&d, Kind::Terminal);
    assert!(
        area > 0 && area <= (t.w as u64) * TERM_ROW as u64,
        "caret repaint {area}"
    );
    // a new second: clock and monitor, not the terminal
    d.tick(2000, || stats(2));
    let area = check(&mut d, &mut c, "second");
    assert!(area < (1152 * 720) / 4, "{area}");
    assert_eq!(d.stats().uptime_s, 2);
    // identical statistics (the frame counter aside) do not damage the monitor again
    d.tick(2400, || panic!("no new second"));
    assert!(!d.has_damage());
    d.tick(3000, || stats(2));
    let m = win(&d, Kind::Monitor);
    let area = check(&mut d, &mut c, "third second");
    let limit = 320 * TOP_BAR as u64
        + (m.w as u64 + 2 * SHADOW_MARGIN as u64) * (m.h as u64 + 2 * SHADOW_MARGIN as u64);
    assert!(area <= limit, "repaint {area} > {limit}");
}

#[test]
fn focus_is_visibly_different() {
    let (mut d, mut c) = new_desk(1152, 720);
    let t = win(&d, Kind::Terminal);
    let m = win(&d, Kind::Monitor);
    assert_eq!(d.top_kind(), Some(Kind::Terminal));
    let px = |c: &Canvas<Vec<u32>>, (x, y): (i32, i32)| c.get(x, y).unwrap();
    assert_eq!(px(&c, Desk::close_button(&t)), BTN_CLOSE);
    assert_eq!(px(&c, Desk::close_button(&m)), BTN_OFF);
    assert_eq!(c.get(t.x + 100, t.y + 4), Some(TITLE_ON));
    assert_eq!(c.get(m.x + 100, m.y + 4), Some(TITLE_OFF));
    // clicking the monitor swaps them
    d.pointer_to(m.x + 200, m.y + 12);
    d.button(true);
    d.button(false);
    d.render(&mut c);
    assert_eq!(d.top_kind(), Some(Kind::Monitor));
    assert_eq!(px(&c, Desk::close_button(&m)), BTN_CLOSE);
    assert_eq!(px(&c, Desk::close_button(&t)), BTN_OFF);
}

fn overlaps(a: &deskui::Win, b: &deskui::Win) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[test]
fn initial_layout_fits_the_screen_and_the_windows_do_not_overlap() {
    for (w, h) in [
        (1152, 720),
        (1280, 800),
        (1440, 900),
        (1920, 1080),
        (2560, 1440),
    ] {
        let d = Desk::new(w, h, 1, VER);
        let ws = d.windows();
        assert_eq!(ws.len(), 3);
        for (i, a) in ws.iter().enumerate() {
            assert!(
                a.x >= 0 && a.y >= TOP_BAR && a.x + a.w <= w && a.y + a.h <= h - DOCK_AREA + 16,
                "{w}x{h} {:?} {a:?}",
                a.kind
            );
            for b in &ws[i + 1..] {
                assert!(
                    !overlaps(a, b),
                    "{w}x{h}: {:?} overlaps {:?}",
                    a.kind,
                    b.kind
                );
            }
        }
        assert_eq!(d.top_kind(), Some(Kind::Terminal));
    }
}

#[test]
fn small_screens_keep_every_window_on_screen() {
    for (w, h) in [(640, 400), (800, 500), (1024, 640)] {
        let d = Desk::new(w, h, 1, VER);
        for a in d.windows() {
            assert!(
                a.x >= 0 && a.y >= TOP_BAR && a.x + a.w <= w && a.y + a.h <= h,
                "{w}x{h} {:?} {a:?}",
                a.kind
            );
        }
    }
}

#[test]
fn about_window_is_tall_enough_for_all_its_text() {
    let d = Desk::new(1280, 800, 1, VER);
    let a = win(&d, Kind::About);
    let (rows, need) = deskui::scene::about_layout(d.fonts(), 1, a.w);
    assert!(rows >= 4);
    assert!(a.h >= need, "window {} px high, text needs {need}", a.h);
    // and the window is not absurdly taller than its text
    assert!(a.h <= need + 8);
}

#[test]
fn monitor_rows_all_have_values() {
    let s = deskui::scene::demo_stats();
    for (label, value) in deskui::scene::monitor_rows(&s) {
        assert!(
            !label.is_empty() && !value.is_empty(),
            "{label:?} {value:?}"
        );
    }
    let bars = deskui::scene::monitor_bars(&s);
    assert_eq!(bars[0].1, "46.0 MiB of 512.0 MiB");
    assert_eq!(bars[1].1, "1.3 MiB of 8.0 MiB");
    assert!((0..=1000).contains(&bars[0].2) && bars[0].2 > 0);
    // all-zero statistics (nothing gathered yet) neither divide by zero nor leave blanks
    let z = Stats::default();
    for (_, value) in deskui::scene::monitor_rows(&z) {
        assert!(!value.is_empty());
    }
    for (_, value, frac) in deskui::scene::monitor_bars(&z) {
        assert!(!value.is_empty() && frac == 0);
    }
    // used > total is capped
    let over = Stats {
        frames_used: 10,
        frames_total: 5,
        ..Stats::default()
    };
    assert_eq!(deskui::scene::monitor_bars(&over)[0].2, 1000);
}

#[test]
fn number_formatting() {
    assert_eq!(fmt_uptime(0), "00:00:00");
    assert_eq!(fmt_uptime(3661), "01:01:01");
    assert_eq!(fmt_uptime(100 * 3600 + 59), "100:00:59");
    assert_eq!(fmt_mib(0), "0 KiB");
    assert_eq!(fmt_mib(1023), "1023 KiB");
    assert_eq!(fmt_mib(1024), "1.0 MiB");
    assert_eq!(fmt_mib(1536), "1.5 MiB");
    assert!(fmt_mib(usize::MAX / 2).contains("MiB"));
}

#[test]
fn terminal_buffer_wraps_and_caps() {
    let mut t = TermBuf::new();
    t.push_text("abcdefghij", false, 4);
    assert_eq!(
        t.lines.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(),
        ["abcd", "efgh", "ij"]
    );
    t.push_text("", true, 4);
    assert_eq!(t.lines.last().unwrap(), &(String::new(), true));
    t.push_text("a\tb\r\nc", false, 40);
    assert_eq!(t.lines[t.lines.len() - 2].0, "a    b");
    assert_eq!(t.lines[t.lines.len() - 1].0, "c");
    // a zero width cannot hang or panic
    t.push_text("xyz", false, 0);
    assert_eq!(
        &t.lines[t.lines.len() - 3..]
            .iter()
            .map(|l| l.0.as_str())
            .collect::<Vec<_>>()[..],
        ["x", "y", "z"]
    );
    // multi-byte characters count as one column
    let mut u = TermBuf::new();
    u.push_text("\u{e9}\u{e9}\u{e9}", false, 2);
    assert_eq!(u.lines.len(), 2);
    for i in 0..1500 {
        u.push_text(&format!("line {i}"), false, 80);
    }
    assert_eq!(u.lines.len(), 1000);
    assert_eq!(u.lines.last().unwrap().0, "line 1499");
    u.clear();
    assert!(u.lines.is_empty());
}

#[test]
fn windows_stay_reachable() {
    let (mut d, mut c) = new_desk(1152, 720);
    let t = win(&d, Kind::Terminal);
    d.pointer_to(t.x + 200, t.y + 10);
    d.button(true);
    // far outside the screen to every side
    for (x, y) in [(-5000, -5000), (9000, 9000), (0, 719), (1151, 0)] {
        d.pointer_to(x, y);
        let w = win(&d, Kind::Terminal);
        assert!(w.y >= TOP_BAR, "title bar under the top bar: {w:?}");
        d.render(&mut c);
    }
    d.button(false);
    // the pointer itself is clamped to the screen
    assert_eq!(d.pointer(), (1151, 0));
    d.pointer_by(i32::MAX, i32::MAX);
    assert_eq!(d.pointer(), (1151, 719));
    d.pointer_by(i32::MIN, i32::MIN);
    assert_eq!(d.pointer(), (0, 0));
}

#[test]
fn windows_keep_a_minimum_size() {
    let (mut d, _c) = new_desk(1152, 720);
    let t = win(&d, Kind::Terminal);
    d.pointer_to(t.x + t.w - 5, t.y + t.h - 5);
    d.button(true);
    d.pointer_to(t.x, t.y);
    let w = win(&d, Kind::Terminal);
    assert!(w.w >= MIN_WIN_W && w.h >= MIN_WIN_H, "{w:?}");
    d.button(false);
}

#[test]
fn terminal_grid_follows_the_window() {
    let (d, _c) = new_desk(1152, 720);
    let t = win(&d, Kind::Terminal);
    let (_, _, cols, rows) = d.term_grid();
    assert_eq!(cols as i32, (t.w - 2 * PAD) / 8);
    assert_eq!(rows as i32, (t.h - TITLE_H - 24) / TERM_ROW);
    assert!(cols > 40 && rows > 10);
}

#[test]
fn grid_spacing_constants_are_on_the_4px_grid() {
    for v in [
        TOP_BAR,
        TITLE_H,
        RADIUS,
        PAD,
        ROW,
        DOCK_ICON,
        DOCK_GAP,
        DOCK_PAD,
        DOCK_H,
        DOCK_BOTTOM,
        DOCK_AREA,
        TERM_ROW,
        MIN_WIN_W,
        MIN_WIN_H,
    ] {
        assert_eq!(v % 4, 0, "{v}");
    }
}
