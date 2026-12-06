//! Software 2D renderer on an xrgb8888 canvas: rects, rounded rects, gradients, alpha, text.
use alloc::vec::Vec;
use font8x8::legacy::BASIC_LEGACY;

pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

/// Blends src over dst with alpha 0..=255.
pub fn blend(dst: u32, src: u32, a: u32) -> u32 {
    let ia = 255 - a;
    let ch = |s: u32| {
        let v = ((src >> s) & 255) * a + ((dst >> s) & 255) * ia + 128;
        ((v + (v >> 8)) >> 8) << s
    };
    ch(16) | ch(8) | ch(0)
}

pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    clip: (i32, i32, i32, i32), // x0, y0, x1, y1 (exclusive)
}

impl Canvas {
    /// Creates a canvas with room reserved for max_px pixels so resizing never reallocates.
    pub fn new(w: i32, h: i32, max_px: usize) -> Self {
        let mut px = Vec::with_capacity(max_px.max((w * h) as usize));
        px.resize((w * h) as usize, 0);
        Canvas {
            w,
            h,
            px,
            clip: (0, 0, w, h),
        }
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        self.w = w;
        self.h = h;
        self.px.resize((w * h) as usize, 0);
        self.clip = (0, 0, w, h);
    }

    /// Restricts all drawing to a rectangle (intersected with the canvas).
    pub fn set_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.clip = (x.max(0), y.max(0), (x + w).min(self.w), (y + h).min(self.h));
    }
    pub fn reset_clip(&mut self) {
        self.clip = (0, 0, self.w, self.h);
    }

    #[inline]
    fn put(&mut self, x: i32, y: i32, c: u32, a: u32) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        if x >= cx0 && y >= cy0 && x < cx1 && y < cy1 {
            let i = (y * self.w + x) as usize;
            self.px[i] = if a >= 255 { c } else { blend(self.px[i], c, a) };
        }
    }

    pub fn rect_a(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32, a: u32) {
        for yy in y..y + h {
            self.span(yy, x, x + w, c, a);
        }
    }

    /// Fills pixels x0..x1 on one row, clipped.
    #[inline]
    fn span(&mut self, y: i32, x0: i32, x1: i32, c: u32, a: u32) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        let (x0, x1) = (x0.max(cx0), x1.min(cx1));
        if y < cy0 || y >= cy1 || x0 >= x1 {
            return;
        }
        let row = &mut self.px[(y * self.w + x0) as usize..(y * self.w + x1) as usize];
        if a >= 255 {
            row.fill(c);
        } else {
            for p in row {
                *p = blend(*p, c, a);
            }
        }
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        self.rect_a(x, y, w, h, c, 255)
    }

    #[allow(clippy::too_many_arguments)]
    /// Rounded rectangle; r is the corner radius; top_only rounds just the top corners.
    pub fn rrect(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        c: u32,
        a: u32,
        top_only: bool,
    ) {
        for dy in 0..h {
            let edge = if dy < r {
                r - dy
            } else if !top_only && dy >= h - r {
                dy - (h - r) + 1
            } else {
                0
            };
            let inset = if edge == 0 {
                0
            } else {
                (0..=r)
                    .find(|&i| (r - i) * (r - i) + edge * edge <= r * r)
                    .unwrap_or(r)
            };
            self.span(y + dy, x + inset, x + w - inset, c, a);
        }
    }

    pub fn vgrad(&mut self, x: i32, y: i32, w: i32, h: i32, c0: u32, c1: u32) {
        for dy in 0..h {
            let c = blend(c0, c1, (dy * 255 / h.max(1)) as u32);
            self.rect(x, y + dy, w, 1, c);
        }
    }

    pub fn shadow(&mut self, x: i32, y: i32, w: i32, h: i32) {
        for i in [4, 8, 12] {
            self.rrect(
                x - i + 2,
                y - i + 8,
                w + 2 * i - 4,
                h + 2 * i - 4,
                10 + i,
                0,
                18,
                false,
            );
        }
    }

    pub fn glyph(&mut self, x: i32, y: i32, ch: char, c: u32, s: i32) {
        let g = BASIC_LEGACY
            .get(ch as usize)
            .unwrap_or(&BASIC_LEGACY[b'?' as usize]);
        for (row, bits) in g.iter().enumerate() {
            for col in 0..8 {
                if bits >> col & 1 == 1 {
                    self.rect(x + col * s, y + row as i32 * s, s, s, c);
                }
            }
        }
    }

    /// Draws text, returns the x position after the last glyph.
    pub fn text(&mut self, x: i32, y: i32, t: &str, c: u32, s: i32) -> i32 {
        let mut cx = x;
        for ch in t.chars() {
            self.glyph(cx, y, ch, c, s);
            cx += 8 * s;
        }
        cx
    }
}

const CURSOR: [&str; 16] = [
    "X..........",
    "XX.........",
    "XXX........",
    "XXXX.......",
    "XXXXX......",
    "XXXXXX.....",
    "XXXXXXX....",
    "XXXXXXXX...",
    "XXXXXXXXX..",
    "XXXXXXXXXX.",
    "XXXXXX.....",
    "XXX.XX.....",
    "XX..XX.....",
    "X....XX....",
    ".....XX....",
    "......XX...",
];

pub fn cursor(c: &mut Canvas, x: i32, y: i32) {
    for (dy, row) in CURSOR.iter().enumerate() {
        for (dx, ch) in row.bytes().enumerate() {
            if ch == b'X' {
                c.put(x + dx as i32 + 1, y + dy as i32 + 1, 0, 90);
            }
        }
    }
    for (dy, row) in CURSOR.iter().enumerate() {
        for (dx, ch) in row.bytes().enumerate() {
            if ch == b'X' {
                let edge = dx == 0
                    || dy == 0
                    || row.as_bytes().get(dx + 1) != Some(&b'X')
                    || CURSOR.get(dy + 1).and_then(|r| r.as_bytes().get(dx)) != Some(&b'X');
                c.put(
                    x + dx as i32,
                    y + dy as i32,
                    if edge { 0 } else { 0xffffff },
                    255,
                );
            }
        }
    }
}
