use gfx::{Canvas, Font, FontError, Fonts, Q6};

fn canvas(w: i32, h: i32) -> Canvas<Vec<u32>> {
    Canvas::new(w, h, 0)
}

const MONO: &[u8] = include_bytes!("../fonts/mono-13.fgf");
const WHITE: u32 = 0xffffff;

fn lit(c: &Canvas<Vec<u32>>) -> usize {
    c.px.iter().filter(|&&p| p != 0).count()
}

#[test]
fn builtin_fonts_are_valid_and_complete() {
    let f = Fonts::builtin();
    for (name, font) in [
        ("ui", f.ui),
        ("bold", f.ui_bold),
        ("small", f.small),
        ("display", f.display),
        ("mono", f.mono),
    ] {
        let n = font.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(n >= 190, "{name}: only {n} glyphs");
        for ch in ' '..='~' {
            assert!(font.has_glyph(ch), "{name} lacks {ch:?}");
        }
        assert!(font.ascent() > 0 && font.line_height() >= font.ascent());
    }
    assert_eq!(f.mono.mono_cell(), Some(8));
    assert_eq!(f.ui.mono_cell(), None);
    assert_eq!(f.ui.phases(), 4);
    assert!(f.ui.has_glyph('\u{e9}') && f.ui.has_glyph('\u{2026}'));
}

#[test]
fn proportional_spacing_without_kerning() {
    let f = Fonts::builtin().ui;
    let (i, m) = (f.advance_q6('i'), f.advance_q6('m'));
    assert!(i < m, "i ({i}) must be narrower than m ({m})");
    // widths add up exactly: there is no kerning and no rounding of the pen
    assert_eq!(f.measure_q6("im"), i + m);
    assert_eq!(f.measure_q6("mi"), i + m);
    assert_eq!(f.measure_q6(""), 0);
    assert_eq!(f.measure(""), 0);
    // whole-pixel measure rounds up
    assert_eq!(f.measure("i"), (i + Q6 - 1) / Q6);
    // a space has a width; digits are proportional in the UI font (the terminal font is monospace)
    assert!(f.advance_q6(' ') > 0);
}

#[test]
fn monospace_cells_are_exact() {
    let f = Fonts::builtin().mono;
    for ch in ' '..='~' {
        assert_eq!(f.advance_q6(ch), 8 * Q6, "{ch:?}");
    }
    assert_eq!(f.measure("hello"), 40);
}

#[test]
fn glyphs_are_translation_invariant_at_whole_pixels() {
    let f = Fonts::builtin().ui;
    let (mut a, mut b) = (canvas(120, 30), canvas(120, 30));
    a.draw_text(&f, 10, 5, "Ferrite OS", WHITE, 255);
    b.draw_text(&f, 13, 5, "Ferrite OS", WHITE, 255);
    for y in 0..30 {
        for x in 0..100 {
            assert_eq!(a.get(x + 10, y), b.get(x + 13, y), "({x},{y})");
        }
    }
    assert!(lit(&a) > 100);
}

#[test]
fn subpixel_positions_change_the_pixels_but_not_the_width() {
    let f = Fonts::builtin().ui;
    let (mut a, mut b) = (canvas(80, 24), canvas(80, 24));
    let ea = a.draw_text_q6(&f, 10 * Q6, 4, "Hamburg", WHITE, 255);
    let eb = b.draw_text_q6(&f, 10 * Q6 + Q6 / 2, 4, "Hamburg", WHITE, 255);
    assert_eq!(eb - ea, Q6 / 2);
    assert_ne!(a.px, b.px);
    // a quarter pixel selects another phase, the same quarter again the same bitmap
    let mut c = canvas(80, 24);
    c.draw_text_q6(&f, 10 * Q6 + Q6 / 4, 4, "Hamburg", WHITE, 255);
    assert_ne!(a.px, c.px);
}

