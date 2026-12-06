//! Drawing in logical pixels onto a canvas of device pixels.
//!
//! The desktop is laid out in logical pixels (a multiple of 4 on the spacing grid). `Gx` wraps a
//! canvas that is `scale` times larger in each direction and multiplies every length by the scale
//! before it reaches the canvas: shapes get exact device-pixel edges, and text is drawn with fonts
//! that were baked at the device size (`gfx::Fonts::for_scale`), so a 2x screen shows native
//! glyphs and not enlarged ones. At scale 1 every method is the identity, which keeps the 1x
//! rendering byte-identical to drawing on the canvas directly.
use gfx::{Canvas, Corners, Font, Pointer, Q6};

/// A logical-pixel view of a canvas. Fonts passed to the text methods must be device-size fonts
/// (the ones in `Desk::fonts`), and are measured back in logical pixels by [`Gx::measure`].
pub struct Gx<'a, S> {
    c: &'a mut Canvas<S>,
    s: i32,
}

/// A clip rectangle in device pixels, as returned by [`Gx::push_clip`].
pub type DeviceClip = (i32, i32, i32, i32);

impl<'a, S: AsRef<[u32]> + AsMut<[u32]>> Gx<'a, S> {
    /// Wraps `c`, which is `scale` times the logical size. `scale` must be at least 1.
    pub fn new(c: &'a mut Canvas<S>, scale: i32) -> Self {
        assert!(scale >= 1, "UI scale must be at least 1, got {scale}");
        Gx { c, s: scale }
    }

    pub fn scale(&self) -> i32 {
        self.s
    }

    /// The underlying canvas, for tests and for callers that draw in device pixels.
    pub fn canvas(&mut self) -> &mut Canvas<S> {
        self.c
    }

    // ---- clip --------------------------------------------------------------------------

    /// The clip as logical (x0, y0, x1, y1), rounded outwards so a rectangle that touches any
    /// visible device pixel counts as visible.
    pub fn clip_rect(&self) -> (i32, i32, i32, i32) {
        let (x0, y0, x1, y1) = self.c.clip_rect();
        let s = self.s;
        (
            x0.div_euclid(s),
            y0.div_euclid(s),
            (x1 + s - 1).div_euclid(s),
            (y1 + s - 1).div_euclid(s),
        )
    }

