//! Anti-aliased bitmap fonts: a zero-copy reader for the baked glyph atlases ("FGF1", written by
//! `tools/fontgen/gen.py` from SIL-OFL fonts), text metrics (measure, fit, ellipsize, wrap) and
//! the coverage blitter.
//!
//! Layout is done in 1/64 pixel units ("q6"). Glyph advances are the fonts' own fractional
//! advances, with no kerning and no rounding of the pen, and a proportional glyph is drawn from one
//! of several pre-shifted bitmaps (sub-pixel phases) chosen from the fractional pen position, so
//! letter spacing stays even. Everything is integer arithmetic: the same text produces the same
//! pixels on the host and on the aarch64 soft-float kernel.
//!
//! A character the font does not contain, and control characters, are drawn as a visible outlined
//! box with the width of a digit, never skipped silently. A tab advances by four spaces and draws
//! nothing.
//!
//! Every read of the blob is bounds-checked and a damaged blob yields `None` / an error, never a panic.

use crate::Canvas;
use alloc::vec::Vec;
use core::fmt;
use core::ops::Range;

/// One pixel in q6 units.
pub const Q6: i32 = 64;

const HEADER_LEN: usize = 22;

/// Why a font blob was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontError {
    /// Shorter than the header.
    TooShort,
    /// Does not start with the `FGF1` magic.
    BadMagic,
    /// A header field is outside its legal range.
    BadHeader(&'static str),
    /// The blob length is not header + glyph table + bitmaps.
    LengthMismatch,
    /// Glyph table out of order (code points must be strictly increasing).
    Unsorted,
    /// A glyph's bitmap lies outside the bitmap area or does not match its size.
    BadBitmap,
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FontError::TooShort => f.write_str("font blob shorter than its header"),
            FontError::BadMagic => f.write_str("font blob has the wrong magic"),
            FontError::BadHeader(what) => write!(f, "font header: bad {what}"),
            FontError::LengthMismatch => f.write_str("font blob length does not match its header"),
            FontError::Unsorted => f.write_str("font glyph table is not sorted by code point"),
            FontError::BadBitmap => f.write_str("font glyph bitmap out of range"),
        }
    }
}

/// A glyph image: `cov` is `w * h` coverage bytes (0 = nothing, 255 = full), its top-left pixel is
/// `left` pixels right of the pen and `top` rows above the baseline.
#[derive(Debug, Clone, Copy)]
pub struct GlyphBitmap<'a> {
    pub left: i32,
    pub top: i32,
    pub w: i32,
    pub h: i32,
    pub cov: &'a [u8],
}

/// A validated view of one baked font.
#[derive(Debug, Clone, Copy)]
pub struct Font<'a> {
    data: &'a [u8],
    px: u16,
    phases: u8,
    mono_cell: u8,
    ascent: i16,
    descent: i16,
    line_height: u16,
    count: usize,
    bitmap_start: usize,
    bitmap_len: usize,
}

fn rd16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        d.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}
fn rd32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        d.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