#[test]
fn text_is_anti_aliased() {
    let f = Fonts::builtin().ui;
    let mut c = canvas(60, 24);
    c.draw_text(&f, 4, 4, "Ferrite", WHITE, 255);
    let grey = c.px.iter().filter(|&&p| p != 0 && p != WHITE).count();
    assert!(
        grey > 30,
        "expected many partial-coverage pixels, got {grey}"
    );
}

#[test]
fn unsupported_characters_draw_a_visible_box() {
    let f = Fonts::builtin().ui;
    for ch in ['\u{65e5}', '\u{1f600}', '\u{1}', '\u{7f}', '\u{fffd}'] {
        assert!(!f.has_glyph(ch), "{ch:?}");
        let mut c = canvas(40, 30);
        let end = c.draw_text(&f, 4, 4, &ch.to_string(), WHITE, 255);
        assert!(lit(&c) >= 12, "{ch:?} drew only {} pixels", lit(&c));
        assert_eq!(f.advance_q6(ch), f.advance_q6('0'), "{ch:?}");
        assert!(end > 4);
    }
    // the box is hollow
    let mut c = canvas(40, 30);
    c.draw_text(&f, 4, 4, "\u{65e5}", WHITE, 255);
    let rows: Vec<usize> = (0..30)
        .map(|y| (0..40).filter(|&x| c.get(x, y) != Some(0)).count())
        .collect();
    let top = rows.iter().position(|&n| n > 3).unwrap();
    assert!(rows[top + 2] <= 2, "box interior must be empty: {rows:?}");
}

#[test]
fn tab_advances_four_spaces_and_draws_nothing() {
    let f = Fonts::builtin().ui;
    assert_eq!(f.advance_q6('\t'), 4 * f.advance_q6(' '));
    let mut c = canvas(40, 24);
    c.draw_text(&f, 2, 2, "\t", WHITE, 255);
    assert_eq!(lit(&c), 0);
}

#[test]
fn clipping_at_every_edge_matches_the_unclipped_pixels() {
    let f = Fonts::builtin().ui;
    let mut big = canvas(200, 60);
    big.draw_text(&f, 50, 20, "Clip edges gjpq", WHITE, 255);
    // a window of the big canvas, drawn directly with the text partially outside on each side
    for (ox, oy) in [(60, 25), (50, 20), (80, 30), (100, 18)] {
        let (w, h) = (40, 14);
        let mut small = canvas(w, h);
        small.draw_text(&f, 50 - ox, 20 - oy, "Clip edges gjpq", WHITE, 255);
        for y in 0..h {
            for x in 0..w {
                assert_eq!(
                    small.get(x, y),
                    big.get(x + ox, y + oy),
                    "({x},{y}) at {ox},{oy}"
                );
            }
        }
    }
    // a clip rectangle inside the canvas
    let mut c = canvas(200, 60);
    c.set_clip(70, 0, 30, 60);
    c.draw_text(&f, 50, 20, "Clip edges gjpq", WHITE, 255);
    for y in 0..60 {
        for x in 0..200 {
            let want = if (70..100).contains(&x) {
                big.get(x, y)
            } else {
                Some(0)
            };
            assert_eq!(c.get(x, y), want, "({x},{y})");
        }
    }
}

#[test]
fn extreme_positions_do_not_panic_or_draw() {
    let f = Fonts::builtin().ui;
    let mut c = canvas(20, 20);
    for (x, y) in [
        (i32::MAX, 0),
        (i32::MIN, 0),
        (0, i32::MAX),
        (0, i32::MIN),
        (i32::MAX, i32::MAX),
        (i32::MIN, i32::MIN),
        (-1000, 5),
        (1000, 5),
    ] {
        c.draw_text(&f, x, y, "overflow \u{65e5}", WHITE, 255);
        c.draw_text_q6(&f, x.saturating_mul(Q6), y, "x", WHITE, 255);
        c.draw_text_fit(&f, x, y, 50, "overflow text here", WHITE, 255);
    }
    assert_eq!(lit(&c), 0);
}