    pub fn set_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let s = self.s;
        self.c.set_clip(x * s, y * s, w * s, h * s);
    }

    pub fn push_clip(&mut self, x: i32, y: i32, w: i32, h: i32) -> DeviceClip {
        let s = self.s;
        self.c.push_clip(x * s, y * s, w * s, h * s)
    }

    pub fn restore_clip(&mut self, old: DeviceClip) {
        self.c.restore_clip(old);
    }

    pub fn reset_clip(&mut self) {
        self.c.reset_clip();
    }

    // ---- shapes ------------------------------------------------------------------------

    pub fn vgrad_dither(&mut self, x: i32, y: i32, w: i32, h: i32, c0: u32, c1: u32) {
        let s = self.s;
        self.c.vgrad_dither(x * s, y * s, w * s, h * s, c0, c1);
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        self.rect_a(x, y, w, h, c, 255);
    }

    pub fn rect_a(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32, a: u32) {
        let s = self.s;
        self.c.rect_a(x * s, y * s, w * s, h * s, c, a);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn rrect_aa(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32, a: u32, k: Corners) {
        let s = self.s;
        self.c.rrect_aa(x * s, y * s, w * s, h * s, r * s, c, a, k);
    }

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
        let s = self.s;
        self.c
            .rrect_grad_aa(x * s, y * s, w * s, h * s, r * s, c0, c1, a, k);
    }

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
        let s = self.s;
        self.c
            .rrect_stroke(x * s, y * s, w * s, h * s, r * s, t * s, c, a, k);
    }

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
        let s = self.s;
        self.c
            .shadow_soft(x * s, y * s, w * s, h * s, r * s, dy * s, blur * s, a);
    }

    /// Capsule with all coordinates and the width in 1/16 logical pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn capsule16(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, wd: i32, c: u32, a: u32) {
        let s = self.s;
        self.c
            .capsule16(x0 * s, y0 * s, x1 * s, y1 * s, wd * s, c, a);
    }

    /// Disc with centre and radius in 1/16 logical pixels.
    pub fn disc16(&mut self, cx: i32, cy: i32, r: i32, c: u32, a: u32) {
        let s = self.s;
        self.c.disc16(cx * s, cy * s, r * s, c, a);
    }

    /// Ring with centre, radius and thickness in 1/16 logical pixels.
    pub fn ring16(&mut self, cx: i32, cy: i32, r: i32, t: i32, c: u32, a: u32) {
        let s = self.s;
        self.c.ring16(cx * s, cy * s, r * s, t * s, c, a);
    }

    /// Draws the pointer image (a device-size one, see `Pointer::for_scale`) with its tip at the
    /// logical position.
    pub fn pointer(&mut self, p: &Pointer, tx: i32, ty: i32) {
        let s = self.s;
        p.draw(self.c, tx * s, ty * s);
    }

    // ---- text --------------------------------------------------------------------------

    /// Line height in logical pixels (rounded up).
    pub fn lh(&self, f: &Font<'_>) -> i32 {
        (f.line_height() + self.s - 1) / self.s
    }

    /// Width of `t` in logical pixels (rounded up).
    pub fn measure(&self, f: &Font<'_>, t: &str) -> i32 {
        (f.measure(t) + self.s - 1) / self.s
    }

    /// Width of `t` in logical q6 units (1/64 logical pixel; rounded up).
    pub fn measure_q6(&self, f: &Font<'_>, t: &str) -> i32 {
        (f.measure_q6(t) + self.s - 1) / self.s
    }

    /// Draws `t` with its line box's top-left at the logical (x, y); returns the pen x in logical
    /// pixels (rounded up).
    pub fn draw_text(&mut self, f: &Font<'_>, x: i32, y: i32, t: &str, col: u32, a: u32) -> i32 {
        let s = self.s;
        let end = self.c.draw_text(f, x * s, y * s, t, col, a);
        (end + s - 1) / s
    }

    /// Like [`Gx::draw_text`] with the start in logical q6 units; returns the pen in logical q6.
    pub fn draw_text_q6(
        &mut self,
        f: &Font<'_>,
        x_q6: i32,
        y: i32,
        t: &str,
        col: u32,
        a: u32,
    ) -> i32 {
        let s = self.s;
        self.c.draw_text_q6(f, x_q6 * s, y * s, t, col, a) / s
    }

    /// Draws `t` into at most `max_w` logical pixels, ending in an ellipsis when it does not fit.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_fit(
        &mut self,
        f: &Font<'_>,
        x: i32,
        y: i32,
        max_w: i32,
        t: &str,
        col: u32,
        a: u32,
    ) -> i32 {
        let s = self.s;
        let end = self.c.draw_text_fit(f, x * s, y * s, max_w * s, t, col, a);
        (end + s - 1) / s
    }

    /// Draws `t` so that it ends at the logical x `right`, vertically centred in a row of height
    /// `h` starting at `y`. The device-pixel position is exact (no rounding to logical pixels).
    pub fn text_right(&mut self, f: &Font<'_>, right: i32, y: i32, h: i32, t: &str, col: u32) {
        let s = self.s;
        let x = right * s * Q6 - f.measure_q6(t);
        let ty = y * s + (h * s - f.line_height()) / 2;
        self.c.draw_text_q6(f, x, ty, t, col, 255);
    }

    /// Draws `t` vertically centred in a row of height `h` starting at `y`; returns the pen x.
    pub fn text_row(&mut self, f: &Font<'_>, x: i32, y: i32, h: i32, t: &str, col: u32) -> i32 {
        let s = self.s;
        let ty = y * s + (h * s - f.line_height()) / 2;
        let end = self.c.draw_text(f, x * s, ty, t, col, 255);
        (end + s - 1) / s
    }

    /// Draws `t` centred horizontally on the logical x `cx` (sub-pixel exact) with its line box
    /// at `y`.
    pub fn text_centered(&mut self, f: &Font<'_>, cx: i32, y: i32, t: &str, col: u32) {
        let s = self.s;
        let x = cx * s * Q6 - f.measure_q6(t) / 2;
        self.c.draw_text_q6(f, x, y * s, t, col, 255);
    }
}
