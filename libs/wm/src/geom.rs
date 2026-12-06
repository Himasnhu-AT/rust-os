//! Overflow-safe rectangle and damage-region math.
//!
//! A [`Rect`] is an origin (`i32`) plus a size (`u32`). Edges are computed in `i64`, so no
//! combination of representable rectangles can overflow while intersecting or testing points.
//! Operations whose result may not be representable return `Option` instead of wrapping.

use alloc::vec::Vec;

/// Axis-aligned rectangle covering `x..x+w` by `y..y+h` (half-open). `w == 0` or `h == 0` is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: u32, h: u32) -> Self {
        Rect { x, y, w, h }
    }

    pub const fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    pub const fn left(&self) -> i64 {
        self.x as i64
    }

    pub const fn top(&self) -> i64 {
        self.y as i64
    }

    /// Exclusive right edge.
    pub const fn right(&self) -> i64 {
        self.x as i64 + self.w as i64
    }

    /// Exclusive bottom edge.
    pub const fn bottom(&self) -> i64 {
        self.y as i64 + self.h as i64
    }

    pub const fn area(&self) -> u64 {
        self.w as u64 * self.h as u64
    }

    /// Builds a rectangle from edges; `None` when empty or when origin/size do not fit.
    pub fn from_edges(l: i64, t: i64, r: i64, b: i64) -> Option<Rect> {
        if r <= l || b <= t {
            return None;
        }
        Some(Rect {
            x: i32::try_from(l).ok()?,
            y: i32::try_from(t).ok()?,
            w: u32::try_from(r - l).ok()?,
            h: u32::try_from(b - t).ok()?,
        })
    }

    pub fn contains_point(&self, x: i32, y: i32) -> bool {
        !self.is_empty()
            && (x as i64) >= self.left()
            && (x as i64) < self.right()
            && (y as i64) >= self.top()
            && (y as i64) < self.bottom()
    }

    /// True when `o` lies completely inside `self`. An empty `o` is inside anything.
    pub fn contains_rect(&self, o: &Rect) -> bool {
        o.is_empty()
            || (!self.is_empty()
                && o.left() >= self.left()
                && o.top() >= self.top()
                && o.right() <= self.right()
                && o.bottom() <= self.bottom())
    }

    /// Overlap of two rectangles; `None` when they do not share a pixel.
    pub fn intersect(&self, o: &Rect) -> Option<Rect> {
        if self.is_empty() || o.is_empty() {
            return None;
        }
        Rect::from_edges(
            self.left().max(o.left()),
            self.top().max(o.top()),
            self.right().min(o.right()),
            self.bottom().min(o.bottom()),
        )
    }

    /// Smallest rectangle containing both (an empty operand is ignored). `None` when both are empty
    /// or the result is not representable.
    pub fn bounding(&self, o: &Rect) -> Option<Rect> {
        match (self.is_empty(), o.is_empty()) {
            (true, true) => None,
            (true, false) => Some(*o),
            (false, true) => Some(*self),
            (false, false) => Rect::from_edges(
                self.left().min(o.left()),
                self.top().min(o.top()),
                self.right().max(o.right()),
                self.bottom().max(o.bottom()),
            ),
        }
    }

    /// Moves the rectangle; `None` if the new origin does not fit in `i32`.
    pub fn translated(&self, dx: i32, dy: i32) -> Option<Rect> {
        Some(Rect {
            x: self.x.checked_add(dx)?,
            y: self.y.checked_add(dy)?,
            ..*self
        })
    }

    /// The parts of `self` not covered by `hole`, as up to four disjoint rectangles.
    pub fn subtract(&self, hole: &Rect) -> [Option<Rect>; 4] {
        if self.is_empty() {
            return [None; 4];
        }
        let Some(i) = self.intersect(hole) else {
            return [Some(*self), None, None, None];
        };
        // Every piece lies inside `self`, so from_edges cannot fail on range.
        [
            Rect::from_edges(self.left(), self.top(), self.right(), i.top()),
            Rect::from_edges(self.left(), i.bottom(), self.right(), self.bottom()),
            Rect::from_edges(self.left(), i.top(), i.left(), i.bottom()),
            Rect::from_edges(i.right(), i.top(), self.right(), i.bottom()),
        ]
    }
}

/// A set of pixels kept as disjoint rectangles inside a fixed `limit` (the screen).
///
/// Adding past `cap` rectangles collapses the whole set to its bounding box. For damage tracking
/// that over-approximates (repaints a few extra pixels) but never loses a damaged pixel.
#[derive(Debug, Clone)]
pub struct Region {
    limit: Rect,
    cap: usize,
    rects: Vec<Rect>,
}

impl Region {
    /// Panics if `cap` is zero (caller bug).
    pub fn new(limit: Rect, cap: usize) -> Self {
        assert!(cap > 0, "region capacity must be positive");
        Region {
            limit,
            cap,
            rects: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }

    pub fn area(&self) -> u64 {
        self.rects.iter().map(Rect::area).sum()
    }

    pub fn bounds(&self) -> Option<Rect> {
        self.rects
            .iter()
            .fold(None, |acc, r| acc.map_or(Some(*r), |a: Rect| a.bounding(r)))
    }

    pub fn clear(&mut self) {
        self.rects.clear();
    }

    /// Empties the region and returns its rectangles.
    pub fn take(&mut self) -> Vec<Rect> {
        core::mem::take(&mut self.rects)
    }

    pub fn contains_point(&self, x: i32, y: i32) -> bool {
        self.rects.iter().any(|r| r.contains_point(x, y))
    }

    /// Adds `r` (clipped to the limit). The stored rectangles stay pairwise disjoint.
    pub fn add(&mut self, r: Rect) {
        let Some(r) = r.intersect(&self.limit) else {
            return;
        };
        if self.rects.iter().any(|e| e.contains_rect(&r)) {
            return;
        }
        let mut pieces: Vec<Rect> = alloc::vec![r];
        for e in &self.rects {
            let mut next = Vec::with_capacity(pieces.len() + 3);
            for p in &pieces {
                next.extend(p.subtract(e).into_iter().flatten());
            }
            pieces = next;
            if pieces.is_empty() {
                return;
            }
        }
        self.rects.extend(pieces);
        if self.rects.len() > self.cap {
            // Both operands lie inside `limit`, so the bounding box always exists and fits.
            let b = self.bounds().expect("non-empty region has bounds");
            self.rects.clear();
            self.rects.push(b);
        }
    }
}
