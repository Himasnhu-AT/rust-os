use widget::focus::{FocusError, FocusRing};
use widget::hit::{HitItem, hit_test};
use widget::layout::{Axis, Item, linear};
use wm::Rect;

fn it(min: u32, flex: u32) -> Item {
    Item { min, flex }
}

#[test]
fn row_distributes_flex_with_remainder_to_first() {
    let r = linear(
        Rect::new(10, 20, 100, 30),
        Axis::Row,
        &[it(10, 0), it(0, 1), it(0, 2)],
        5,
        0,
    );
    // 100 - 10 - 2*5 = 80 free; shares 26 and 53, one leftover pixel to the first flexible item.
    assert_eq!(r[0], Rect::new(10, 20, 10, 30));
    assert_eq!(r[1], Rect::new(25, 20, 27, 30));
    assert_eq!(r[2], Rect::new(57, 20, 53, 30));
    assert_eq!(r[2].right(), 110);
}

#[test]
fn column_with_padding_and_no_flex() {
    let r = linear(
        Rect::new(0, 0, 50, 100),
        Axis::Column,
        &[it(10, 0), it(20, 0)],
        2,
        4,
    );
    assert_eq!(r[0], Rect::new(4, 4, 42, 10));
    assert_eq!(r[1], Rect::new(4, 16, 42, 20));
}

#[test]
fn overfull_layout_clips_instead_of_overflowing() {
    let area = Rect::new(0, 0, 25, 10);
    let r = linear(
        area,
        Axis::Row,
        &[it(10, 0), it(10, 0), it(10, 0), it(10, 1)],
        0,
        0,
    );
    assert_eq!(r[0], Rect::new(0, 0, 10, 10));
    assert_eq!(r[1], Rect::new(10, 0, 10, 10));
    assert_eq!(r[2], Rect::new(20, 0, 5, 10));
    assert!(r[3].is_empty());
    for x in &r {
        assert!(x.is_empty() || area.contains_rect(x));
    }
}

#[test]
fn degenerate_inputs() {
    assert!(linear(Rect::new(0, 0, 10, 10), Axis::Row, &[], 3, 1).is_empty());
    // Padding bigger than the area, empty area, huge gaps and sizes.
    for r in linear(
        Rect::new(5, 5, 10, 10),
        Axis::Row,
        &[it(3, 1), it(3, 1)],
        0,
        100,
    ) {
        assert!(r.is_empty());
    }
    for r in linear(Rect::new(5, 5, 0, 0), Axis::Column, &[it(3, 1)], 0, 0) {
        assert!(r.is_empty());
    }
    let area = Rect::new(0, 0, 100, 10);
    let r = linear(
        area,
        Axis::Row,
        &[it(u32::MAX, 1), it(u32::MAX, 1)],
        u32::MAX,
        u32::MAX / 2,
    );
    assert!(r.iter().all(|x| x.is_empty() || area.contains_rect(x)));
    let r = linear(
        area,
        Axis::Row,
        &[it(60, 0), it(0, u32::MAX), it(0, u32::MAX)],
        0,
        0,
    );
    assert_eq!(r[0].w + r[1].w + r[2].w, 100);
}

#[test]
fn extreme_area_is_clipped_to_i32_space() {
    let area = Rect::new(i32::MAX - 10, i32::MAX - 10, u32::MAX, u32::MAX);
    let r = linear(area, Axis::Row, &[it(5, 1), it(5, 1)], 0, 0);
    for x in &r {
        assert!(x.right() <= i32::MAX as i64 && x.bottom() <= i32::MAX as i64);
    }
    let r = linear(
        Rect::new(i32::MIN, i32::MIN, u32::MAX, u32::MAX),
        Axis::Column,
        &[it(1, 1)],
        0,
        0,
    );
    assert_eq!(r[0].x, i32::MIN);
}

#[test]
fn layout_properties_hold_for_random_inputs() {
    let mut s = 5u64;
    let mut n = || {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (s >> 33) as u32
    };
    for _ in 0..5000 {
        let area = Rect::new(n() as i32 % 100, n() as i32 % 100, n() % 120, n() % 120);
        let count = n() % 6;
        let items: Vec<Item> = (0..count).map(|_| it(n() % 40, n() % 4)).collect();
        let axis = if n() % 2 == 0 {
            Axis::Row
        } else {
            Axis::Column
        };
        let (gap, pad) = (n() % 8, n() % 10);
        let out = linear(area, axis, &items, gap, pad);
        assert_eq!(out.len(), items.len());
        let mut prev_end = i64::MIN;
        for r in &out {
            if r.is_empty() {
                continue;
            }
            assert!(area.contains_rect(r));
            let (start, end) = if axis == Axis::Row {
                (r.left(), r.right())
            } else {
                (r.top(), r.bottom())
            };
            assert!(start >= prev_end, "items overlap");
            prev_end = end;
        }
    }
}

