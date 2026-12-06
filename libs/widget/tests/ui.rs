use gfx::Canvas;
use widget::TextInput;
use widget::ui::{Kind, Ui, UiError, UiEvent, Widget};
use wm::Rect;
use wm::proto::{Event, KeyCode, MOD_ALT, MOD_CTRL, MOD_SHIFT, PointerKind};

fn w(id: u32, x: i32, kind: Kind) -> Widget {
    Widget {
        id,
        rect: Rect::new(x, 0, 80, 20),
        kind,
        enabled: true,
    }
}

fn ui() -> Ui {
    let mut ui = Ui::new();
    ui.add(w(1, 0, Kind::Label("name".into()))).unwrap();
    ui.add(w(2, 100, Kind::Button("OK".into()))).unwrap();
    ui.add(w(
        3,
        200,
        Kind::Check {
            label: "on".into(),
            checked: false,
        },
    ))
    .unwrap();
    ui.add(w(4, 300, Kind::Text(TextInput::new(10)))).unwrap();
    ui
}

fn click(ui: &mut Ui, x: i32, y: i32) -> Option<UiEvent> {
    ui.pointer(PointerKind::Down, x, y);
    ui.pointer(PointerKind::Up, x, y)
}

fn type_str(ui: &mut Ui, s: &str) -> Vec<Option<UiEvent>> {
    s.chars()
        .map(|c| ui.key(KeyCode::Char(c), 0, true))
        .collect()
}

#[test]
fn add_rejects_duplicates_and_overflow() {
    let mut u = ui();
    assert_eq!(
        u.add(w(2, 0, Kind::Label("x".into()))),
        Err(UiError::DuplicateId)
    );
    let mut big = Ui::new();
    for i in 0..widget::ui::MAX_WIDGETS as u32 {
        big.add(w(i, 0, Kind::Label(String::new()))).unwrap();
    }
    assert_eq!(
        big.add(w(9999, 0, Kind::Label(String::new()))),
        Err(UiError::Full)
    );
    assert_eq!(u.remove(77), Err(UiError::NoSuchWidget));
    assert_eq!(u.set_enabled(77, true), Err(UiError::NoSuchWidget));
    assert_eq!(u.set_rect(77, Rect::default()), Err(UiError::NoSuchWidget));
}

#[test]
fn button_click_needs_press_and_release_on_it() {
    let mut u = ui();
    assert_eq!(click(&mut u, 110, 5), Some(UiEvent::Clicked(2)));
    assert_eq!(u.focused(), Some(2));
    // Press, drag off, release: no click.
    u.pointer(PointerKind::Down, 110, 5);
    assert_eq!(u.pointer(PointerKind::Up, 500, 5), None);
    // Release without a press, and press on a label: nothing.
    assert_eq!(u.pointer(PointerKind::Up, 110, 5), None);
    assert_eq!(click(&mut u, 10, 5), None);
    assert_eq!(click(&mut u, 110, 25), None, "below the widget");
    assert_eq!(click(&mut u, -5, -5), None);
}

#[test]
fn disabled_widgets_ignore_input_and_focus() {
    let mut u = ui();
    u.set_enabled(2, false).unwrap();
    assert_eq!(click(&mut u, 110, 5), None);
    assert_eq!(u.focused(), None);
    u.key(KeyCode::Tab, 0, true);
    assert_eq!(u.focused(), Some(3));
    // Disabling mid-press cancels it.
    u.set_enabled(2, true).unwrap();
    u.pointer(PointerKind::Down, 110, 5);
    u.set_enabled(2, false).unwrap();
    u.set_enabled(2, true).unwrap();
    assert_eq!(u.pointer(PointerKind::Up, 110, 5), None);
}

#[test]
fn keyboard_activation_and_tab_order() {
    let mut u = ui();
    u.key(KeyCode::Tab, 0, true);
    assert_eq!(u.focused(), Some(2));
    assert_eq!(u.key(KeyCode::Enter, 0, true), Some(UiEvent::Clicked(2)));
    assert_eq!(
        u.key(KeyCode::Enter, 0, false),
        None,
        "releases are ignored"
    );
    assert_eq!(u.key(KeyCode::Char('x'), 0, true), None);
    u.key(KeyCode::Tab, 0, true);
    assert_eq!(
        u.key(KeyCode::Char(' '), 0, true),
        Some(UiEvent::Toggled(3, true))
    );
    assert_eq!(
        u.key(KeyCode::Enter, 0, true),
        Some(UiEvent::Toggled(3, false))
    );
    u.key(KeyCode::Tab, 0, true);
    assert_eq!(u.focused(), Some(4));
    u.key(KeyCode::Tab, 0, true);
    assert_eq!(
        u.focused(),
        Some(2),
        "wraps; the label is not in the tab order"
    );
    u.key(KeyCode::Tab, MOD_SHIFT, true);
    assert_eq!(u.focused(), Some(4));
    assert_eq!(click(&mut u, 205, 5), Some(UiEvent::Toggled(3, true)));
}

