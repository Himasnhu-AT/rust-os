use gfx::{Canvas, Corners, Pointer, isqrt};

fn canvas(w: i32, h: i32) -> Canvas<Vec<u32>> {
    Canvas::new(w, h, 0)
}

fn lit(c: &Canvas<Vec<u32>>) -> usize {
    c.px.iter().filter(|&&p| p != 0).count()
}

#[test]
fn isqrt_is_exact() {
    for n in 0..70_000u64 {
        let r = isqrt(n);
        assert!(r * r <= n && (r + 1) * (r + 1) > n, "{n}");
    }
    assert_eq!(isqrt(u64::MAX), u32::MAX as u64);
    assert_eq!(isqrt(u64::MAX - 1), u32::MAX as u64);
}

#[test]
fn rounded_rect_corners_are_anti_aliased_and_symmetric() {
    let mut c = canvas(40, 30);
    c.rrect_aa(4, 4, 32, 22, 8, 0xffffff, 255, Corners::ALL);
    // corner pixel is empty, interior full, the arc has partial coverage
    assert_eq!(c.get(4, 4), Some(0));
    assert_eq!(c.get(20, 15), Some(0xffffff));
    let partial = c.px.iter().filter(|&&p| p != 0 && p != 0xffffff).count();
    assert!(partial >= 16, "partial {partial}");
    // all four corners mirror each other exactly
    for dy in 0..8 {
        for dx in 0..8 {
            let tl = c.get(4 + dx, 4 + dy);
            assert_eq!(tl, c.get(35 - dx, 4 + dy), "tr {dx},{dy}");
            assert_eq!(tl, c.get(4 + dx, 25 - dy), "bl {dx},{dy}");
            assert_eq!(tl, c.get(35 - dx, 25 - dy), "br {dx},{dy}");
        }
    }
    // straight edges are crisp
    assert_eq!(c.get(20, 4), Some(0xffffff));
    assert_eq!(c.get(20, 3), Some(0));
    assert_eq!(c.get(3, 15), Some(0));
}

#[test]
fn corner_flags_select_which_corners_round() {
    let mut top = canvas(30, 30);
    top.rrect_aa(2, 2, 26, 26, 8, 0xffffff, 255, Corners::TOP);
    assert_eq!(top.get(2, 2), Some(0));
    assert_eq!(top.get(2, 27), Some(0xffffff));
    let mut bottom = canvas(30, 30);
    bottom.rrect_aa(2, 2, 26, 26, 8, 0xffffff, 255, Corners::BOTTOM);
    assert_eq!(bottom.get(2, 2), Some(0xffffff));
    assert_eq!(bottom.get(2, 27), Some(0));
    let mut none = canvas(30, 30);
    none.rrect_aa(2, 2, 26, 26, 8, 0xffffff, 255, Corners::NONE);
    let mut plain = canvas(30, 30);
    plain.rect(2, 2, 26, 26, 0xffffff);
    assert_eq!(none.px, plain.px);
}

#[test]
fn degenerate_shapes_draw_nothing_and_never_panic() {
    let mut c = canvas(20, 20);
    for (x, y, w, h, r) in [
        (0, 0, 0, 10, 4),
        (0, 0, 10, 0, 4),
        (0, 0, -5, 10, 4),
        (0, 0, 10, -5, 4),
        (100, 100, 10, 10, 4),
        (-100, -100, 10, 10, 4),
        (i32::MAX, 0, 10, 10, 4),
        (0, i32::MIN, 10, 10, 4),
        (5, 5, 10, 10, -3),
        (5, 5, 10, 10, i32::MAX),
        (i32::MIN, i32::MIN, i32::MAX, i32::MAX, 4),
    ] {
        let before = c.px.clone();
        c.rrect_aa(x, y, w, h, r, 0xffffff, 255, Corners::ALL);
        c.rrect_stroke(x, y, w, h, r, 1, 0xffffff, 255, Corners::ALL);
        c.shadow_soft(x, y, w, h, r, 4, 8, 200);
        if w <= 0 || h <= 0 || !(-50..=100).contains(&x) {
            assert_eq!(c.px, before, "{x},{y},{w},{h},{r}");
        }
        c.px.fill(0);
    }
    // oversized radius is clamped into a pill/circle
    let mut c = canvas(20, 20);
    c.rrect_aa(2, 2, 16, 16, 1000, 0xffffff, 255, Corners::ALL);
    assert_eq!(c.get(2, 2), Some(0));
    assert_eq!(c.get(10, 10), Some(0xffffff));
}

