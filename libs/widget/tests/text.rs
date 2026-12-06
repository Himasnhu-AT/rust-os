use widget::text::{TextError, TextInput};

fn t(s: &str) -> TextInput {
    let mut x = TextInput::new(64);
    x.set_text(s).unwrap();
    x
}

fn check(x: &TextInput) {
    assert!(x.text().is_char_boundary(x.cursor()));
    if let Some((a, b)) = x.selection() {
        assert!(a < b && x.text().is_char_boundary(a) && x.text().is_char_boundary(b));
    }
    assert!(x.text().len() <= x.max_bytes());
}

#[test]
fn insert_at_caret_and_replace_selection() {
    let mut x = TextInput::new(16);
    x.insert_str("hello").unwrap();
    x.home(false);
    x.insert_char('>').unwrap();
    assert_eq!(x.text(), ">hello");
    x.select_all();
    x.insert_str("x").unwrap();
    assert_eq!((x.text(), x.cursor()), ("x", 1));
    assert_eq!(x.selection(), None);
}

#[test]
fn multibyte_characters_move_and_delete_whole() {
    let mut x = t("aé€😀z");
    for _ in 0..5 {
        x.move_left(false);
        check(&x);
    }
    assert_eq!(x.cursor(), 0);
    x.move_right(false);
    x.move_right(false);
    assert_eq!(x.cursor(), 3);
    assert!(x.backspace());
    assert_eq!(x.text(), "a€😀z");
    assert!(x.delete());
    assert_eq!(x.text(), "a😀z");
    x.end(false);
    assert!(x.backspace() && x.backspace());
    assert_eq!(x.text(), "a");
    check(&x);
}

#[test]
fn deleting_at_the_ends_does_nothing() {
    let mut x = t("ab");
    x.home(false);
    assert!(!x.backspace());
    x.end(false);
    assert!(!x.delete());
    let mut e = TextInput::new(4);
    assert!(!e.backspace() && !e.delete());
    e.move_left(false);
    e.move_right(true);
    e.word_left(false);
    e.word_right(false);
    assert_eq!((e.text(), e.cursor()), ("", 0));
}

#[test]
fn byte_limit_is_all_or_nothing() {
    let mut x = TextInput::new(5);
    x.insert_str("abc").unwrap();
    assert_eq!(x.insert_str("def"), Err(TextError::TooLong));
    assert_eq!(x.text(), "abc");
    assert_eq!(x.insert_char('€'), Err(TextError::TooLong)); // 3 bytes, only 2 free
    x.insert_str("de").unwrap();
    assert_eq!(x.insert_char('f'), Err(TextError::TooLong));
    // Replacing a selection frees its bytes first.
    x.select_all();
    x.insert_str("€").unwrap();
    assert_eq!(x.text(), "€");
    assert_eq!(x.set_text("123456"), Err(TextError::TooLong));
    assert_eq!(x.text(), "€");
    let mut z = TextInput::new(0);
    assert_eq!(z.insert_char('a'), Err(TextError::TooLong));
    assert!(z.insert_str("").is_ok());
}

#[test]
fn control_characters_are_rejected_not_stripped() {
    let mut x = t("ab");
    for bad in ["\n", "a\tb", "x\0", "\u{7f}", "ok\r", "\u{85}"] {
        assert_eq!(x.insert_str(bad), Err(TextError::InvalidChar), "{bad:?}");
        assert_eq!(x.set_text(bad), Err(TextError::InvalidChar));
    }
    assert_eq!(x.insert_char('\n'), Err(TextError::InvalidChar));
    assert_eq!(x.text(), "ab");
    assert!(x.insert_str(" ").is_ok());
}

#[test]
fn selection_extends_collapses_and_deletes() {
    let mut x = t("hello world");
    x.home(false);
    for _ in 0..5 {
        x.move_right(true);
    }
    assert_eq!(x.selected_text(), Some("hello"));
    x.move_left(true);
    assert_eq!(x.selected_text(), Some("hell"));
    // Plain Left collapses to the start without moving further; Right to the end.
    x.move_left(false);
    assert_eq!((x.cursor(), x.selection()), (0, None));
    x.move_right(true);
    x.move_right(true);
    x.move_right(false);
    assert_eq!(x.cursor(), 2);
    x.home(true);
    assert!(x.backspace());
    assert_eq!(x.text(), "llo world");
    x.select_all();
    assert!(x.delete());
    assert_eq!(x.text(), "");
    check(&x);
}

