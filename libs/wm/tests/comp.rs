use gfx::Canvas;
use wm::comp::*;
use wm::proto::*;
use wm::{Compositor, Part, Rect};

const A: ClientId = 1;
const B: ClientId = 2;

fn fb(c: &Compositor) -> Canvas<Vec<u32>> {
    let s = c.screen();
    Canvas::new(s.w as i32, s.h as i32, 0)
}

fn fnv(c: &Canvas<Vec<u32>>) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for p in &c.px {
        for b in p.to_le_bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    h
}

fn drain(c: &mut Compositor, who: ClientId) -> Vec<Event> {
    std::iter::from_fn(|| c.pop_event(who)).collect()
}

fn fill(c: &mut Compositor, who: ClientId, id: WindowId, color: u32) {
    let s = c.surface_mut(who, id).unwrap();
    let (w, h) = (s.w, s.h);
    s.rect(0, 0, w, h, color);
}

#[test]
fn screen_size_is_validated() {
    assert!(Compositor::new(31, 100).is_err());
    assert!(Compositor::new(100, 31).is_err());
    assert!(Compositor::new(MAX_SCREEN + 1, 100).is_err());
    assert!(Compositor::new(MIN_SCREEN, MAX_SCREEN).is_ok());
}

#[test]
fn window_size_limits() {
    let mut c = Compositor::new(200, 200).unwrap();
    for (w, h) in [
        (0, 10),
        (10, 0),
        (MAX_DIM + 1, 1),
        (1, MAX_DIM + 1),
        (MAX_DIM, MAX_DIM),
        (u32::MAX, u32::MAX),
    ] {
        assert_eq!(c.create(A, w, h, "t"), Err(WmError::BadSize), "{w}x{h}");
    }
    assert!(c.create(A, MAX_DIM, 1, "t").is_ok());
    assert_eq!(c.create(A, 10, 10, "bad\ntitle"), Err(WmError::BadTitle));
    assert_eq!(
        c.create(A, 10, 10, &"x".repeat(MAX_TITLE + 1)),
        Err(WmError::BadTitle)
    );
}

#[test]
fn window_count_limits_and_id_non_reuse() {
    let mut c = Compositor::new(200, 200).unwrap();
    let mut ids = vec![];
    for _ in 0..MAX_PER_CLIENT {
        ids.push(c.create(A, 8, 8, "a").unwrap());
    }
    assert_eq!(c.create(A, 8, 8, "a"), Err(WmError::TooManyWindows));
    assert!(c.create(B, 8, 8, "b").is_ok());
    c.handle(A, &Request::Close { id: ids[0] }).unwrap();
    let again = c.create(A, 8, 8, "a").unwrap();
    assert!(!ids.contains(&again), "ids are never reused");
    // Fill to the global cap with many clients.
    let mut n = c.z_order().len();
    let mut client = 100;
    while n < MAX_WINDOWS {
        c.create(client, 8, 8, "x").unwrap();
        client += 1;
        n += 1;
    }
    assert_eq!(c.create(999, 8, 8, "x"), Err(WmError::TooManyWindows));
}

#[test]
fn clients_cannot_touch_each_others_windows() {
    let mut c = Compositor::new(200, 200).unwrap();
    let a = c.create(A, 20, 20, "a").unwrap();
    let reqs = [
        Request::Resize { id: a, w: 5, h: 5 },
        Request::Damage {
            id: a,
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        },
        Request::Raise { id: a },
        Request::Lower { id: a },
        Request::Close { id: a },
        Request::SetTitle {
            id: a,
            title: "pwn",
        },
        Request::Move { id: a, x: 5, y: 5 },
    ];
    for r in reqs {
        assert_eq!(c.handle(B, &r), Err(WmError::NotOwner), "{r:?}");
    }
    assert_eq!(c.surface_mut(B, a).err(), Some(WmError::NotOwner));
    assert_eq!(
        c.handle(A, &Request::Close { id: 77 }),
        Err(WmError::NoSuchWindow)
    );
    assert_eq!(c.window_info(a).unwrap().title, "a");
    assert_eq!(c.window_info(a).unwrap().frame.w, 20);
}