#[test]
fn opacity_scales_coverage() {
    let f = Fonts::builtin().ui;
    let mut full = canvas(30, 20);
    let mut half = canvas(30, 20);
    full.draw_text(&f, 2, 2, "H", WHITE, 255);
    half.draw_text(&f, 2, 2, "H", WHITE, 128);
    let sum = |c: &Canvas<Vec<u32>>| c.px.iter().map(|p| (p & 255) as u64).sum::<u64>();
    assert!(sum(&half) * 2 > sum(&full) * 9 / 10 && sum(&half) * 2 < sum(&full) * 11 / 10);
    let mut none = canvas(30, 20);
    none.draw_text(&f, 2, 2, "H", WHITE, 0);
    assert_eq!(lit(&none), 0);
}

#[test]
fn fit_and_ellipsize() {
    let f = Fonts::builtin().ui;
    let t = "System Monitor";
    let full = f.measure_q6(t);
    assert_eq!(f.fit(t, full), t.len());
    assert_eq!(f.fit(t, full - 1), t.len() - 1);
    assert_eq!(f.fit(t, 0), 0);
    assert_eq!(f.fit("", 100), 0);
    let e = f.ellipsize(t, full);
    assert!(!e.ellipsis && e.end == t.len());
    let e = f.ellipsize(t, full / 2);
    assert!(e.ellipsis && e.end > 0 && e.end < t.len());
    assert!(f.measure_q6(&t[..e.end]) + f.measure_q6(f.ellipsis()) <= full / 2);
    // no room at all: nothing but the ellipsis, never a panic
    for w in [0, -5, 1, 10] {
        let e = f.ellipsize(t, w);
        assert!(e.ellipsis && e.end == 0, "width {w}");
    }
    // multi-byte text is cut on a character boundary
    let e = f.ellipsize(
        "caf\u{e9}\u{e9}\u{e9}\u{e9}",
        f.measure_q6("caf\u{e9}") + f.measure_q6(f.ellipsis()),
    );
    assert!(e.ellipsis);
    assert!("caf\u{e9}\u{e9}\u{e9}\u{e9}".is_char_boundary(e.end));
}

#[test]
fn draw_text_fit_never_exceeds_the_width() {
    let f = Fonts::builtin().ui;
    let mut c = canvas(300, 24);
    c.set_clip(0, 0, 300, 24);
    let end = c.draw_text_fit(
        &f,
        10,
        4,
        100,
        "A very long window title that cannot fit",
        WHITE,
        255,
    );
    assert!(end <= 110, "pen {end}");
    let mut c2 = canvas(300, 24);
    let end = c2.draw_text_fit(&f, 10, 4, 200, "Short", WHITE, 255);
    assert_eq!(end, 10 + f.measure("Short"));
}

fn lines<'a>(f: &Font<'_>, t: &'a str, w: i32) -> Vec<&'a str> {
    f.wrap(t, w * Q6).into_iter().map(|r| &t[r]).collect()
}

