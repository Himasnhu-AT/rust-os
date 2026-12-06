use wm::{Rect, Region};

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn rect(&mut self, span: u32) -> Rect {
        Rect::new(
            (self.next() % (span + 8)) as i32 - 4,
            (self.next() % (span + 8)) as i32 - 4,
            self.next() % (span / 2 + 2),
            self.next() % (span / 2 + 2),
        )
    }
}

fn covers(r: &Rect, x: i32, y: i32) -> bool {
    r.contains_point(x, y)
}

#[test]
fn empty_rects_contain_and_intersect_nothing() {
    let e = Rect::new(5, 5, 0, 10);
    let f = Rect::new(0, 0, 100, 100);
    assert!(e.is_empty());
    assert!(!e.contains_point(5, 5));
    assert_eq!(e.intersect(&f), None);
    assert_eq!(f.intersect(&e), None);
    assert!(f.contains_rect(&e));
    assert!(!e.contains_rect(&f));
}

#[test]
fn extreme_rects_do_not_overflow() {
    let big = Rect::new(i32::MIN, i32::MIN, u32::MAX, u32::MAX);
    let far = Rect::new(i32::MAX, i32::MAX, u32::MAX, u32::MAX);
    assert_eq!(big.right(), i32::MIN as i64 + u32::MAX as i64);
    assert!(far.right() > i32::MAX as i64);
    assert_eq!(big.intersect(&far), None);
    assert!(far.contains_point(i32::MAX, i32::MAX));
    assert!(big.contains_point(i32::MIN, i32::MIN));
    // Bounding box wider than u32 is not representable.
    assert_eq!(big.bounding(&far), None);
    let edge = Rect::new(i32::MAX - 1, 0, 2, 1);
    assert_eq!(edge.intersect(&Rect::new(0, 0, u32::MAX, 5)), Some(edge));
    assert_eq!(Rect::new(i32::MAX, 0, 1, 1).translated(1, 0), None);
    assert_eq!(Rect::new(i32::MIN, 0, 1, 1).translated(-1, 0), None);
    assert_eq!(
        Rect::new(1, 2, 3, 4).translated(-1, -2),
        Some(Rect::new(0, 0, 3, 4))
    );
    assert_eq!(Rect::from_edges(0, 0, 0, 5), None);
    assert_eq!(Rect::from_edges(0, 0, 1 << 40, 5), None);
    assert_eq!(Rect::from_edges(1 << 40, 0, (1 << 40) + 1, 5), None);
}

#[test]
fn bounding_ignores_empty_operands() {
    let a = Rect::new(1, 1, 2, 2);
    let e = Rect::new(100, 100, 0, 0);
    assert_eq!(a.bounding(&e), Some(a));
    assert_eq!(e.bounding(&a), Some(a));
    assert_eq!(e.bounding(&e), None);
    assert_eq!(
        a.bounding(&Rect::new(5, 5, 1, 1)),
        Some(Rect::new(1, 1, 5, 5))
    );
}

#[test]
fn intersect_and_subtract_match_a_bitmap_model() {
    let mut g = Lcg(1);
    for _ in 0..2000 {
        let (a, b) = (g.rect(20), g.rect(20));
        let i = a.intersect(&b);
        let pieces = a.subtract(&b);
        for y in -6..30 {
            for x in -6..30 {
                let want_i = covers(&a, x, y) && covers(&b, x, y);
                assert_eq!(i.is_some_and(|r| covers(&r, x, y)), want_i);
                let want_s = covers(&a, x, y) && !covers(&b, x, y);
                let n = pieces.iter().flatten().filter(|p| covers(p, x, y)).count();
                // Pieces cover exactly a minus b, with no pixel covered twice.
                assert_eq!(n, want_s as usize, "a={a:?} b={b:?} at {x},{y}");
            }
        }
        for p in pieces.iter().flatten() {
            assert!(!p.is_empty() && a.contains_rect(p));
        }
    }
}

#[test]
fn region_matches_a_bitmap_model_and_stays_disjoint() {
    let limit = Rect::new(0, 0, 24, 24);
    let mut g = Lcg(7);
    for round in 0..300 {
        let cap = 1 + (round % 40);
        let mut reg = Region::new(limit, cap);
        let mut model = [[false; 24]; 24];
        let mut collapsed = false;
        for _ in 0..12 {
            let r = g.rect(24);
            reg.add(r);
            if let Some(c) = r.intersect(&limit) {
                for y in c.y..c.y + c.h as i32 {
                    for x in c.x..c.x + c.w as i32 {
                        model[y as usize][x as usize] = true;
                    }
                }
            }
            let n = reg.rects().len();
            assert!(n <= cap.max(1));
            if reg.area() > model.iter().flatten().filter(|b| **b).count() as u64 {
                collapsed = true;
            }
            // Never loses a pixel; exact unless it collapsed to a bounding box.
            for y in 0..24 {
                for x in 0..24 {
                    let got = reg.contains_point(x, y);
                    if model[y as usize][x as usize] {
                        assert!(got, "lost pixel {x},{y}");
                    } else if !collapsed {
                        assert!(!got, "extra pixel {x},{y}");
                    }
                }
            }
            // Disjoint: summed area equals covered pixels.
            let covered = (0..24)
                .flat_map(|y| (0..24).map(move |x| (x, y)))
                .filter(|&(x, y)| reg.contains_point(x, y))
                .count() as u64;
            assert_eq!(reg.area(), covered);
        }
    }
}

#[test]
fn region_clips_to_limit_and_collapses_to_bounds() {
    let mut reg = Region::new(Rect::new(0, 0, 100, 100), 2);
    reg.add(Rect::new(-50, -50, 40, 40));
    assert!(reg.is_empty());
    reg.add(Rect::new(i32::MIN, i32::MIN, u32::MAX, u32::MAX));
    assert_eq!(reg.rects(), &[Rect::new(0, 0, 100, 100)]);
    reg.clear();
    reg.add(Rect::new(0, 0, 10, 10));
    reg.add(Rect::new(90, 90, 10, 10));
    assert_eq!(reg.rects().len(), 2);
    reg.add(Rect::new(50, 0, 10, 10));
    assert_eq!(reg.rects(), &[Rect::new(0, 0, 100, 100)]);
    assert_eq!(reg.bounds(), Some(Rect::new(0, 0, 100, 100)));
    assert_eq!(reg.take().len(), 1);
    assert!(reg.is_empty());
}

#[test]
fn region_ignores_covered_and_empty_additions() {
    let mut reg = Region::new(Rect::new(0, 0, 50, 50), 4);
    reg.add(Rect::new(0, 0, 50, 50));
    reg.add(Rect::new(5, 5, 3, 3));
    reg.add(Rect::new(5, 5, 0, 3));
    assert_eq!(reg.rects().len(), 1);
}

#[test]
#[should_panic]
fn region_zero_capacity_is_a_caller_bug() {
    let _ = Region::new(Rect::new(0, 0, 1, 1), 0);
}