impl<'a> Font<'a> {
    /// Checks the header and that the blob length matches it (O(1)); see [`Font::validate`] for the
    /// full table check.
    pub fn parse(data: &'a [u8]) -> Result<Font<'a>, FontError> {
        if data.len() < HEADER_LEN {
            return Err(FontError::TooShort);
        }
        if &data[0..4] != b"FGF1" {
            return Err(FontError::BadMagic);
        }
        let px = rd16(data, 4).ok_or(FontError::TooShort)?;
        let (phases, mono_cell) = (data[6], data[7]);
        let ascent = rd16(data, 8).ok_or(FontError::TooShort)? as i16;
        let descent = rd16(data, 10).ok_or(FontError::TooShort)? as i16;
        let line_height = rd16(data, 12).ok_or(FontError::TooShort)?;
        let count = rd16(data, 14).ok_or(FontError::TooShort)? as usize;
        let bitmap_len = rd32(data, 16).ok_or(FontError::TooShort)? as usize;
        if px == 0 || px > 256 {
            return Err(FontError::BadHeader("pixel size"));
        }
        if phases == 0 || phases > 8 {
            return Err(FontError::BadHeader("phase count"));
        }
        if ascent <= 0 || descent < 0 || line_height == 0 {
            return Err(FontError::BadHeader("vertical metrics"));
        }
        let entry = 6 + 8 * phases as usize;
        let bitmap_start = HEADER_LEN + count * entry;
        if bitmap_start.checked_add(bitmap_len) != Some(data.len()) {
            return Err(FontError::LengthMismatch);
        }
        Ok(Font {
            data,
            px,
            phases,
            mono_cell,
            ascent,
            descent,
            line_height,
            count,
            bitmap_start,
            bitmap_len,
        })
    }

    /// Checks every glyph: strictly increasing code points, every bitmap inside the bitmap area
    /// with exactly `w * h` bytes. Returns the number of glyphs.
    pub fn validate(&self) -> Result<usize, FontError> {
        let mut prev: Option<u32> = None;
        for i in 0..self.count {
            let cp = self.cp_at(i).ok_or(FontError::BadBitmap)?;
            if prev.is_some_and(|p| p >= cp) {
                return Err(FontError::Unsorted);
            }
            prev = Some(cp);
            for ph in 0..self.phases as usize {
                self.bitmap_at(i, ph).ok_or(FontError::BadBitmap)?;
            }
        }
        Ok(self.count)
    }

    pub fn px_size(&self) -> i32 {
        self.px as i32
    }
    pub fn ascent(&self) -> i32 {
        self.ascent as i32
    }
    pub fn descent(&self) -> i32 {
        self.descent as i32
    }
    /// Distance between baselines of consecutive lines.
    pub fn line_height(&self) -> i32 {
        self.line_height as i32
    }
    /// Sub-pixel phases per glyph (1 = glyphs are drawn at whole pixels).
    pub fn phases(&self) -> usize {
        self.phases as usize
    }
    /// Cell width in pixels for a monospace font, `None` for a proportional one.
    pub fn mono_cell(&self) -> Option<i32> {
        (self.mono_cell != 0).then_some(self.mono_cell as i32)
    }
    pub fn glyph_count(&self) -> usize {
        self.count
    }
    /// Rows from the top of a line box to the baseline (the glyphs are centred in the line).
    pub fn baseline(&self) -> i32 {
        let used = self.ascent as i32 + self.descent as i32;
        (self.line_height as i32 - used).max(0) / 2 + self.ascent as i32
    }

    fn entry(&self) -> usize {
        6 + 8 * self.phases as usize
    }

    fn cp_at(&self, i: usize) -> Option<u32> {
        rd32(self.data, HEADER_LEN + i * self.entry())
    }

    fn find(&self, cp: u32) -> Option<usize> {
        let (mut lo, mut hi) = (0usize, self.count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self.cp_at(mid)?.cmp(&cp) {
                core::cmp::Ordering::Equal => return Some(mid),
                core::cmp::Ordering::Less => lo = mid + 1,
                core::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }

    fn bitmap_at(&self, i: usize, phase: usize) -> Option<GlyphBitmap<'a>> {
        if phase >= self.phases as usize {
            return None;
        }
        let at = HEADER_LEN + i * self.entry() + 6 + phase * 8;
        let b = self.data.get(at..at + 8)?;
        let (left, top, w, h) = (
            b[0] as i8 as i32,
            b[1] as i8 as i32,
            b[2] as i32,
            b[3] as i32,
        );
        let off = rd32(self.data, at + 4)? as usize;
        let len = (w * h) as usize;
        if off.checked_add(len)? > self.bitmap_len {
            return None;
        }
        let s = self.bitmap_start + off;
        Some(GlyphBitmap {
            left,
            top,
            w,
            h,
            cov: self.data.get(s..s + len)?,
        })
    }

    /// True when the font has an image for `ch` (otherwise it is drawn as a box).
    pub fn has_glyph(&self, ch: char) -> bool {
        self.find(ch as u32).is_some()
    }

    /// Advance of the glyph for `ch` in q6 units; the fallback box has the width of a digit.
    pub fn advance_q6(&self, ch: char) -> i32 {
        if ch == '\t' {
            return 4 * self.advance_q6(' ');
        }
        if let Some(i) = self.find(ch as u32)
            && let Some(a) = rd16(self.data, HEADER_LEN + i * self.entry() + 4)
        {
            return a as i32;
        }
        self.fallback_advance_q6()
    }

    fn fallback_advance_q6(&self) -> i32 {
        if let Some(c) = self.mono_cell() {
            return c * Q6;
        }
        match self.find('0' as u32) {
            Some(i) => rd16(self.data, HEADER_LEN + i * self.entry() + 4).unwrap_or(0) as i32,
            None => self.px as i32 * Q6 / 2,
        }
    }

    /// Width of `text` in q6 units (saturating). Newlines are control characters here, so measure
    /// one line at a time.
    pub fn measure_q6(&self, text: &str) -> i32 {
        text.chars()
            .fold(0i32, |w, ch| w.saturating_add(self.advance_q6(ch)))
    }

    /// Width of `text` in whole pixels, rounded up.
    pub fn measure(&self, text: &str) -> i32 {
        q6_ceil(self.measure_q6(text))
    }

    /// Byte length of the longest prefix of `text` that is at most `max_q6` wide.
    pub fn fit(&self, text: &str, max_q6: i32) -> usize {
        let mut w = 0i32;
        for (i, ch) in text.char_indices() {
            w = w.saturating_add(self.advance_q6(ch));
            if w > max_q6 {
                return i;
            }
        }
        text.len()
    }

    /// Shortens `text` to fit `max_q6`: whole text if it fits, otherwise the longest prefix
    /// that leaves room for an ellipsis (which the caller draws with [`Font::ellipsis`]). If not even
    /// the ellipsis fits the prefix is empty.
    pub fn ellipsize(&self, text: &str, max_q6: i32) -> Ellipsized {
        if self.measure_q6(text) <= max_q6 {
            return Ellipsized {
                end: text.len(),
                ellipsis: false,
            };
        }
        let room = max_q6.saturating_sub(self.measure_q6(self.ellipsis()));
        Ellipsized {
            end: if room > 0 { self.fit(text, room) } else { 0 },
            ellipsis: true,
        }
    }

    /// The text drawn after a cut-off string: U+2026 when the font has it, else three dots.
    pub fn ellipsis(&self) -> &'static str {
        if self.has_glyph('\u{2026}') {
            "\u{2026}"
        } else {
            "..."
        }
    }

    /// Splits `text` into lines no wider than `max_q6`, as byte ranges into `text`.
    ///
    /// A newline always ends a line (an empty paragraph is an empty line, so there is at least one
    /// line). Lines break after spaces, and the space at a break is dropped. A word wider than
    /// `max_q6` is split between characters; every line holds at least one character, so the loop
    /// ends even for a zero or negative width.
    pub fn wrap(&self, text: &str, max_q6: i32) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut para_start = 0;
        loop {
            let para_end = text[para_start..]
                .find('\n')
                .map_or(text.len(), |i| para_start + i);
            self.wrap_para(text, para_start..para_end, max_q6, &mut out);
            if para_end >= text.len() {
                break;
            }
            para_start = para_end + 1;
        }
        out
    }