#[test]
fn surface_writes_cannot_leave_the_window() {
    // A client draws far outside its own surface; neighbouring windows and the desktop are untouched.
    let mut c = Compositor::new(120, 120).unwrap();
    let a = c.create(A, 16, 16, "a").unwrap();
    let b = c.create(B, 16, 16, "b").unwrap();
    fill(&mut c, B, b, 0x00ff00);
    c.handle(
        B,
        &Request::Move {
            id: b,
            x: 60,
            y: 40,
        },
    )
    .unwrap();
    c.handle(
        A,
        &Request::Move {
            id: a,
            x: 10,
            y: 10,
        },
    )
    .unwrap();
    let mut f = fb(&c);
    c.render(&mut f).unwrap();
    let before = fnv(&f);
    {
        let s = c.surface_mut(A, a).unwrap();
        s.rect(-1000, -1000, 5000, 5000, 0xff0000);
        s.text(-5, -5, "overflow", 0xffffff, 40);
        s.rect(i32::MAX - 2, i32::MAX - 2, i32::MAX, i32::MAX, 0xff0000);
    }
    // B's pixels are intact.
    assert!(
        c.surface_mut(B, b)
            .unwrap()
            .px
            .iter()
            .all(|p| *p == 0x00ff00)
    );
    c.handle(
        A,
        &Request::Damage {
            id: a,
            x: 0,
            y: 0,
            w: 16,
            h: 16,
        },
    )
    .unwrap();
    c.render(&mut f).unwrap();
    assert_ne!(fnv(&f), before);
    // Everything outside A's frame is as before: B's client area still green.
    assert_eq!(f.get(65, 60), Some(0x00ff00));
    assert_eq!(f.get(2, 100), f.get(100, 100));
}

#[test]
fn damage_requests_are_bounds_checked() {
    let mut c = Compositor::new(200, 200).unwrap();
    let a = c.create(A, 20, 10, "a").unwrap();
    let bad = [
        (0, 0, 21, 1),
        (0, 0, 1, 11),
        (20, 0, 1, 1),
        (u32::MAX, 0, 1, 1),
        (1, 1, u32::MAX, 1),
        (u32::MAX, u32::MAX, u32::MAX, u32::MAX),
    ];
    for (x, y, w, h) in bad {
        assert_eq!(
            c.handle(A, &Request::Damage { id: a, x, y, w, h }),
            Err(WmError::BadRect),
            "{x} {y} {w} {h}"
        );
    }
    assert_eq!(
        c.handle(
            A,
            &Request::Damage {
                id: a,
                x: 20,
                y: 10,
                w: 0,
                h: 0
            }
        ),
        Ok(Reply::Ok)
    );
    assert_eq!(
        c.handle(
            A,
            &Request::Damage {
                id: a,
                x: 19,
                y: 9,
                w: 1,
                h: 1
            }
        ),
        Ok(Reply::Ok)
    );
}

#[test]
fn damage_after_render_covers_only_what_changed() {
    let mut c = Compositor::new(200, 200).unwrap();
    let a = c.create(A, 40, 40, "a").unwrap();
    let mut f = fb(&c);
    assert_eq!(c.render(&mut f).unwrap(), 200 * 200);
    assert!(c.damage().is_empty());
    c.handle(
        A,
        &Request::Damage {
            id: a,
            x: 2,
            y: 3,
            w: 5,
            h: 6,
        },
    )
    .unwrap();
    let info = c.window_info(a).unwrap();
    assert_eq!(
        c.damage().rects(),
        &[Rect::new(info.client.x + 2, info.client.y + 3, 5, 6)]
    );
    assert_eq!(c.render(&mut f).unwrap(), 30);
}