#[test]
fn drawing_respects_the_clip_and_the_canvas() {
    let mut c = canvas(30, 30);
    c.set_clip(10, 10, 10, 10);
    c.rrect_aa(0, 0, 30, 30, 6, 0xffffff, 255, Corners::ALL);
    c.disc16(5 * 16, 5 * 16, 40 * 16, 0xff0000, 255);
    for y in 0..30 {
        for x in 0..30 {
            let inside = (10..20).contains(&x) && (10..20).contains(&y);
            assert_eq!(c.get(x, y) != Some(0), inside, "({x},{y})");
        }
    }
    // push/restore
    let mut c = canvas(30, 30);
    c.set_clip(5, 5, 20, 20);
    let old = c.push_clip(10, 10, 100, 100);
    assert_eq!(c.clip_rect(), (10, 10, 25, 25));
    c.restore_clip(old);
    assert_eq!(c.clip_rect(), (5, 5, 25, 25));
    let _ = c.push_clip(40, 40, 5, 5);
    c.rect(0, 0, 30, 30, 0xffffff);
    assert_eq!(lit(&c), 0, "an empty intersection clips everything");
}

#[test]
fn stroke_is_a_ring_that_leaves_the_inside_alone() {
    let mut c = canvas(40, 30);
    c.rrect_stroke(4, 4, 32, 22, 8, 1, 0xffffff, 255, Corners::ALL);
    assert_eq!(c.get(20, 4), Some(0xffffff));
    assert_eq!(c.get(20, 25), Some(0xffffff));
    assert_eq!(c.get(4, 15), Some(0xffffff));
    assert_eq!(c.get(35, 15), Some(0xffffff));
    assert_eq!(c.get(20, 15), Some(0), "inside untouched");
    assert_eq!(c.get(20, 5), Some(0), "one pixel thick");
    assert_eq!(c.get(4, 4), Some(0), "corner is cut away");
}

#[test]
fn soft_shadow_fades_outward_and_stays_behind_the_window() {
    let mut c = canvas(120, 100);
    c.shadow_soft(30, 20, 60, 40, 8, 6, 16, 200);
    let a = |x, y| (c.get(x, y).unwrap() & 255) as i32; // black over black stays 0: use a lit background below
    let _ = a;
    let mut c = canvas(120, 100);
    c.rect(0, 0, 120, 100, 0xffffff);
    c.shadow_soft(30, 20, 60, 40, 8, 6, 16, 200);
    let dark = |x, y| 255 - (c.get(x, y).unwrap() & 255) as i32;
    // below the window the shadow is strongest next to it and fades monotonically
    let col: Vec<i32> = (60..90).map(|y| dark(60, y)).collect();
    assert!(col[0] > 100, "{col:?}");
    assert!(
        col.windows(2).all(|w| w[0] >= w[1]),
        "not monotone: {col:?}"
    );
    assert_eq!(*col.last().unwrap(), 0, "fully faded: {col:?}");
    // far away nothing
    assert_eq!(dark(2, 2), 0);
    assert_eq!(dark(110, 95), 0);
    // the area covered by the window itself is not painted
    assert_eq!(dark(60, 40), 0);
    // the shadow is offset downwards: more of it below than above
    assert!(dark(60, 62) > dark(60, 18));
}

#[test]
fn disc_area_matches_pi_r_squared() {
    let mut c = canvas(60, 60);
    c.disc16(30 * 16, 30 * 16, 10 * 16, 0xffffff, 255);
    let area: u32 = c.px.iter().map(|p| p & 255).sum::<u32>();
    let want = (core::f64::consts::PI * 100.0 * 255.0) as u32;
    assert!(area.abs_diff(want) < want / 40, "area {area} vs {want}");
    assert_eq!(c.get(30, 30), Some(0xffffff));
    assert_eq!(c.get(30, 45), Some(0));
    // radius zero or negative draws nothing
    let mut c = canvas(20, 20);
    c.disc16(160, 160, 0, 0xffffff, 255);
    c.disc16(160, 160, -50, 0xffffff, 255);
    c.capsule16(0, 0, 100, 100, 0, 0xffffff, 255);
    assert_eq!(lit(&c), 0);
}

