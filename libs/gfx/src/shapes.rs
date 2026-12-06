//! Anti-aliased shapes (rounded rectangles, strokes, soft shadows, discs, rings, capsules) and
//! the arrow pointer. All integer maths: distances are kept in 1/16 pixel units and turned into a
//! coverage of 0..=16 sixteenths, so the output is identical on every target.
//!
//! Every function clips against the canvas and its clip rectangle, accepts any size (zero or
//! negative sizes draw nothing) and never indexes outside the pixel buffer.

use crate::Canvas;

/// Which corners of a rounded rectangle are rounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Corners {
    pub top: bool,
    pub bottom: bool,
}

impl Corners {
    pub const ALL: Corners = Corners {
        top: true,
        bottom: true,
    };
    pub const TOP: Corners = Corners {
        top: true,
        bottom: false,
    };
    pub const BOTTOM: Corners = Corners {
        top: false,
        bottom: true,
    };
    pub const NONE: Corners = Corners {
        top: false,
        bottom: false,
    };
}

/// Integer square root (floor).
pub fn isqrt(n: u64) -> u64 {
    if n < 2 {
        return n;
    }
    let mut x = n;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// Coverage in sixteenths (0..=16) of a pixel whose centre is `d16` (1/16 px) outside an edge
/// (negative: inside).
#[inline]
fn cov16(d16: i64) -> u32 {
    (8 - d16).clamp(0, 16) as u32
}

#[inline]
fn scale_a(a: u32, cov: u32) -> u32 {
    (a.min(255) * cov + 8) / 16
}

/// Signed distance in 1/16 px from the centre of pixel (px, py) to the edge of the rounded
/// rectangle (x, y, w, h) with the given corner radii for its top and bottom halves; negative
/// inside. Sizes are assumed positive.
#[allow(clippy::too_many_arguments)]
fn sdf16(x: i32, y: i32, w: i32, h: i32, rt: i32, rb: i32, px: i32, py: i32) -> i64 {
    // work in half pixels relative to the rectangle's centre
    let ux = (2 * (px as i64) + 1 - (2 * x as i64 + w as i64)).abs();
    let uy2 = 2 * (py as i64) + 1 - (2 * y as i64 + h as i64);
    let r = if uy2 < 0 { rt } else { rb } as i64;
    let qx = ux - (w as i64 - 2 * r);
    let qy = uy2.abs() - (h as i64 - 2 * r);
    let outside = if qx > 0 && qy > 0 {
        isqrt(((qx * qx + qy * qy) * 64) as u64) as i64
    } else {
        qx.max(qy).max(0) * 8
    };
    let inside = qx.max(qy).min(0) * 8;
    outside + inside - r * 16
}

impl<S: AsRef<[u32]> + AsMut<[u32]>> Canvas<S> {
    fn radii(w: i32, h: i32, r: i32, k: Corners) -> (i32, i32) {
        let r = r.clamp(0, w.min(h) / 2);
        (if k.top { r } else { 0 }, if k.bottom { r } else { 0 })
    }

    /// Anti-aliased filled rounded rectangle with radius `r`.
    #[allow(clippy::too_many_arguments)]
    pub fn rrect_aa(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32, a: u32, k: Corners) {
        self.rrect_grad_aa(x, y, w, h, r, c, c, a, k)
    }

    /// Like [`Canvas::rrect_aa`] with a vertical gradient from `c0` (top row) to `c1` (bottom row).
    #[allow(clippy::too_many_arguments)]
    pub fn rrect_grad_aa(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        c0: u32,
        c1: u32,
        a: u32,
        k: Corners,
    ) {
        if w <= 0 || h <= 0 {
            return;
        }
        let (rt, rb) = Self::radii(w, h, r, k);
        let x1 = x.saturating_add(w);
        let rows = self.visible_rows(y, h);
        for yy in rows {
            let dy = yy.saturating_sub(y);
            let c = if c0 == c1 {
                c0
            } else {
                crate::blend(c0, c1, (dy as i64 * 255 / (h as i64 - 1).max(1)) as u32)
            };
            let rr = if dy < rt {
                rt
            } else if dy >= h - rb {
                rb
            } else {
                0
            };
            if rr == 0 {
                self.span(yy, x, x1, c, a);
                continue;
            }
            self.span(yy, x.saturating_add(rr), x1.saturating_sub(rr), c, a);
            for i in 0..rr {
                let (lx, rx) = (x.saturating_add(i), x1.saturating_sub(1 + i));
                let cov = cov16(sdf16(x, y, w, h, rt, rb, lx, yy));
                if cov > 0 {
                    self.put(lx, yy, c, scale_a(a, cov));
                    self.put(rx, yy, c, scale_a(a, cov));
                }
            }
        }
    }

    /// Anti-aliased outline of thickness `t` pixels, drawn inside the rectangle's edge.
    #[allow(clippy::too_many_arguments)]
    pub fn rrect_stroke(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        t: i32,
        c: u32,
        a: u32,
        k: Corners,
    ) {
        if w <= 0 || h <= 0 || t <= 0 {
            return;
        }
        let (rt, rb) = Self::radii(w, h, r, k);
        let band = t.max(rt).max(rb);
        let t16 = t as i64 * 16;
        let x1 = x.saturating_add(w);
        for yy in self.visible_rows(y, h) {
            let dy = yy.saturating_sub(y);
            let edge_row = dy < band || dy >= h - band;
            let a1 = if edge_row { w } else { t.min(w) };
            let one = |this: &mut Self, xs: i32, xe: i32| {
                for xx in xs..xe {
                    let d = sdf16(x, y, w, h, rt, rb, xx, yy);
                    let cov = cov16(d).saturating_sub(cov16(d + t16));
                    if cov > 0 {
                        this.put(xx, yy, c, scale_a(a, cov));
                    }
                }
            };
            if edge_row {
                // only the visible part of a wide row
                let (cx0, _, cx1, _) = self.clip;
                one(self, x.max(cx0), x.saturating_add(a1).min(cx1));
            } else {
                let xa = x.saturating_add(a1);
                one(self, x, xa);
                one(self, x1.saturating_sub(t).max(xa), x1);
            }
        }
    }

    /// Soft drop shadow of the rounded rectangle (x, y, w, h, r) moved down by `dy`, fading over
    /// `blur` pixels with peak opacity `a`. The part under the rectangle itself is not drawn (it
    /// stays correct under a translucent rectangle too), so the cost is proportional to the shadow's
    /// perimeter, not its area.
    #[allow(clippy::too_many_arguments)]
    pub fn shadow_soft(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        dy: i32,
        blur: i32,
        a: u32,
    ) {
        if w <= 0 || h <= 0 || blur <= 0 || a == 0 {
            return;
        }
        let (rt, rb) = Self::radii(w, h, r, Corners::ALL);
        let l = blur as i64 * 16;
        let (sy, sx0, sx1) = (
            y.saturating_add(dy),
            x.saturating_sub(blur),
            x.saturating_add(w).saturating_add(blur),
        );
        let top = sy.saturating_sub(blur).min(y);
        let bottom = sy
            .saturating_add(h)
            .saturating_add(blur)
            .max(y.saturating_add(h));
        let (_, _, cx1, _) = self.clip;
        let (cx0, ..) = self.clip;
        for yy in self.visible_rows(top, bottom.saturating_sub(top)) {
            // columns fully covered by the casting shape itself on this row: the caller draws the shape
            // over them (opaque, or translucent over the shadow-free surface), so no shadow goes there.
            // Only rows inside the rounded corners need a scan for where full coverage begins.
            let wdy = yy.saturating_sub(y);
            let hidden = if (0..h).contains(&wdy) {
                let rr = if wdy < rt {
                    rt
                } else if wdy >= h - rb {
                    rb
                } else {
                    0
                };
                let inset = (0..=rr)
                    .find(|&i| sdf16(x, y, w, h, rt, rb, x.saturating_add(i), yy) <= -8)
                    .unwrap_or(rr);
                (
                    x.saturating_add(inset),
                    x.saturating_add(w).saturating_sub(inset),
                )
            } else {
                (i32::MAX, i32::MAX)
            };
            let run = |this: &mut Self, xs: i32, xe: i32| {
                for xx in xs.max(cx0)..xe.min(cx1) {
                    let d = sdf16(x, sy, w, h, rt, rb, xx, yy);
                    if d >= l {
                        continue;
                    }
                    let u = (l - d).clamp(0, l);
                    // smoothstep(u / l)
                    let s = (u * u * (3 * l - 2 * u)) / (l * l * l / 1024).max(1);
                    let alpha = (a.min(255) as i64 * s / 1024) as u32;
                    if alpha > 0 {
                        this.put(xx, yy, 0, alpha);
                    }
                }
            };
            if hidden.0 == i32::MAX {
                run(self, sx0, sx1);
            } else {
                run(self, sx0, hidden.0);
                run(self, hidden.1, sx1);
            }
        }
    }

    /// Filled anti-aliased capsule (a thick line with round ends) from (x0, y0) to (x1, y1) with
    /// total width `wd`; all in 1/16 pixel units.
    #[allow(clippy::too_many_arguments)]
    pub fn capsule16(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, wd: i32, c: u32, a: u32) {
        self.stroke_shape(x0, y0, x1, y1, wd as i64 / 2, 0, c, a);
    }

    /// Filled anti-aliased disc (centre and radius in 1/16 pixels).
    pub fn disc16(&mut self, cx: i32, cy: i32, r: i32, c: u32, a: u32) {
        self.stroke_shape(cx, cy, cx, cy, r as i64, 0, c, a);
    }

    /// Anti-aliased ring of thickness `t` centred on radius `r` (all in 1/16 pixels).
    pub fn ring16(&mut self, cx: i32, cy: i32, r: i32, t: i32, c: u32, a: u32) {
        self.stroke_shape(cx, cy, cx, cy, t as i64 / 2, r as i64, c, a);
    }

    /// Coverage of |dist(segment) - ring_r| <= half, over the segment's bounding box.
    #[allow(clippy::too_many_arguments)]
    fn stroke_shape(
        &mut self,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        half: i64,
        ring_r: i64,
        c: u32,
        a: u32,
    ) {
        if half <= 0 {
            return;
        }
        let ext = half + ring_r + 16;
        let (bx0, bx1) = (x0.min(x1) as i64 - ext, x0.max(x1) as i64 + ext);
        let (by0, by1) = (y0.min(y1) as i64 - ext, y0.max(y1) as i64 + ext);
        let (cx0, cy0, cx1, cy1) = self.clip;
        let px0 = bx0.div_euclid(16).max(cx0 as i64);
        let px1 = (bx1.div_euclid(16) + 1).min(cx1 as i64);
        let py0 = by0.div_euclid(16).max(cy0 as i64);
        let py1 = (by1.div_euclid(16) + 1).min(cy1 as i64);
        let (ax, ay, bx, by) = (x0 as i64, y0 as i64, x1 as i64, y1 as i64);
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = dx * dx + dy * dy;
        for py in py0..py1 {
            for px in px0..px1 {
                let (qx, qy) = (px * 16 + 8, py * 16 + 8);
                let t16 = if len2 == 0 {
                    0
                } else {
                    ((qx - ax) * dx + (qy - ay) * dy).clamp(0, len2)
                };
                let (nx, ny) = if len2 == 0 {
                    (ax, ay)
                } else {
                    (ax + dx * t16 / len2, ay + dy * t16 / len2)
                };
                let (ex, ey) = (qx - nx, qy - ny);
                let dist = isqrt((ex * ex + ey * ey) as u64) as i64;
                let d = if ring_r > 0 {
                    (dist - ring_r).abs()
                } else {
                    dist
                } - half;
                let cov = cov16(d);
                if cov > 0 {
                    self.put(px as i32, py as i32, c, scale_a(a, cov));
                }
            }
        }
    }
}

/// The arrow pointer: three coverage channels (shadow, outline, fill) baked by
/// `tools/fontgen/gen.py`.
#[derive(Debug, Clone, Copy)]
pub struct Pointer {
    pub w: i32,
    pub h: i32,
    /// Offset of the pointer's tip inside the image.
    pub hot_x: i32,
    pub hot_y: i32,
    data: &'static [u8],
}

static POINTER: &[u8] = include_bytes!("../fonts/pointer.fgp");
static POINTER_2X: &[u8] = include_bytes!("../fonts/pointer-2x.fgp");

impl Pointer {
    /// Parses a pointer blob; `None` if it is malformed.
    pub fn parse(d: &'static [u8]) -> Option<Pointer> {
        if d.get(0..4)? != b"FGP1" {
            return None;
        }
        let (w, h) = (*d.get(4)? as i32, *d.get(5)? as i32);
        let (hot_x, hot_y) = (*d.get(6)? as i32, *d.get(7)? as i32);
        let body = d.get(8..)?;
        (w > 0 && h > 0 && hot_x < w && hot_y < h && body.len() == (w * h * 3) as usize).then_some(
            Pointer {
                w,
                h,
                hot_x,
                hot_y,
                data: body,
            },
        )
    }

    /// The built-in pointer; panics if the embedded blob is corrupt (checked by the host tests).
    pub fn builtin() -> Pointer {
        Pointer::parse(POINTER).expect("built-in pointer image is malformed")
    }

    /// The pointer baked at twice the size, for 2x screens.
    pub fn builtin_2x() -> Pointer {
        Pointer::parse(POINTER_2X).expect("built-in 2x pointer image is malformed")
    }

    /// The pointer for an integer UI scale: 1 or 2, otherwise `None`.
    pub fn for_scale(scale: i32) -> Option<Pointer> {
        match scale {
            1 => Some(Pointer::builtin()),
            2 => Some(Pointer::builtin_2x()),
            _ => None,
        }
    }

    /// The rectangle (x, y, w, h) the pointer covers when its tip is at (tx, ty).
    pub fn bounds(&self, tx: i32, ty: i32) -> (i32, i32, i32, i32) {
        (
            tx.saturating_sub(self.hot_x),
            ty.saturating_sub(self.hot_y),
            self.w,
            self.h,
        )
    }

    /// Draws the pointer with its tip at (tx, ty): soft shadow, black outline, white fill.
    pub fn draw<S: AsRef<[u32]> + AsMut<[u32]>>(&self, c: &mut Canvas<S>, tx: i32, ty: i32) {
        let (ox, oy, ..) = self.bounds(tx, ty);
        for (ch, col) in [(0usize, 0x000000u32), (1, 0x000000), (2, 0xffffff)] {
            for row in 0..self.h {
                for colx in 0..self.w {
                    let cov = self.data[((row * self.w + colx) * 3) as usize + ch] as u32;
                    if cov > 0 {
                        c.put(ox.saturating_add(colx), oy.saturating_add(row), col, cov);
                    }
                }
            }
        }
    }
}