    fn wrap_para(&self, text: &str, para: Range<usize>, max_q6: i32, out: &mut Vec<Range<usize>>) {
        let mut start = para.start;
        if start == para.end {
            out.push(start..start);
            return;
        }
        while start < para.end {
            let rest = &text[start..para.end];
            let n = self.fit(rest, max_q6);
            if n == rest.len() {
                out.push(start..para.end);
                return;
            }
            // at least one character per line
            let n = if n == 0 {
                rest.chars().next().map_or(0, char::len_utf8)
            } else {
                n
            };
            // prefer breaking after the last space inside the line
            let head = &rest[..n];
            let next_is_space = rest[n..].starts_with(' ');
            if next_is_space {
                out.push(start..start + n);
                start += n + 1;
            } else if let Some(sp) = head.rfind(' ').filter(|&sp| sp > 0) {
                out.push(start..start + sp);
                start += sp + 1;
            } else {
                out.push(start..start + n);
                start += n;
            }
        }
    }
}

/// Result of [`Font::ellipsize`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ellipsized {
    /// Byte length of the prefix to draw.
    pub end: usize,
    /// Whether an ellipsis follows it.
    pub ellipsis: bool,
}

/// q6 to whole pixels, rounding up (saturating).
pub fn q6_ceil(v: i32) -> i32 {
    v.saturating_add(Q6 - 1).div_euclid(Q6)
}