#[test]
fn partial_repaint_equals_full_repaint() {
    let mut c = Compositor::new(160, 120).unwrap();
    let a = c.create(A, 50, 30, "alpha").unwrap();
    let b = c.create(B, 40, 40, "beta").unwrap();
    fill(&mut c, A, a, 0xaa3333);
    fill(&mut c, B, b, 0x3333aa);
    let mut f = fb(&c);
    c.render(&mut f).unwrap();
    type Step = Box<dyn Fn(&mut Compositor)>;
    let steps: Vec<Step> = vec![
        Box::new(move |c| {
            let _ = c.handle(
                A,
                &Request::Move {
                    id: a,
                    x: 30,
                    y: 20,
                },
            );
        }),
        Box::new(move |c| {
            let _ = c.handle(B, &Request::Raise { id: b });
        }),
        Box::new(move |c| {
            let _ = c.handle(B, &Request::Lower { id: b });
        }),
        Box::new(move |c| {
            let _ = c.handle(
                A,
                &Request::Resize {
                    id: a,
                    w: 20,
                    h: 70,
                },
            );
        }),
        Box::new(move |c| {
            let _ = c.handle(
                A,
                &Request::SetTitle {
                    id: a,
                    title: "renamed",
                },
            );
        }),
        Box::new(|c| c.pointer(77, 66, 0)),
        Box::new(move |c| {
            let _ = c.handle(B, &Request::Close { id: b });
        }),
        Box::new(|c| c.pointer(500, 500, 0)),
    ];
    for (n, step) in steps.iter().enumerate() {
        step(&mut c);
        c.render(&mut f).unwrap();
        let mut full = fb(&c);
        c.damage_all();
        c.render(&mut full).unwrap();
        assert_eq!(fnv(&f), fnv(&full), "step {n}");
    }
}

#[test]
fn headless_scene_checksum_is_stable() {
    // The same scene the EL0 program wm-demo renders at boot; the checksum pins the compositor
    // output (layout, colours, text, cursor) so unintended rendering changes are caught.
    let fb = wm::scene::render_demo().unwrap();
    let blank = fb.px[120];
    assert!(
        fb.px.iter().filter(|p| **p != blank).count() > 3000,
        "scene is not blank"
    );
    assert_eq!(wm::scene::fnv1a(&fb), wm::scene::DEMO_CHECKSUM);
    assert_eq!(wm::scene::demo_checksum(), wm::scene::DEMO_CHECKSUM);
}

#[test]
fn focus_follows_creation_clicks_and_closing() {
    let mut c = Compositor::new(300, 200).unwrap();
    let a = c.create(A, 60, 40, "a").unwrap();
    assert_eq!(c.focused(), Some(a));
    assert_eq!(
        drain(&mut c, A),
        vec![Event::Focus {
            id: a,
            gained: true
        }]
    );
    let b = c.create(B, 60, 40, "b").unwrap();
    assert_eq!(c.focused(), Some(b));
    assert_eq!(
        drain(&mut c, A),
        vec![Event::Focus {
            id: a,
            gained: false
        }]
    );
    assert_eq!(
        drain(&mut c, B),
        vec![Event::Focus {
            id: b,
            gained: true
        }]
    );
    // Move b away, then click a's client area: a is raised and focused.
    c.handle(
        B,
        &Request::Move {
            id: b,
            x: 200,
            y: 100,
        },
    )
    .unwrap();
    let ia = c.window_info(a).unwrap();
    c.pointer(ia.client.x + 5, ia.client.y + 5, 1);
    c.pointer(ia.client.x + 5, ia.client.y + 5, 0);
    assert_eq!(c.focused(), Some(a));
    assert_eq!(c.z_order(), vec![b, a]);
    // Closing the focused window passes focus to the new top window.
    c.handle(A, &Request::Close { id: a }).unwrap();
    assert_eq!(c.focused(), Some(b));
    c.handle(B, &Request::Close { id: b }).unwrap();
    assert_eq!(c.focused(), None);
    assert!(!c.key(KeyCode::Char('x'), 0, true));
}

