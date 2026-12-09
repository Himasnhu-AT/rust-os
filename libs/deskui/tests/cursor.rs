//! The pointer moving over text must leave every pixel outside its sprite exactly as a pointer-free
//! render has it, and partial repaints must equal full repaints at every position.
mod common;
use deskui::Desk;
use deskui::scene::*;
use gfx::Canvas;

fn sweep(scale: i32, step: usize) {
    let mut d = demo_desk_at(scale);
    let (w, h) = (DEMO_W, DEMO_H);
    let mut inc = Canvas::new(w * scale, h * scale, 0);
    d.render_full(&mut inc);
    let mut n = 0;
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            d.pointer_to(x, y);
            let rects = d.render(&mut inc);
            let mut full = Canvas::new(w * scale, h * scale, 0);
            d.render_full(&mut full);
            if let Some(i) = (0..inc.px.len()).find(|&i| inc.px[i] != full.px[i]) {
                panic!(
                    "rects {rects:?} scale {scale}, pointer ({x}, {y}): partial repaint differs at ({}, {}): {:08x} vs {:08x}",
                    i % inc.w as usize,
                    i / inc.w as usize,
                    inc.px[i],
                    full.px[i]
                );
            }
            n += 1;
        }
    }
    assert!(n > 100);
}

/// Hovering each dock icon and leaving again must leave no tooltip pixels behind.
fn dock_hover(scale: i32) {
    let mut d = demo_desk_at(scale);
    let mut inc = Canvas::new(DEMO_W * scale, DEMO_H * scale, 0);
    d.render_full(&mut inc);
    let (px, py, pw, ph) = d.dock_panel();
    let check = |d: &mut Desk, inc: &mut Canvas<Vec<u32>>, what: String| {
        d.render(inc);
        let mut full = Canvas::new(inc.w, inc.h, 0);
        d.render_full(&mut full);
        if let Some(i) = (0..inc.px.len()).find(|&i| inc.px[i] != full.px[i]) {
            panic!(
                "{what}: differs at ({}, {})",
                i % inc.w as usize,
                i / inc.w as usize
            );
        }
    };
    for i in 0..4 {
        let (x, y, w, h) = d.dock_icon(i);
        for (cx, cy) in [
            (x + w / 2, y + h / 2),
            (x + 1, y + h - 1),
            (x + w - 1, y + 2),
        ] {
            d.pointer_to(cx, cy);
            check(&mut d, &mut inc, format!("hover icon {i} at ({cx}, {cy})"));
        }
        d.pointer_to(px + pw / 2, py - 120);
        check(&mut d, &mut inc, format!("leave icon {i}"));
    }
    // arrive from the sides and below
    for (cx, cy) in [
        (px - 30, py + ph / 2),
        (px + pw + 30, py + ph / 2),
        (px + 40, py + ph + 10),
    ] {
        d.pointer_to(cx, cy);
        check(&mut d, &mut inc, format!("near dock ({cx}, {cy})"));
    }
}

/// The login screen (where QEMU boots) with the pointer over its text and fields.
fn login_sweep(scale: i32) {
    let (w, h) = (1152, 720);
    let mut d = Desk::new(w, h, scale, "0.0.0-test");
    d.set_authenticator(common::tiny_auth());
    d.begin_login().unwrap();
    d.tick(1_000, || deskui::Stats {
        uptime_s: 100,
        unix_time: 1_796_565_789,
        ..deskui::Stats::default()
    });
    let mut inc = Canvas::new(w * scale, h * scale, 0);
    d.render_full(&mut inc);
    for y in (0..h).step_by(17) {
        for x in (0..w).step_by(19) {
            d.pointer_to(x, y);
            d.render(&mut inc);
            let mut full = Canvas::new(w * scale, h * scale, 0);
            d.render_full(&mut full);
            if let Some(i) = (0..inc.px.len()).find(|&i| inc.px[i] != full.px[i]) {
                panic!(
                    "login, scale {scale}, pointer ({x}, {y}): differs at ({}, {})",
                    i % inc.w as usize,
                    i / inc.w as usize
                );
            }
        }
    }
}

#[test]
fn login_sweep_1x() {
    login_sweep(1);
}

#[test]
fn login_sweep_2x() {
    login_sweep(2);
}

#[test]
fn dock_hover_1x() {
    dock_hover(1);
}

#[test]
fn dock_hover_2x() {
    dock_hover(2);
}

#[test]
fn sweep_1x() {
    sweep(1, 13);
}

#[test]
fn sweep_2x() {
    sweep(2, 23);
}