#[test]
fn text_field_typing_editing_and_limits() {
    let mut u = ui();
    click(&mut u, 305, 5);
    assert_eq!(u.focused(), Some(4));
    assert_eq!(type_str(&mut u, "hi")[1], Some(UiEvent::TextChanged(4)));
    assert_eq!(u.text(4).unwrap().text(), "hi");
    assert_eq!(
        u.key(KeyCode::Backspace, 0, true),
        Some(UiEvent::TextChanged(4))
    );
    assert_eq!(
        u.key(KeyCode::Backspace, 0, true),
        Some(UiEvent::TextChanged(4))
    );
    assert_eq!(
        u.key(KeyCode::Backspace, 0, true),
        None,
        "nothing left to delete"
    );
    type_str(&mut u, "0123456789");
    assert_eq!(
        u.key(KeyCode::Char('x'), 0, true),
        Some(UiEvent::Rejected(4))
    );
    assert_eq!(u.text(4).unwrap().text(), "0123456789");
    assert_eq!(u.key(KeyCode::Enter, 0, true), Some(UiEvent::Submitted(4)));
    // Ctrl/Alt chords do not insert text; Ctrl+A selects all and typing replaces.
    assert_eq!(u.key(KeyCode::Char('x'), MOD_CTRL, true), None);
    assert_eq!(u.key(KeyCode::Char('x'), MOD_ALT, true), None);
    assert_eq!(u.text(4).unwrap().text(), "0123456789");
    u.key(KeyCode::Char('a'), MOD_CTRL, true);
    assert_eq!(
        u.key(KeyCode::Char('Z'), MOD_SHIFT, true),
        Some(UiEvent::TextChanged(4))
    );
    assert_eq!(u.text(4).unwrap().text(), "Z");
    u.key(KeyCode::Left, 0, true);
    u.key(KeyCode::Delete, 0, true);
    assert_eq!(u.text(4).unwrap().text(), "");
    assert_eq!(u.key(KeyCode::Up, 0, true), None);
}

#[test]
fn clicking_in_a_text_field_places_the_caret() {
    let mut u = ui();
    click(&mut u, 305, 5);
    type_str(&mut u, "abcdef");
    click(&mut u, 300 + 3 + 16 + 1, 5); // column 2
    assert_eq!(u.text(4).unwrap().cursor(), 2);
    click(&mut u, 300 + 79, 5);
    assert_eq!(
        u.text(4).unwrap().cursor(),
        6,
        "past the end clamps to the end"
    );
    click(&mut u, 300, 5);
    assert_eq!(
        u.text(4).unwrap().cursor(),
        0,
        "left of the text area clamps to column 0"
    );
}

#[test]
fn narrow_text_field_scrolls_with_the_caret() {
    let mut u = Ui::new();
    u.add(Widget {
        id: 1,
        rect: Rect::new(0, 0, 6 + 8 * 4, 14),
        kind: Kind::Text(TextInput::new(32)),
        enabled: true,
    })
    .unwrap();
    click(&mut u, 5, 5);
    type_str(&mut u, "abcdefgh");
    assert_eq!(u.text(1).unwrap().visible(4), "fgh");
    u.key(KeyCode::Home, 0, true);
    assert_eq!(u.text(1).unwrap().visible(4), "abcd");
    // A zero-width field never panics.
    u.set_rect(1, Rect::new(0, 0, 0, 0)).unwrap();
    u.key(KeyCode::End, 0, true);
    u.key(KeyCode::Char('x'), 0, true);
}

#[test]
fn window_events_are_routed_and_others_ignored() {
    let mut u = ui();
    let down = Event::Pointer {
        id: 1,
        kind: PointerKind::Down,
        x: 110,
        y: 5,
        buttons: 1,
    };
    let up = Event::Pointer {
        id: 1,
        kind: PointerKind::Up,
        x: 110,
        y: 5,
        buttons: 0,
    };
    assert_eq!(u.handle_event(&down), None);
    assert_eq!(u.handle_event(&up), Some(UiEvent::Clicked(2)));
    assert_eq!(
        u.handle_event(&Event::Focus {
            id: 1,
            gained: true
        }),
        None
    );
    assert_eq!(u.handle_event(&Event::CloseRequested { id: 1 }), None);
    let k = Event::Key {
        id: 1,
        key: KeyCode::Enter,
        mods: 0,
        pressed: true,
    };
    assert_eq!(u.handle_event(&k), Some(UiEvent::Clicked(2)));
}