#[test]
fn keystrokes_go_only_to_the_focused_window() {
    let mut c = Compositor::new(300, 200).unwrap();
    let a = c.create(A, 60, 40, "a").unwrap();
    let b = c.create(B, 60, 40, "b").unwrap();
    drain(&mut c, A);
    drain(&mut c, B);
    assert!(c.key(KeyCode::Char('q'), MOD_SHIFT, true));
    assert_eq!(drain(&mut c, A), vec![]);
    assert_eq!(
        drain(&mut c, B),
        vec![Event::Key {
            id: b,
            key: KeyCode::Char('q'),
            mods: MOD_SHIFT,
            pressed: true
        }]
    );
    // Raising or lowering does not move focus; neither does a client's request.
    c.handle(A, &Request::Raise { id: a }).unwrap();
    assert_eq!(c.focused(), Some(b));
    c.key(KeyCode::Enter, 0, false);
    assert_eq!(drain(&mut c, A), vec![]);
    assert_eq!(drain(&mut c, B).len(), 1);
}

#[test]
fn z_order_requests_and_topmost_hit() {
    let mut c = Compositor::new(300, 200).unwrap();
    let a = c.create(A, 100, 100, "a").unwrap();
    let b = c.create(B, 100, 100, "b").unwrap();
    // b is cascaded 24px right/down of a, on top. A point inside both belongs to b.
    assert_eq!(c.z_order(), vec![a, b]);
    assert_eq!(c.window_at(50, 50), Some((b, Part::Client)));
    c.handle(A, &Request::Raise { id: a }).unwrap();
    assert_eq!(c.window_at(50, 50), Some((a, Part::Client)));
    c.handle(A, &Request::Lower { id: a }).unwrap();
    assert_eq!(c.z_order(), vec![a, b]);
    assert_eq!(c.window_at(299, 199), None);
    let ia = c.window_info(a).unwrap();
    assert_eq!(c.window_at(ia.frame.x, ia.frame.y), Some((a, Part::Title)));
    assert_eq!(
        c.window_at(ia.frame.x + 99, ia.frame.y),
        Some((a, Part::Close))
    );
}

#[test]
fn pointer_events_are_window_relative_and_captured() {
    let mut c = Compositor::new(300, 200).unwrap();
    let a = c.create(A, 100, 100, "a").unwrap();
    let b = c.create(B, 50, 50, "b").unwrap();
    c.handle(
        B,
        &Request::Move {
            id: b,
            x: 200,
            y: 100,
        },
    )
    .unwrap();
    drain(&mut c, A);
    drain(&mut c, B);
    let o = c.window_info(a).unwrap().client;
    c.pointer(o.x + 10, o.y + 20, 0);
    c.pointer(o.x + 10, o.y + 20, 1);
    // Drag outside the window and over b: A keeps receiving, with negative / large local coordinates.
    c.pointer(210, 120, 1);
    c.pointer(210, 120, 0);
    let ev = drain(&mut c, A);
    assert_eq!(
        ev,
        vec![
            Event::Pointer {
                id: a,
                kind: PointerKind::Move,
                x: 10,
                y: 20,
                buttons: 0
            },
            Event::Focus {
                id: a,
                gained: true
            },
            Event::Pointer {
                id: a,
                kind: PointerKind::Down,
                x: 10,
                y: 20,
                buttons: 1
            },
            Event::Pointer {
                id: a,
                kind: PointerKind::Move,
                x: 210 - o.x,
                y: 120 - o.y,
                buttons: 1
            },
            Event::Pointer {
                id: a,
                kind: PointerKind::Up,
                x: 210 - o.x,
                y: 120 - o.y,
                buttons: 0
            },
        ]
    );
    assert!(
        drain(&mut c, B)
            .iter()
            .all(|e| !matches!(e, Event::Pointer { .. }))
    );
    // After release, moves over b go to b.
    c.pointer(220, 140, 0);
    assert!(matches!(
        drain(&mut c, B).last(),
        Some(Event::Pointer {
            kind: PointerKind::Move,
            ..
        })
    ));
}