/// The built-in font set (SIL OFL fonts, see NOTICE).
#[derive(Debug, Clone, Copy)]
pub struct Fonts {
    /// 13 px sans (Inter Regular): body text and labels.
    pub ui: Font<'static>,
    /// 13 px sans semibold: titles, emphasis.
    pub ui_bold: Font<'static>,
    /// 11 px sans medium: captions and tooltips.
    pub small: Font<'static>,
    /// 24 px sans semibold: headings.
    pub display: Font<'static>,
    /// 13 px monospace (JetBrains Mono), 8 px cells: the terminal.
    pub mono: Font<'static>,
}

static UI: &[u8] = include_bytes!("../fonts/ui-13.fgf");
static UI_BOLD: &[u8] = include_bytes!("../fonts/ui-13-semibold.fgf");
static SMALL: &[u8] = include_bytes!("../fonts/ui-11.fgf");
static DISPLAY: &[u8] = include_bytes!("../fonts/ui-24-semibold.fgf");
static MONO: &[u8] = include_bytes!("../fonts/mono-13.fgf");
static UI_2X: &[u8] = include_bytes!("../fonts/ui-26.fgf");
static UI_BOLD_2X: &[u8] = include_bytes!("../fonts/ui-26-semibold.fgf");
static SMALL_2X: &[u8] = include_bytes!("../fonts/ui-22.fgf");
static DISPLAY_2X: &[u8] = include_bytes!("../fonts/ui-48-semibold.fgf");
static MONO_2X: &[u8] = include_bytes!("../fonts/mono-26.fgf");

impl Fonts {
    /// Opens the embedded fonts. They are compile-time constants checked by the host tests, so a
    /// failure here means a corrupted build and panics with the reason.
    pub fn builtin() -> Fonts {
        let open = |name: &str, d: &'static [u8]| {
            Font::parse(d).unwrap_or_else(|e| panic!("built-in font {name}: {e}"))
        };
        Fonts {
            ui: open("ui", UI),
            ui_bold: open("ui-bold", UI_BOLD),
            small: open("small", SMALL),
            display: open("display", DISPLAY),
            mono: open("mono", MONO),
        }
    }

    /// The same set baked at twice the pixel size for 2x screens (26/22/48 px sans, 26 px mono
    /// with 16 px cells): text drawn with it is rasterised at native resolution, not enlarged.
    pub fn builtin_2x() -> Fonts {
        let open = |name: &str, d: &'static [u8]| {
            Font::parse(d).unwrap_or_else(|e| panic!("built-in font {name} (2x): {e}"))
        };
        Fonts {
            ui: open("ui", UI_2X),
            ui_bold: open("ui-bold", UI_BOLD_2X),
            small: open("small", SMALL_2X),
            display: open("display", DISPLAY_2X),
            mono: open("mono", MONO_2X),
        }
    }

    /// The font set for an integer UI scale: 1 or 2. Any other scale has no baked fonts: `None`.
    pub fn for_scale(scale: i32) -> Option<Fonts> {
        match scale {
            1 => Some(Fonts::builtin()),
            2 => Some(Fonts::builtin_2x()),
            _ => None,
        }
    }
}