#[test]
fn removing_a_widget_clears_pressed_and_focus() {
    let mut u = ui();
    u.pointer(PointerKind::Down, 110, 5);
    u.remove(2).unwrap();
    assert_eq!(u.pointer(PointerKind::Up, 110, 5), None);
    assert_eq!(u.focused(), Some(3));
    assert!(u.widget(2).is_none());
}

#[test]
fn drawing_stays_inside_widget_rects() {
    let mut u = Ui::new();
    u.add(Widget {
        id: 1,
        rect: Rect::new(10, 10, 60, 14),
        kind: Kind::Button("a very long label".into()),
        enabled: true,
    })
    .unwrap();
    u.add(Widget {
        id: 2,
        rect: Rect::new(10, 30, 60, 14),
        kind: Kind::Text({
            let mut t = TextInput::new(64);
            t.set_text("the quick brown fox jumps").unwrap();
            t.select_all();
            t
        }),
        enabled: true,
    })
    .unwrap();
    u.add(Widget {
        id: 3,
        rect: Rect::new(10, 50, 60, 14),
        kind: Kind::Check {
            label: "wide check label".into(),
            checked: true,
        },
        enabled: false,
    })
    .unwrap();
    u.add(Widget {
        id: 4,
        rect: Rect::new(-20, -20, 40, 30),
        kind: Kind::Label("clipped at the corner".into()),
        enabled: true,
    })
    .unwrap();
    u.add(Widget {
        id: 5,
        rect: Rect::new(i32::MAX - 3, i32::MAX - 3, u32::MAX, u32::MAX),
        kind: Kind::Button("far".into()),
        enabled: true,
    })
    .unwrap();
    u.add(Widget {
        id: 6,
        rect: Rect::new(0, 0, 0, 0),
        kind: Kind::Text(TextInput::new(4)),
        enabled: true,
    })
    .unwrap();
    u.set_focus(2).unwrap();
    let mut fb = Canvas::new(100, 100, 0);
    fb.rect(0, 0, 100, 100, 0x123456);
    u.draw(&mut fb);
    // Pixels outside every widget rectangle are untouched.
    let inside = |x: i32, y: i32| {
        u.widget(1).unwrap().rect.contains_point(x, y)
            || u.widget(2).unwrap().rect.contains_point(x, y)
            || u.widget(3).unwrap().rect.contains_point(x, y)
            || u.widget(4).unwrap().rect.contains_point(x, y)
    };
    let mut changed = 0;
    for y in 0..100 {
        for x in 0..100 {
            let p = fb.get(x, y).unwrap();
            if !inside(x, y) {
                assert_eq!(p, 0x123456, "stray pixel at {x},{y}");
            } else if p != 0x123456 {
                changed += 1;
            }
        }
    }
    assert!(changed > 200);
}

#[test]
fn drawing_at_extreme_coordinates_does_not_overflow() {
    let mut u = Ui::new();
    let far = |id, kind| Widget {
        id,
        rect: Rect::new(i32::MAX - 3, i32::MAX - 3, u32::MAX, u32::MAX),
        kind,
        enabled: true,
    };
    let near_min = |id, kind| Widget {
        id,
        rect: Rect::new(i32::MIN, i32::MIN, u32::MAX, u32::MAX),
        kind,
        enabled: true,
    };
    let mut t = TextInput::new(32);
    t.set_text("abcdef").unwrap();
    t.select_all();
    u.add(far(
        1,
        Kind::Check {
            label: "far".into(),
            checked: true,
        },
    ))
    .unwrap();
    u.add(far(2, Kind::Text(t.clone()))).unwrap();
    u.add(far(3, Kind::Button("far".into()))).unwrap();
    u.add(far(4, Kind::Label("far".into()))).unwrap();
    u.add(near_min(
        5,
        Kind::Check {
            label: "min".into(),
            checked: true,
        },
    ))
    .unwrap();
    u.add(near_min(6, Kind::Text(t))).unwrap();
    u.add(near_min(7, Kind::Button("min".into()))).unwrap();
    u.add(Widget {
        id: 8,
        rect: Rect::new(0, 0, 0x8000_0000, 0x8000_0000),
        kind: Kind::Button("half".into()),
        enabled: true,
    })
    .unwrap();
    u.set_focus(2).unwrap();
    let mut fb = Canvas::new(40, 40, 0);
    u.draw(&mut fb);
    u.set_focus(6).unwrap();
    u.draw(&mut fb);
}