#[test]
fn pointer_moves_are_coalesced_and_queues_are_bounded() {
    let mut c = Compositor::new(300, 200).unwrap();
    let a = c.create(A, 200, 150, "a").unwrap();
    drain(&mut c, A);
    let o = c.window_info(a).unwrap().client;
    for i in 0..500 {
        c.pointer(o.x + 1 + i % 100, o.y + 1, 0);
    }
    let ev = drain(&mut c, A);
    assert_eq!(ev.len(), 1, "moves coalesce");
    assert_eq!(c.dropped_events(A), 0);
    // Alternating keys fill the queue; the compositor keeps working and counts what it dropped.
    for _ in 0..(MAX_QUEUE + 10) {
        assert!(c.key(KeyCode::Char('x'), 0, true));
    }
    assert_eq!(c.dropped_events(A), 10);
    assert_eq!(drain(&mut c, A).len(), MAX_QUEUE);
    c.pointer(5, 5, 0);
    assert!(c.create(B, 10, 10, "b").is_ok());
}

#[test]
fn title_bar_drag_moves_and_clamps() {
    let mut c = Compositor::new(200, 100).unwrap();
    let a = c.create(A, 80, 40, "a").unwrap();
    let f = c.window_info(a).unwrap().frame;
    c.pointer(f.x + 5, f.y + 5, 1);
    c.pointer(f.x + 55, f.y + 35, 1);
    let g = c.window_info(a).unwrap().frame;
    assert_eq!((g.x, g.y), (f.x + 50, f.y + 30));
    // Drag far past every edge: the title bar stays reachable.
    c.pointer(i32::MAX, i32::MAX, 1);
    let g = c.window_info(a).unwrap().frame;
    assert!(g.x <= 200 - 16 && g.y <= 100 - TITLE_H as i32);
    c.pointer(i32::MIN, i32::MIN, 1);
    let g = c.window_info(a).unwrap().frame;
    assert!(g.right() >= 16 && g.y == 0);
    c.pointer(i32::MIN, i32::MIN, 0);
    // The drag ended: moving does nothing to the window.
    c.pointer(100, 50, 0);
    assert_eq!(c.window_info(a).unwrap().frame, g);
}

#[test]
fn close_box_requests_close_without_closing() {
    let mut c = Compositor::new(200, 100).unwrap();
    let a = c.create(A, 80, 40, "a").unwrap();
    drain(&mut c, A);
    let f = c.window_info(a).unwrap().frame;
    c.pointer(f.x + 75, f.y + 3, 1);
    c.pointer(f.x + 75, f.y + 3, 0);
    assert_eq!(drain(&mut c, A), vec![Event::CloseRequested { id: a }]);
    assert!(c.window_info(a).is_some());
}

#[test]
fn move_request_keeps_title_bar_reachable() {
    let mut c = Compositor::new(200, 100).unwrap();
    let a = c.create(A, 80, 40, "a").unwrap();
    for (x, y) in [
        (200, 0),
        (i32::MAX, 0),
        (-80, 0),
        (i32::MIN, 0),
        (0, -1),
        (0, 85),
        (0, i32::MAX),
        (0, i32::MIN),
    ] {
        assert_eq!(
            c.handle(A, &Request::Move { id: a, x, y }),
            Err(WmError::OffScreen),
            "{x},{y}"
        );
    }
    for (x, y) in [(184, 0), (-64, 84), (0, 0)] {
        assert_eq!(
            c.handle(A, &Request::Move { id: a, x, y }),
            Ok(Reply::Ok),
            "{x},{y}"
        );
    }
}