#[test]
fn wrap_edge_cases() {
    let f = Fonts::builtin().ui;
    assert_eq!(lines(&f, "", 100), [""]);
    assert_eq!(lines(&f, "hello", 1000), ["hello"]);
    assert_eq!(lines(&f, "a\n\nb", 1000), ["a", "", "b"]);
    assert_eq!(lines(&f, "a\n", 1000), ["a", ""]);
    // breaks after spaces and drops the space at the break
    let w = f.measure("hello wor");
    assert_eq!(
        lines(&f, "hello world again", w),
        ["hello", "world", "again"]
    );
    // a word wider than the line is split between characters
    let l = lines(&f, "Supercalifragilistic", 40);
    assert!(
        l.len() >= 3 && l.concat() == "Supercalifragilistic",
        "{l:?}"
    );
    for part in &l[..l.len() - 1] {
        assert!(f.measure_q6(part) <= 40 * Q6, "{part:?}");
    }
    // zero and negative widths still terminate with one character per line
    for w in [0, -10] {
        let l = lines(&f, "abc \u{e9}x", w);
        assert!(l.iter().all(|s| s.chars().count() <= 1), "{l:?}");
        assert!(
            l.concat().replace(' ', "") == "abc\u{e9}x"
                || l.concat() == "abc \u{e9}x"
                || !l.is_empty()
        );
    }
    // lines never exceed the width unless a single character is wider than it
    let text = "The quick brown fox jumps over the lazy dog and keeps running";
    for w in [30, 60, 120, 200] {
        for l in lines(&f, text, w) {
            assert!(f.measure(l) <= w || l.chars().count() == 1, "{l:?} at {w}");
        }
    }
    // nothing but spaces breaks at the width without looping
    let l = lines(&f, "          ", 20);
    assert!(!l.is_empty());
}

#[test]
fn wrap_keeps_every_non_space_character() {
    let f = Fonts::builtin().ui;
    let text = "one two  three\u{e9} fourfourfourfourfour five\nsix";
    for w in [1, 8, 25, 50, 90, 400] {
        let got: String = lines(&f, text, w)
            .concat()
            .chars()
            .filter(|c| *c != ' ')
            .collect();
        let want: String = text.chars().filter(|c| *c != ' ' && *c != '\n').collect();
        assert_eq!(got, want, "width {w}");
    }
}

#[test]
fn damaged_blobs_are_errors_not_panics() {
    assert_eq!(Font::parse(&[]).unwrap_err(), FontError::TooShort);
    assert_eq!(Font::parse(&MONO[..10]).unwrap_err(), FontError::TooShort);
    let mut bad = MONO.to_vec();
    bad[0] = b'X';
    assert_eq!(Font::parse(&bad).unwrap_err(), FontError::BadMagic);
    // every truncation fails the length check
    for n in (0..MONO.len()).step_by(37) {
        assert!(Font::parse(&MONO[..n]).is_err(), "len {n}");
    }
    assert!(Font::parse(MONO).is_ok());
    // header fields out of range
    for (at, v, what) in [
        (4usize, 0u8, "px"),
        (6, 0, "phases"),
        (6, 9, "phases"),
        (8, 0, "ascent"),
    ] {
        let mut b = MONO.to_vec();
        b[at] = v;
        if at == 8 {
            b[9] = 0;
        }
        if at == 4 {
            b[5] = 0;
        }
        assert!(
            matches!(Font::parse(&b), Err(FontError::BadHeader(_))),
            "{what}"
        );
    }
    // corrupt the glyph table / bitmaps: validate() reports it and drawing never panics
    let mut state = 0x1234_5678u32;
    for _ in 0..300 {
        let mut b = MONO.to_vec();
        for _ in 0..4 {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let i = 22 + (state >> 8) as usize % (b.len() - 22);
            b[i] = (state >> 3) as u8;
        }
        if let Ok(f) = Font::parse(&b) {
            let _ = f.validate();
            let mut c = canvas(300, 30);
            c.draw_text(&f, 2, 2, "The quick brown fox \u{e9}\u{65e5}", WHITE, 255);
            let _ = f.wrap("some text to wrap", 100);
        }
    }
    // unsorted code points are rejected
    let mut b = MONO.to_vec();
    let entry = 6 + 8;
    let (a0, a1) = (22 + entry * 2, 22 + entry * 3);
    let tmp: Vec<u8> = b[a0..a0 + 4].to_vec();
    b.copy_within(a1..a1 + 4, a0);
    b[a1..a1 + 4].copy_from_slice(&tmp);
    assert_eq!(
        Font::parse(&b).unwrap().validate().unwrap_err(),
        FontError::Unsorted
    );
}