#[test]
fn capsule_and_ring_cover_what_they_should() {
    let mut c = canvas(60, 30);
    c.capsule16(10 * 16, 15 * 16, 50 * 16, 15 * 16, 4 * 16, 0xffffff, 255);
    assert_eq!(c.get(30, 15), Some(0xffffff));
    assert_eq!(c.get(30, 12), Some(0));
    assert!(c.get(8, 15).unwrap() != 0, "round end cap");
    assert_eq!(c.get(5, 15), Some(0));
    let mut r = canvas(40, 40);
    r.ring16(20 * 16, 20 * 16, 12 * 16, 3 * 16, 0xffffff, 255);
    assert_eq!(r.get(20, 20), Some(0), "hollow");
    assert_ne!(r.get(32, 20), Some(0));
    assert_ne!(r.get(20, 8), Some(0));
}

#[test]
fn gradient_with_dither_hits_its_endpoints_and_is_monotone() {
    let mut c = canvas(64, 128);
    c.vgrad_dither(0, 0, 64, 128, 0x102030, 0x704090);
    let row_avg = |y: i32| {
        (0..64)
            .map(|x| (c.get(x, y).unwrap() >> 16 & 255) as i32)
            .sum::<i32>() as f64
            / 64.0
    };
    assert!((row_avg(0) - 16.0).abs() < 1.0);
    assert!((row_avg(127) - 112.0).abs() < 1.0);
    for y in (0..120).step_by(8) {
        assert!(row_avg(y + 8) >= row_avg(y));
    }
    // dithering mixes two neighbouring levels inside one row
    let mid: std::collections::HashSet<u32> =
        (0..64).map(|x| c.get(x, 40).unwrap() >> 16 & 255).collect();
    assert!(mid.len() <= 2);
    // degenerate sizes
    let mut z = canvas(10, 10);
    z.vgrad_dither(0, 0, 0, 10, 1, 2);
    z.vgrad_dither(0, 0, 10, 0, 1, 2);
    z.vgrad_dither(-50, -50, 10, 10, 1, 2);
    z.vgrad_dither(0, 0, 10, 1, 0xffffff, 0);
    assert_eq!(z.get(0, 0), Some(0xffffff));
}

#[test]
fn pointer_image_is_valid_and_draws_at_its_tip() {
    let p = Pointer::builtin();
    assert!(p.w > 8 && p.h > 12 && p.hot_x < p.w && p.hot_y < p.h);
    let mut c = canvas(60, 60);
    c.rect(0, 0, 60, 60, 0x808080);
    p.draw(&mut c, 20, 20);
    // fill is white next to the tip, the outline black around it, the shadow darkens beyond
    assert_eq!(c.get(21, 24), Some(0xffffff));
    assert!(c.get(20, 19).unwrap() < 0x808080, "outline above the tip");
    let (x, y, w, h) = p.bounds(20, 20);
    assert_eq!((x, y), (20 - p.hot_x, 20 - p.hot_y));
    // nothing drawn outside the reported bounds
    for yy in 0..60 {
        for xx in 0..60 {
            if xx < x || xx >= x + w || yy < y || yy >= y + h {
                assert_eq!(c.get(xx, yy), Some(0x808080), "({xx},{yy})");
            }
        }
    }
    // at and beyond every edge, and at extreme coordinates: no panic
    for (tx, ty) in [
        (0, 0),
        (59, 59),
        (-10, -10),
        (70, 70),
        (i32::MAX, i32::MAX),
        (i32::MIN, i32::MIN),
    ] {
        p.draw(&mut c, tx, ty);
        let _ = p.bounds(tx, ty);
    }
}

#[test]
fn pointer_blob_validation() {
    static GOOD: &[u8] = include_bytes!("../fonts/pointer.fgp");
    assert!(Pointer::parse(GOOD).is_some());
    static SHORT: [u8; 8] = *b"FGP1\x02\x02\x00\x00";
    assert!(Pointer::parse(&SHORT).is_none());
    static BADMAGIC: [u8; 8] = *b"XXXX\x01\x01\x00\x00";
    assert!(Pointer::parse(&BADMAGIC).is_none());
    assert!(Pointer::parse(&GOOD[..GOOD.len() - 1]).is_none());
    assert!(Pointer::parse(&[]).is_none());
    static ZERO: [u8; 8] = *b"FGP1\x00\x00\x00\x00";
    assert!(Pointer::parse(&ZERO).is_none());
}