#[test]
fn tiny_windows_work() {
    let mut c = Compositor::new(100, 100).unwrap();
    let a = c.create(A, 1, 1, "").unwrap();
    let mut f = fb(&c);
    c.render(&mut f).unwrap();
    assert_eq!(
        c.window_info(a).unwrap().frame,
        Rect::new(8, 8, 1, 1 + TITLE_H)
    );
    assert_eq!(
        c.handle(A, &Request::Move { id: a, x: 99, y: 0 }),
        Ok(Reply::Ok)
    );
    assert_eq!(
        c.handle(
            A,
            &Request::Move {
                id: a,
                x: 100,
                y: 0
            }
        ),
        Err(WmError::OffScreen)
    );
    let g = c.window_info(a).unwrap().frame;
    c.pointer(g.x, g.y, 1);
    c.pointer(0, 0, 1);
    assert!(c.window_info(a).unwrap().frame.right() >= 1);
}

#[test]
fn resize_replaces_the_surface_and_validates() {
    let mut c = Compositor::new(200, 100).unwrap();
    let a = c.create(A, 20, 20, "a").unwrap();
    fill(&mut c, A, a, 0x123456);
    assert_eq!(
        c.handle(A, &Request::Resize { id: a, w: 0, h: 5 }),
        Err(WmError::BadSize)
    );
    assert_eq!(c.window_info(a).unwrap().frame.w, 20);
    assert_eq!(c.surface_mut(A, a).unwrap().px[0], 0x123456);
    assert_eq!(
        c.handle(
            A,
            &Request::Resize {
                id: a,
                w: 30,
                h: 10
            }
        ),
        Ok(Reply::Ok)
    );
    let s = c.surface_mut(A, a).unwrap();
    assert_eq!((s.w, s.h, s.px.len()), (30, 10, 300));
    assert!(s.px.iter().all(|p| *p == 0));
}

#[test]
fn disconnect_removes_windows_queues_and_grabs() {
    let mut c = Compositor::new(200, 100).unwrap();
    let a = c.create(A, 80, 40, "a").unwrap();
    let b = c.create(B, 20, 20, "b").unwrap();
    c.handle(
        B,
        &Request::Move {
            id: b,
            x: 150,
            y: 50,
        },
    )
    .unwrap();
    let f = c.window_info(a).unwrap().frame;
    c.pointer(f.x + 5, f.y + 5, 1);
    c.disconnect(A);
    assert_eq!(c.z_order(), vec![b]);
    assert_eq!(c.focused(), Some(b));
    assert_eq!(c.pop_event(A), None);
    // The dead window's drag is gone; moving the pointer neither panics nor moves b.
    c.pointer(60, 60, 1);
    c.pointer(60, 60, 0);
    assert_eq!(c.window_info(b).unwrap().frame.x, 150);
    c.disconnect(A);
    c.disconnect(77);
}

#[test]
fn render_rejects_a_framebuffer_of_the_wrong_size() {
    let mut c = Compositor::new(64, 64).unwrap();
    let mut f = Canvas::new(63, 64, 0);
    assert_eq!(c.render(&mut f), Err(WmError::BadSize));
}

#[test]
fn window_geometry_never_overflows_at_extremes() {
    let mut c = Compositor::new(MAX_SCREEN, MAX_SCREEN).unwrap();
    let a = c.create(A, MAX_DIM, 1024, "big").unwrap();
    c.handle(
        A,
        &Request::Move {
            id: a,
            x: MAX_SCREEN as i32 - 16,
            y: MAX_SCREEN as i32 - TITLE_H as i32,
        },
    )
    .unwrap();
    c.pointer(i32::MAX, i32::MAX, 0);
    assert_eq!(
        c.pointer_pos(),
        (MAX_SCREEN as i32 - 1, MAX_SCREEN as i32 - 1)
    );
    assert!(
        c.window_at(MAX_SCREEN as i32 - 1, MAX_SCREEN as i32 - 1)
            .is_some()
    );
}

