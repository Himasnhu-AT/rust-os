//! Pointer sweeps over text: every incremental repaint must equal a full repaint, at both scales.
use deskui::scene::*;
use gfx::Canvas;

fn sweep(scale: i32, seed: u64) {
    let mut d = demo_desk_at(scale);
    let mut inc = Canvas::new(DEMO_W * scale, DEMO_H * scale, 0);
    d.render_full(&mut inc);
    let mut s = seed;
    let mut next = |m: i32| {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((s >> 33) % m as u64) as i32
    };
    for step in 0..400 {
        // mix long jumps and one-pixel steps
        let (x, y) = if step % 3 == 0 {
            (next(DEMO_W), next(DEMO_H))
        } else {
            let (px, py) = d.pointer();
            (
                (px + next(7) - 3).clamp(0, DEMO_W - 1),
                (py + next(7) - 3).clamp(0, DEMO_H - 1),
            )
        };
        d.pointer_to(x, y);
        d.render(&mut inc);
        let mut full = Canvas::new(DEMO_W * scale, DEMO_H * scale, 0);
        d.render_full(&mut full);
        if let Some(i) = (0..inc.px.len()).find(|&i| inc.px[i] != full.px[i]) {
            panic!(
                "scale {scale} step {step} pointer ({x}, {y}): incremental differs from full at ({}, {})",
                i % inc.w as usize,
                i / inc.w as usize
            );
        }
    }
}

#[test]
fn pointer_sweep_1x() {
    sweep(1, 1);
}

#[test]
fn pointer_sweep_2x() {
    sweep(2, 2);
}