#[test]
fn word_movement() {
    let mut x = t("foo  bar_baz, qux");
    x.home(false);
    x.word_right(false);
    assert_eq!(x.cursor(), 3);
    x.word_right(false);
    assert_eq!(x.cursor(), 12);
    x.word_right(false);
    assert_eq!(x.cursor(), 13);
    x.word_right(false);
    assert_eq!(x.cursor(), 17);
    x.word_right(false);
    assert_eq!(x.cursor(), 17);
    x.word_left(false);
    assert_eq!(x.cursor(), 14);
    x.word_left(false);
    assert_eq!(x.cursor(), 12);
    x.word_left(false);
    assert_eq!(x.cursor(), 5);
    x.word_left(true);
    assert_eq!(x.cursor(), 0);
    assert_eq!(x.selected_text(), Some("foo  "));
    let mut y = t("   ");
    y.word_left(false);
    assert_eq!(y.cursor(), 0);
    y.word_right(false);
    assert_eq!(y.cursor(), 3);
    let mut u = t("héllo wörld");
    u.home(false);
    u.word_right(false);
    assert_eq!(&u.text()[..u.cursor()], "héllo");
}

#[test]
fn set_cursor_char_clamps() {
    let mut x = t("aé€");
    x.set_cursor_char(2, false);
    assert_eq!(x.cursor(), 3);
    x.set_cursor_char(99, false);
    assert_eq!(x.cursor(), x.text().len());
    x.set_cursor_char(0, true);
    assert_eq!(x.selected_text(), Some("aé€"));
}

#[test]
fn scrolling_keeps_the_caret_visible() {
    let mut x = t("0123456789");
    x.ensure_visible(4);
    assert_eq!(x.scroll(), 7);
    assert_eq!(x.visible(4), "789");
    x.home(false);
    x.ensure_visible(4);
    assert_eq!(x.scroll(), 0);
    assert_eq!(x.visible(4), "0123");
    x.set_cursor_char(4, false);
    x.ensure_visible(4);
    assert_eq!((x.scroll(), x.visible(4)), (1, "1234"));
    // Shrinking the text pulls the view back.
    x.set_text("ab").unwrap();
    x.ensure_visible(4);
    assert_eq!((x.scroll(), x.visible(4)), (0, "ab"));
    // Zero columns never panics.
    x.ensure_visible(0);
    assert_eq!(x.visible(0), "");
    let mut e = TextInput::new(4);
    e.ensure_visible(0);
    e.ensure_visible(1);
    assert_eq!(e.visible(5), "");
}

#[test]
fn random_edits_keep_every_invariant() {
    let alphabet = ['a', 'é', '€', '😀', ' ', 'z', '_', '-'];
    let mut s = 99u64;
    let mut x = TextInput::new(24);
    for _ in 0..50_000 {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let r = (s >> 33) as usize;
        let sh = r & 0x100 != 0;
        match r % 14 {
            0..=3 => {
                let _ = x.insert_char(alphabet[(r >> 4) % alphabet.len()]);
            }
            4 => {
                x.backspace();
            }
            5 => {
                x.delete();
            }
            6 => x.move_left(sh),
            7 => x.move_right(sh),
            8 => x.word_left(sh),
            9 => x.word_right(sh),
            10 => x.home(sh),
            11 => x.end(sh),
            12 => x.set_cursor_char((r >> 4) % 30, sh),
            _ => {
                if r & 0x200 != 0 {
                    x.select_all()
                }
            }
        }
        x.ensure_visible((r >> 12) % 9);
        check(&x);
        assert!(x.scroll() <= x.text().chars().count());
        let _ = x.visible((r >> 12) % 9);
    }
}