#[test]
fn focus_ring_wraps_and_skips_disabled() {
    let mut f = FocusRing::new();
    assert_eq!(
        (f.focus_next(), f.focus_prev(), f.current()),
        (None, None, None)
    );
    for id in [10, 20, 30] {
        f.add(id).unwrap();
    }
    assert_eq!(f.add(20), Err(FocusError::Duplicate));
    assert_eq!(f.focus_next(), Some(10));
    assert_eq!(f.focus_next(), Some(20));
    f.set_enabled(30, false).unwrap();
    assert_eq!(f.focus_next(), Some(10));
    assert_eq!(f.focus_prev(), Some(20));
    assert_eq!(f.focus_prev(), Some(10));
    f.clear();
    assert_eq!(f.focus_prev(), Some(20));
    assert_eq!(f.focus(30), Err(FocusError::Disabled));
    assert_eq!(f.focus(99), Err(FocusError::NoSuchId));
    assert_eq!(f.current(), Some(20));
}

#[test]
fn focus_ring_single_and_all_disabled() {
    let mut f = FocusRing::new();
    f.add(1).unwrap();
    assert_eq!(f.focus_next(), Some(1));
    assert_eq!(f.focus_next(), Some(1));
    assert_eq!(f.focus_prev(), Some(1));
    f.set_enabled(1, false).unwrap();
    assert_eq!(f.current(), None);
    assert_eq!(f.focus_next(), None);
    assert_eq!(f.focus_prev(), None);
    f.set_enabled(1, true).unwrap();
    assert_eq!(f.focus_next(), Some(1));
}

#[test]
fn focus_moves_on_when_the_focused_widget_goes_away() {
    let mut f = FocusRing::new();
    for id in 1..=4 {
        f.add(id).unwrap();
    }
    f.focus(2).unwrap();
    f.set_enabled(2, false).unwrap();
    assert_eq!(f.current(), Some(3));
    f.remove(3).unwrap();
    assert_eq!(f.current(), Some(4));
    f.remove(4).unwrap();
    assert_eq!(f.current(), Some(1), "wraps to the first enabled");
    f.remove(1).unwrap();
    assert_eq!(f.current(), None);
    assert_eq!(f.remove(1), Err(FocusError::NoSuchId));
    // Removing an item before the focused one keeps the focus on the same widget.
    let mut g = FocusRing::new();
    for id in 1..=3 {
        g.add(id).unwrap();
    }
    g.focus(3).unwrap();
    g.remove(1).unwrap();
    assert_eq!(g.current(), Some(3));
    assert_eq!(g.set_enabled(42, true), Err(FocusError::NoSuchId));
}

#[test]
fn hit_test_topmost_clip_and_disabled() {
    let items = [
        HitItem {
            id: 1,
            rect: Rect::new(0, 0, 100, 100),
            clip: None,
            enabled: true,
        },
        HitItem {
            id: 2,
            rect: Rect::new(10, 10, 50, 50),
            clip: None,
            enabled: true,
        },
        HitItem {
            id: 3,
            rect: Rect::new(40, 40, 50, 50),
            clip: Some(Rect::new(0, 0, 60, 60)),
            enabled: true,
        },
    ];
    assert_eq!(hit_test(&items, 5, 5), Some(1));
    assert_eq!(hit_test(&items, 20, 20), Some(2));
    assert_eq!(hit_test(&items, 50, 50), Some(3));
    assert_eq!(
        hit_test(&items, 70, 70),
        Some(1),
        "outside item 3's clip falls through to what is below"
    );
    assert_eq!(hit_test(&items, 100, 100), None);
    assert_eq!(hit_test(&items, -1, 0), None);
    let mut d = items;
    d[2].enabled = false;
    assert_eq!(
        hit_test(&d, 50, 50),
        None,
        "a disabled widget swallows the click"
    );
    assert_eq!(hit_test(&[], 0, 0), None);
    let empty = [HitItem {
        id: 9,
        rect: Rect::new(0, 0, 0, 5),
        clip: None,
        enabled: true,
    }];
    assert_eq!(hit_test(&empty, 0, 0), None);
    let far = [HitItem {
        id: 9,
        rect: Rect::new(i32::MAX, i32::MAX, u32::MAX, u32::MAX),
        clip: None,
        enabled: true,
    }];
    assert_eq!(hit_test(&far, i32::MAX, i32::MAX), Some(9));
}

#[test]
fn huge_padding_near_the_coordinate_limit_stays_representable() {
    let area = Rect::new(i32::MAX - 5, i32::MAX - 5, 100, 100);
    for pad in [0, 1, 5, 6, 1000, u32::MAX] {
        for axis in [Axis::Row, Axis::Column] {
            for r in linear(area, axis, &[it(3, 1), it(3, 0)], 1, pad) {
                assert!(r.right() <= i32::MAX as i64 && r.bottom() <= i32::MAX as i64);
                assert!(
                    r.x >= area.x && r.y >= area.y,
                    "origin must not wrap: {r:?}"
                );
            }
        }
    }
}