impl<S: AsRef<[u32]> + AsMut<[u32]>> Canvas<S> {
    /// Draws `text` with its line box's top-left at (x, y); returns the pen x in whole pixels
    /// (rounded up). Colour `c`, opacity `a` (255 = opaque).
    pub fn draw_text(&mut self, f: &Font<'_>, x: i32, y: i32, text: &str, c: u32, a: u32) -> i32 {
        let end = self.draw_text_q6(f, x.saturating_mul(Q6), y, text, c, a);
        q6_ceil(end)
    }

    /// Like [`Canvas::draw_text`] with the start position in q6 units (sub-pixel placement);
    /// returns the pen position in q6 units.
    pub fn draw_text_q6(
        &mut self,
        f: &Font<'_>,
        x_q6: i32,
        y: i32,
        text: &str,
        c: u32,
        a: u32,
    ) -> i32 {
        let base = y.saturating_add(f.baseline());
        let mut pen = x_q6;
        for ch in text.chars() {
            let adv = f.advance_q6(ch);
            let px = pen.div_euclid(Q6);
            let frac = pen.rem_euclid(Q6);
            let phase = (frac as usize * f.phases() / Q6 as usize).min(f.phases() - 1);
            match f.find(ch as u32).and_then(|i| f.bitmap_at(i, phase)) {
                Some(g) => self.blit_cov(px, base, &g, c, a),
                None if ch == '\t' => {}
                None => self.fallback_box(f, px, base, adv, c, a),
            }
            pen = pen.saturating_add(adv);
        }
        pen
    }

    /// Draws `text` into at most `max_w` pixels, ending with an ellipsis if it does not fit.
    /// Returns the pen x in whole pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_fit(
        &mut self,
        f: &Font<'_>,
        x: i32,
        y: i32,
        max_w: i32,
        text: &str,
        c: u32,
        a: u32,
    ) -> i32 {
        let e = f.ellipsize(text, max_w.saturating_mul(Q6));
        let mut pen = self.draw_text_q6(f, x.saturating_mul(Q6), y, &text[..e.end], c, a);
        if e.ellipsis {
            pen = self.draw_text_q6(f, pen, y, f.ellipsis(), c, a);
        }
        q6_ceil(pen)
    }

    fn blit_cov(&mut self, px: i32, base: i32, g: &GlyphBitmap<'_>, c: u32, a: u32) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = px.saturating_add(g.left);
        let y0 = base.saturating_sub(g.top);
        let (vx0, vx1) = (x0.max(cx0), x0.saturating_add(g.w).min(cx1));
        if vx0 >= vx1 {
            return;
        }
        for row in 0..g.h {
            let yy = y0.saturating_add(row);
            if yy < cy0 || yy >= cy1 {
                continue;
            }
            let src = (row * g.w) as usize;
            let dst = yy as usize * self.stride;
            for xx in vx0..vx1 {
                let cov = g.cov[src + (xx - x0) as usize] as u32;
                if cov == 0 {
                    continue;
                }
                let alpha = if a >= 255 { cov } else { cov * a / 255 };
                let p = &mut self.px.as_mut()[dst + xx as usize];
                *p = if alpha >= 255 {
                    c
                } else {
                    crate::blend(*p, c, alpha)
                };
            }
        }
    }

    /// The visible stand-in for a character the font lacks: a hollow box on the baseline.
    fn fallback_box(&mut self, f: &Font<'_>, px: i32, base: i32, adv_q6: i32, c: u32, a: u32) {
        let w = (q6_ceil(adv_q6) - 2).max(3);
        let h = (f.px_size() * 7 / 10).max(3);
        let (x, y) = (px.saturating_add(1), base.saturating_sub(h));
        self.rect_a(x, y, w, 1, c, a);
        self.rect_a(x, y + h - 1, w, 1, c, a);
        self.rect_a(x, y + 1, 1, h - 2, c, a);
        self.rect_a(x + w - 1, y + 1, 1, h - 2, c, a);
    }
}
