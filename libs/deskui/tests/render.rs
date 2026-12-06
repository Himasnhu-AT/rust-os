use deskui::scene::*;
use deskui::{Desk, Kind};
use gfx::Canvas;
mod common;
use common::{png, write_out};

#[test]
fn demo_render_is_pinned_and_written_for_inspection() {
    let fb = render_demo();
    write_out("desktop-demo.png", &png(&fb));
    let mut ppm = format!("P6\n{} {}\n255\n", fb.w, fb.h).into_bytes();
    for p in &fb.px {
        ppm.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    write_out("desktop-demo.ppm", &ppm);
    assert_eq!(
        fnv1a(&fb),
        DESK_CHECKSUM,
        "desktop render changed: if intended, update DESK_CHECKSUM"
    );
}

#[test]
fn demo_is_deterministic() {
    assert_eq!(demo_checksum(), demo_checksum());
    let _ = (Desk::new(640, 400, 1, "x"), Kind::About);
}

/// Not pinned: other states of the desktop, written next to the demo render for eyeballing.
#[test]
fn other_states_render_and_are_written() {
    // a fresh boot on a 1280x800 screen
    let mut d = Desk::new(1280, 800, 1, "0.1.0");
    d.tick(5_000, deskui::scene::demo_stats);
    let mut fb = Canvas::new(1280, 800, 0);
    d.render_full(&mut fb);
    write_out("desktop-boot-1280x800.png", &png(&fb));
    // the monitor focused, the terminal maximised
    let t = d
        .windows()
        .iter()
        .find(|w| w.kind == Kind::Terminal)
        .unwrap()
        .clone();
    let (bx, by) = Desk::max_button(&t);
    d.pointer_to(bx, by);
    d.button(true);
    d.button(false);
    d.render_full(&mut fb);
    write_out("desktop-maximised-1280x800.png", &png(&fb));
    assert!(
        d.windows()
            .iter()
            .any(|w| w.kind == Kind::Terminal && w.is_maximized())
    );
}