#[test]
fn cascade_keeps_every_title_bar_reachable_on_a_small_screen() {
    let mut c = Compositor::new(MIN_SCREEN, MIN_SCREEN).unwrap();
    for n in 0..MAX_PER_CLIENT {
        let id = c.create(A, 20, 10, "w").unwrap();
        let f = c.window_info(id).unwrap().frame;
        assert!(
            f.y >= 0 && f.y <= MIN_SCREEN as i32 - TITLE_H as i32,
            "window {n}: {f:?}"
        );
        assert!(
            f.x as i64 <= MIN_SCREEN as i64 - 16 && f.right() >= 16,
            "window {n}: {f:?}"
        );
        let (x, y) = (f.x, f.y);
        assert_eq!(c.handle(A, &Request::Move { id, x, y }), Ok(Reply::Ok));
    }
    let mut d = Compositor::new(200, 100).unwrap();
    for _ in 0..6 {
        let id = d.create(A, 8, 8, "w").unwrap();
        let f = d.window_info(id).unwrap().frame;
        assert!(f.y <= 100 - TITLE_H as i32);
        assert!(d.window_at(f.x, f.y).is_some());
    }
}

#[test]
fn shrinking_a_window_keeps_its_title_bar_reachable() {
    let mut c = Compositor::new(200, 100).unwrap();
    let a = c.create(A, 80, 40, "a").unwrap();
    assert_eq!(
        c.handle(
            A,
            &Request::Move {
                id: a,
                x: -64,
                y: 0
            }
        ),
        Ok(Reply::Ok)
    );
    assert_eq!(
        c.handle(
            A,
            &Request::Resize {
                id: a,
                w: 10,
                h: 10
            }
        ),
        Ok(Reply::Ok)
    );
    let f = c.window_info(a).unwrap().frame;
    assert!(f.right() >= 10, "{f:?}");
    assert!(c.window_at(f.x, f.y).is_some());
    // And a grow at the right edge does not push the origin off either.
    assert_eq!(
        c.handle(
            A,
            &Request::Move {
                id: a,
                x: 190,
                y: 84
            }
        ),
        Ok(Reply::Ok)
    );
    assert_eq!(
        c.handle(
            A,
            &Request::Resize {
                id: a,
                w: 100,
                h: 5
            }
        ),
        Ok(Reply::Ok)
    );
    let f = c.window_info(a).unwrap().frame;
    assert!(f.x <= 200 - 16 && f.y <= 100 - TITLE_H as i32, "{f:?}");
}

#[test]
fn titles_are_validated_on_create_and_set_title() {
    let mut c = Compositor::new(200, 100).unwrap();
    assert_eq!(c.create(A, 8, 8, "a\nb"), Err(WmError::BadTitle));
    assert_eq!(
        c.create(A, 8, 8, &"x".repeat(MAX_TITLE + 1)),
        Err(WmError::BadTitle)
    );
    let a = c.create(A, 8, 8, "ok").unwrap();
    for t in ["a\0b", "\u{7f}", "\u{85}"] {
        assert_eq!(
            c.handle(A, &Request::SetTitle { id: a, title: t }),
            Err(WmError::BadTitle)
        );
    }
    let long = "y".repeat(MAX_TITLE + 1);
    assert_eq!(
        c.handle(
            A,
            &Request::SetTitle {
                id: a,
                title: &long
            }
        ),
        Err(WmError::BadTitle)
    );
    assert_eq!(c.window_info(a).unwrap().title, "ok");
    assert_eq!(
        c.handle(
            A,
            &Request::SetTitle {
                id: a,
                title: "new"
            }
        ),
        Ok(Reply::Ok)
    );
    assert_eq!(c.window_info(a).unwrap().title, "new");
}
