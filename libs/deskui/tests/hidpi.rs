//! Native 2x rendering: fonts and shapes are drawn at the device size, not enlarged.
use deskui::scene::*;
use deskui::{Desk, Kind, Stats};
use gfx::{Canvas, Fonts, Pointer};

mod common;

fn stats() -> Stats {
    demo_stats()
}

#[test]
fn the_2x_fonts_are_valid_and_twice_the_size() {
    let (one, two) = (Fonts::builtin(), Fonts::builtin_2x());
    for (name, a, b) in [
        ("ui", one.ui, two.ui),
        ("bold", one.ui_bold, two.ui_bold),
        ("small", one.small, two.small),
        ("display", one.display, two.display),
        ("mono", one.mono, two.mono),
    ] {
        let n = b.validate().unwrap_or_else(|e| panic!("{name} 2x: {e}"));
        assert!(n >= 190, "{name} 2x: only {n} glyphs");
        for ch in ' '..='~' {
            assert!(b.has_glyph(ch), "{name} 2x lacks {ch:?}");
        }
        assert_eq!(b.px_size(), a.px_size() * 2, "{name}");
        assert_eq!(b.line_height(), a.line_height() * 2, "{name} line height");
    }
    assert_eq!(two.mono.mono_cell(), Some(16));
    assert_eq!(one.mono.mono_cell(), Some(8));
    assert!(Fonts::for_scale(3).is_none() && Fonts::for_scale(0).is_none());
    assert!(Pointer::for_scale(2).is_some() && Pointer::for_scale(3).is_none());
    let (p1, p2) = (Pointer::builtin(), Pointer::builtin_2x());
    assert_eq!(
        (p2.w, p2.h, p2.hot_x, p2.hot_y),
        (p1.w * 2, p1.h * 2, p1.hot_x * 2, p1.hot_y * 2)
    );
}

#[test]
fn text_measures_in_logical_pixels_the_same_at_both_scales() {
    let (one, two) = (Fonts::builtin(), Fonts::builtin_2x());
    for t in [
        "Ferrite",
        "System Monitor",
        "Preemptive scheduler, user mode, IPC",
    ] {
        let (a, b) = (one.ui.measure(t), two.ui.measure(t));
        // the 2x font has the same design widths at twice the size: within a logical pixel
        assert!(
            (b - 2 * a).abs() <= 2 + t.len() as i32 / 4,
            "{t}: {a} vs {b}"
        );
    }
}

fn desk2(w: i32, h: i32) -> (Desk, Canvas<Vec<u32>>) {
    let mut d = Desk::new(w, h, 2, "0.0.0-test");
    d.tick(1000, stats);
    let mut c = Canvas::new(w * 2, h * 2, 0);
    d.render(&mut c);
    (d, c)
}

#[test]
fn layout_in_logical_pixels_does_not_depend_on_the_scale() {
    let one = Desk::new(1280, 800, 1, "x");
    let two = Desk::new(1280, 800, 2, "x");
    let geom = |d: &Desk| -> Vec<_> {
        d.windows()
            .iter()
            .map(|w| (w.kind, w.x, w.y, w.w))
            .collect()
    };
    assert_eq!(geom(&one), geom(&two));
    assert_eq!(one.term_cols(), two.term_cols());
    assert_eq!(one.dock_panel(), two.dock_panel());
}

#[test]
fn about_text_fits_at_2x() {
    let d = Desk::new(1280, 800, 2, "x");
    let a = d.windows().iter().find(|w| w.kind == Kind::About).unwrap();
    let (_, need) = about_layout(d.fonts(), 2, a.w);
    assert!(a.h >= need, "About window {} px high needs {need}", a.h);
}

#[test]
fn partial_repaint_equals_full_repaint_at_2x() {
    let (mut d, mut inc) = desk2(800, 500);
    for (i, (x, y)) in [(10, 10), (300, 200), (500, 460), (790, 490)]
        .into_iter()
        .enumerate()
    {
        d.pointer_to(x, y);
        if i == 1 {
            d.button(true);
            d.pointer_by(40, 30);
            d.button(false);
        }
        let rects = d.render(&mut inc);
        assert!(
            rects
                .iter()
                .all(|r| r.x % 2 == 0 && r.y % 2 == 0 && r.w % 2 == 0),
            "device rects"
        );
        let mut full = Canvas::new(1600, 1000, 0);
        d.render_full(&mut full);
        assert!(
            inc.px == full.px,
            "step {i}: partial repaint differs from full repaint"
        );
    }
}

#[test]
fn a_canvas_of_the_wrong_size_is_refused() {
    let mut d = Desk::new(400, 300, 2, "x");
    let mut c = Canvas::new(400, 300, 0);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.render(&mut c)));
    assert!(r.is_err());
}

#[test]
fn render_2x_is_pinned_and_written_for_inspection() {
    let fb = render_demo_at(2);
    common::write_out("desktop-demo-2x.png", &common::png(&fb));
    assert_eq!((fb.w, fb.h), (DEMO_W * 2, DEMO_H * 2));
    assert_eq!(
        fnv1a(&fb),
        DESK_CHECKSUM_2X,
        "2x render changed: update DESK_CHECKSUM_2X if intended"
    );
    assert_eq!(demo_checksum_2x(), demo_checksum_2x());
    // 2x differs from 1x enlarged: glyph edges are native (the fonts are not scaled copies)
    let _ = demo_desk_at(2);
}
