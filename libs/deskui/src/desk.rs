//! Window manager state: windows, focus, pointer, grabs, timers and damage tracking.
use crate::term::TermBuf;
use crate::theme::*;
use alloc::{format, string::String, vec::Vec};
use crate::gx::Gx;
use gfx::{Fonts, Pointer};
use wm::{Rect, Region};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Terminal,
    Monitor,
    About,
}

impl Kind {
    pub const fn title(self) -> &'static str {
        match self {
            Kind::Terminal => "Terminal",
            Kind::Monitor => "System Monitor",
            Kind::About => "About Ferrite",
        }
    }
}

/// The dock entries: label, the app it opens (`None` = not available yet).
pub const DOCK: [(&str, Option<Kind>); 6] = [
    ("Terminal", Some(Kind::Terminal)),
    ("Monitor", Some(Kind::Monitor)),
    ("About", Some(Kind::About)),
    ("Files", None),
    ("Editor", None),
    ("Settings", None),
];

#[derive(Clone, Debug)]
pub struct Win {
    pub kind: Kind,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub title: &'static str,
    pub pid: u32,
    restore: Option<(i32, i32, i32, i32)>, // set while maximised
}

impl Win {
    pub fn is_maximized(&self) -> bool {
        self.restore.is_some()
    }
    fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug)]
enum Grab {
    None,
    Move(i32, i32),
    Size(i32, i32),
}

/// System numbers shown by the System Monitor; gathered by the kernel once a second.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub uptime_s: u64,
    pub frames_used: usize,
    pub frames_total: usize,
    pub heap_used_kib: usize,
    pub heap_total_kib: usize,
    pub tasks: usize,
    /// Frames the desktop has repainted (filled in by [`Desk::tick`]).
    pub redraws: u64,
    pub screen_w: u32,
    pub screen_h: u32,
    pub scale: u32,
}

/// `HH:MM:SS`.
pub fn fmt_uptime(secs: u64) -> String {
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// Kibibytes as "812 KiB" or "12.5 MiB" (one decimal, rounded down).
pub fn fmt_mib(kib: usize) -> String {
    if kib < 1024 {
        format!("{kib} KiB")
    } else {
        format!("{}.{} MiB", kib / 1024, (kib % 1024) * 10 / 1024)
    }
}

fn rc(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(x, y, w.max(0) as u32, h.max(0) as u32)
}

fn inflate(r: (i32, i32, i32, i32), m: i32) -> Rect {
    rc(r.0 - m, r.1 - m, r.2 + 2 * m, r.3 + 2 * m)
}

#[derive(PartialEq)]
struct Snap {
    wins: Vec<(Kind, (i32, i32, i32, i32))>,
    cursor: (i32, i32),
    hover: Option<usize>,
}

pub struct Desk {
    pub w: i32,
    pub h: i32,
    pub scale: i32,
    pub(crate) wins: Vec<Win>, // last = top
    pub(crate) mx: i32,
    pub(crate) my: i32,
    grab: Grab,
    pub term: TermBuf,
    pub(crate) fonts: Fonts,
    pub(crate) pointer: Pointer,
    pub(crate) version: &'static str,
    pub(crate) stats: Stats,
    pub(crate) caret_on: bool,
    pub(crate) clock_s: u64,
    next_pid: u32,
    damage: Region,
    /// Frames repainted since boot.
    pub frames: u64,
}

impl Desk {
    /// The device-size fonts of a UI scale (1 or 2); any other scale is a programming error.
    fn fonts_for(scale: i32) -> Fonts {
        Fonts::for_scale(scale).unwrap_or_else(|| panic!("unsupported UI scale {scale} (1 or 2)"))
    }

    fn pointer_for(scale: i32) -> Pointer {
        Pointer::for_scale(scale).unwrap_or_else(|| panic!("unsupported UI scale {scale} (1 or 2)"))
    }

    /// A desktop of `w` x `h` logical pixels drawn on a canvas `scale` (1 or 2) times larger.
    pub fn new(w: i32, h: i32, scale: i32, version: &'static str) -> Self {
        let mut d = Desk {
            w,
            h,
            scale,
            wins: Vec::new(),
            mx: w / 2,
            my: h / 2,
            grab: Grab::None,
            term: TermBuf::new(),
            fonts: Self::fonts_for(scale),
            pointer: Self::pointer_for(scale),
            version,
            stats: Stats::default(),
            caret_on: true,
            clock_s: 0,
            next_pid: 100,
            damage: Region::new(rc(0, 0, w, h), 8),
            frames: 0,
        };
        d.stats.scale = scale as u32;
        d.stats.screen_w = (w * scale) as u32;
        d.stats.screen_h = (h * scale) as u32;
        d.open(Kind::About);
        d.open(Kind::Monitor);
        d.open(Kind::Terminal);
        d.damage_all();
        d
    }

    pub fn fonts(&self) -> &Fonts {
        &self.fonts
    }

    // ---- geometry ------------------------------------------------------------------------

    /// The area maximised windows fill.
    pub fn max_rect(&self) -> (i32, i32, i32, i32) {
        (
            0,
            TOP_BAR,
            self.w,
            (self.h - TOP_BAR - DOCK_AREA).max(MIN_WIN_H),
        )
    }

    /// Where a window of `kind` opens: side by side when the screen is wide enough, otherwise
    /// cascaded; always inside the screen and clear of the dock when it fits.
    pub fn slot(&self, kind: Kind) -> (i32, i32, i32, i32) {
        let f = &self.fonts;
        let (aw, ah) = crate::paint::about_size(f, self.scale);
        let (mw, mh) = crate::paint::monitor_size();
        let y0 = TOP_BAR + 24;
        let area_h = (self.h - DOCK_AREA - y0).max(MIN_WIN_H);
        let right_w = aw.max(mw);
        let wide = self.w >= 3 * 24 + right_w + 480;
        let (tw, th, tx) = if wide {
            ((self.w - 72 - right_w).min(760), area_h.min(560), 24)
        } else {
            ((self.w - 48).clamp(MIN_WIN_W, 760), area_h.min(440), 24)
        };
        let col_x = tx + tw + 24;
        let (x, y, w, h) = match kind {
            Kind::Terminal => (tx, y0, tw, th),
            Kind::Monitor if wide => (col_x, y0, mw, mh),
            Kind::About if wide => (col_x, y0 + mh + 24, aw, ah),
            Kind::Monitor => (self.w - mw - 24, y0 + 32, mw, mh),
            Kind::About => (24 + 32, y0 + 64, aw, ah),
        };
        let w = w.min(self.w - 16).max(MIN_WIN_W.min(self.w - 16));
        let h = h
            .min(self.h - TOP_BAR - 24)
            .max(MIN_WIN_H.min(self.h - TOP_BAR - 24));
        let x = x.clamp(8, (self.w - w - 8).max(8));
        let y = y.clamp(TOP_BAR + 8, (self.h - h - DOCK_AREA).max(TOP_BAR + 8));
        (x, y, w, h)
    }

    /// Keeps a window inside the screen: size capped, title bar always reachable.
    fn clamp_win(&mut self, i: usize) {
        let (sw, sh) = (self.w, self.h);
        let win = &mut self.wins[i];
        win.w = win.w.min(sw - 16).max(MIN_WIN_W.min(sw - 16));
        win.h = win
            .h
            .min(sh - TOP_BAR - 24)
            .max(MIN_WIN_H.min(sh - TOP_BAR - 24));
        win.x = win.x.clamp(-(win.w - 90), sw - 90);
        win.y = win.y.clamp(TOP_BAR, (sh - 40).max(TOP_BAR));
    }

    fn fit_max(&mut self, i: usize) {
        let (x, y, w, h) = self.max_rect();
        let win = &mut self.wins[i];
        (win.x, win.y, win.w, win.h) = (x, y, w, h);
    }

    /// Frame rectangle of dock icon `i` (not lifted).
    pub fn dock_icon(&self, i: usize) -> (i32, i32, i32, i32) {
        let (px, py, ..) = self.dock_panel();
        (
            px + DOCK_PAD + i as i32 * (DOCK_ICON + DOCK_GAP),
            py + DOCK_PAD,
            DOCK_ICON,
            DOCK_ICON,
        )
    }

    /// The dock's background panel.
    pub fn dock_panel(&self) -> (i32, i32, i32, i32) {
        let n = DOCK.len() as i32;
        let w = n * DOCK_ICON + (n - 1) * DOCK_GAP + 2 * DOCK_PAD;
        ((self.w - w) / 2, self.h - DOCK_BOTTOM - DOCK_H, w, DOCK_H)
    }

    fn dock_hit(&self, x: i32, y: i32) -> Option<usize> {
        (0..DOCK.len()).find(|&i| {
            let (ix, iy, iw, ih) = self.dock_icon(i);
            x >= ix && x < ix + iw && y >= iy - 4 && y < iy + ih
        })
    }

    /// Area redrawn when the dock hover or tooltip changes.
    fn dock_damage(&self) -> Rect {
        let (x, y, w, h) = self.dock_panel();
        rc(x - 16, y - 56, w + 32, h + 64)
    }

    /// The Terminal's text area geometry: (origin x, origin y, columns, rows).
    pub fn term_grid(&self) -> (i32, i32, usize, usize) {
        match self.wins.iter().rev().find(|w| w.kind == Kind::Terminal) {
            Some(w) => Self::grid_of(w),
            None => (0, 0, 80, 24),
        }
    }

    pub(crate) fn grid_of(w: &Win) -> (i32, i32, usize, usize) {
        let cols = ((w.w - 2 * PAD) / 8).max(1) as usize;
        let rows = ((w.h - TITLE_H - 24) / TERM_ROW).max(1) as usize;
        (w.x + PAD, w.y + TITLE_H + 12, cols, rows)
    }

    /// Terminal width in character cells.
    pub fn term_cols(&self) -> usize {
        self.term_grid().2
    }

    pub fn windows(&self) -> &[Win] {
        &self.wins
    }

    /// The focused (top) window's kind.
    pub fn top_kind(&self) -> Option<Kind> {
        self.wins.last().map(|w| w.kind)
    }

    // ---- damage --------------------------------------------------------------------------

    pub fn damage_rect(&mut self, r: Rect) {
        self.damage.add(r);
    }

    pub fn damage_all(&mut self) {
        self.damage.add(rc(0, 0, self.w, self.h));
    }

    /// Marks a window and its shadow for repaint (for example after its content changed).
    pub fn damage_kind(&mut self, k: Kind) {
        if let Some(w) = self.wins.iter().find(|w| w.kind == k) {
            let r = inflate((w.x, w.y, w.w, w.h), SHADOW_MARGIN);
            self.damage.add(r);
        }
    }

    /// True when something needs repainting.
    pub fn has_damage(&self) -> bool {
        !self.damage.is_empty()
    }

    fn snap(&self) -> Snap {
        Snap {
            wins: self
                .wins
                .iter()
                .map(|w| (w.kind, (w.x, w.y, w.w, w.h)))
                .collect(),
            cursor: (self.mx, self.my),
            hover: self.dock_hit(self.mx, self.my),
        }
    }

    /// Runs `f` and damages whatever it changed (windows, focus, pointer, dock hover).
    fn tracked<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = self.snap();
        let r = f(self);
        let after = self.snap();
        if before == after {
            return r;
        }
        for (i, (k, g)) in before.wins.iter().enumerate() {
            if after.wins.get(i) != Some(&(*k, *g)) {
                self.damage.add(inflate(*g, SHADOW_MARGIN));
            }
        }
        for (i, (k, g)) in after.wins.iter().enumerate() {
            if before.wins.get(i) != Some(&(*k, *g)) {
                self.damage.add(inflate(*g, SHADOW_MARGIN));
            }
        }
        // focus moved: both the old and the new top window change their look, and so does the bar
        let (bt, at) = (before.wins.last(), after.wins.last());
        if bt.map(|w| w.0) != at.map(|w| w.0) {
            for t in [bt, at].into_iter().flatten() {
                self.damage.add(inflate(t.1, SHADOW_MARGIN));
            }
            self.damage.add(rc(0, 0, self.w, TOP_BAR));
        }
        if before.cursor != after.cursor {
            for (cx, cy) in [before.cursor, after.cursor] {
                let (x, y, w, h) = self.pointer.bounds(cx, cy);
                self.damage.add(rc(x, y, w, h));
            }
        }
        if before.wins.len() != after.wins.len() {
            // a window opened or closed: the dock's running-app dots change
            let r = self.dock_damage();
            self.damage.add(r);
        }
        if before.hover != after.hover {
            let r = self.dock_damage();
            self.damage.add(r);
        }
        r
    }

    // ---- input ---------------------------------------------------------------------------

    /// Moves the pointer to absolute logical coordinates (clamped to the screen).
    pub fn pointer_to(&mut self, x: i32, y: i32) {
        self.tracked(|d| {
            d.mx = x.clamp(0, d.w - 1);
            d.my = y.clamp(0, d.h - 1);
            d.apply_grab();
        })
    }

    /// Moves the pointer by a relative amount.
    pub fn pointer_by(&mut self, dx: i32, dy: i32) {
        let (x, y) = (self.mx.saturating_add(dx), self.my.saturating_add(dy));
        self.pointer_to(x, y)
    }

    pub fn pointer(&self) -> (i32, i32) {
        (self.mx, self.my)
    }

    /// Primary button pressed (`true`) or released.
    pub fn button(&mut self, down: bool) {
        self.tracked(|d| if down { d.click() } else { d.grab = Grab::None })
    }

    fn apply_grab(&mut self) {
        let (mx, my) = (self.mx, self.my);
        let last = self.wins.len().wrapping_sub(1);
        match (self.grab, self.wins.last_mut()) {
            (Grab::Move(dx, dy), Some(top)) => {
                top.x = mx - dx;
                top.y = (my - dy).max(TOP_BAR);
            }
            (Grab::Size(dx, dy), Some(top)) => {
                top.w = (mx - top.x + dx).max(MIN_WIN_W);
                top.h = (my - top.y + dy).max(MIN_WIN_H);
                top.restore = None;
                self.clamp_win(last);
            }
            _ => {}
        }
    }

    /// Centres of the close and maximise buttons of a window.
    pub fn close_button(w: &Win) -> (i32, i32) {
        (w.x + 20, w.y + TITLE_H / 2)
    }
    pub fn max_button(w: &Win) -> (i32, i32) {
        (w.x + 60, w.y + TITLE_H / 2)
    }

    fn click(&mut self) {
        let (mx, my) = (self.mx, self.my);
        if let Some(i) = self.dock_hit(mx, my) {
            if let Some(k) = DOCK[i].1 {
                self.open(k);
            }
            return;
        }
        let Some(i) = self.wins.iter().rposition(|w| w.contains(mx, my)) else {
            return;
        };
        let win = self.wins.remove(i);
        let in_title = my < win.y + TITLE_H;
        let hit = |(cx, cy): (i32, i32)| (mx - cx).pow(2) + (my - cy).pow(2) <= 64;
        if in_title && hit(Self::close_button(&win)) {
            return; // close: the window is dropped
        }
        let maximize = in_title && hit(Self::max_button(&win));
        let (wx, wy) = (win.x, win.y);
        self.wins.push(win);
        let top = self.wins.len() - 1;
        if maximize {
            self.toggle_max(top);
        } else if mx >= wx + self.wins[top].w - 20 && my >= wy + self.wins[top].h - 20 {
            self.grab = Grab::Size(wx + self.wins[top].w - mx, wy + self.wins[top].h - my);
        } else if in_title {
            if self.wins[top].restore.is_some() {
                self.toggle_max(top);
            }
            let w = &self.wins[top];
            self.grab = Grab::Move(mx - w.x, my - w.y);
        }
    }

    fn toggle_max(&mut self, i: usize) {
        if let Some((x, y, w, h)) = self.wins[i].restore.take() {
            let win = &mut self.wins[i];
            (win.x, win.y, win.w, win.h) = (x, y, w, h);
            self.clamp_win(i);
        } else {
            let win = &mut self.wins[i];
            win.restore = Some((win.x, win.y, win.w, win.h));
            self.fit_max(i);
        }
    }

    /// Opens an app window, or raises it if it is already open.
    pub fn open(&mut self, k: Kind) {
        self.tracked(|d| {
            if let Some(i) = d.wins.iter().position(|w| w.kind == k) {
                let w = d.wins.remove(i);
                d.wins.push(w);
                return;
            }
            let (x, y, w, h) = d.slot(k);
            d.next_pid += 1;
            d.wins.push(Win {
                kind: k,
                x,
                y,
                w,
                h,
                title: k.title(),
                pid: d.next_pid,
                restore: None,
            });
        })
    }

    /// Closes every window with this process id (used by `kill`).
    pub fn close_pid(&mut self, pid: u32) {
        self.tracked(|d| d.wins.retain(|w| w.pid != pid))
    }

    /// Re-flows the desktop after the screen size changed.
    pub fn resize(&mut self, w: i32, h: i32, scale: i32) {
        (self.w, self.h, self.scale) = (w, h, scale);
        self.fonts = Self::fonts_for(scale);
        self.pointer = Self::pointer_for(scale);
        self.stats.scale = scale as u32;
        self.stats.screen_w = (w * scale) as u32;
        self.stats.screen_h = (h * scale) as u32;
        self.mx = self.mx.clamp(0, w - 1);
        self.my = self.my.clamp(0, h - 1);
        for i in 0..self.wins.len() {
            if self.wins[i].restore.is_some() {
                self.fit_max(i);
            } else {
                self.clamp_win(i);
            }
        }
        self.damage = Region::new(rc(0, 0, w, h), 8);
        self.damage_all();
    }

    // ---- time ----------------------------------------------------------------------------

    /// Advances the clock, caret blink and monitor numbers; damages only what changed. `gather` is
    /// called at most once per second to read the system statistics.
    pub fn tick(&mut self, now_ms: u64, gather: impl FnOnce() -> Stats) {
        let on = (now_ms / 500).is_multiple_of(2);
        if on != self.caret_on {
            self.caret_on = on;
            if self.top_kind() == Some(Kind::Terminal) {
                let r = self.caret_rect();
                self.damage.add(r);
            }
        }
        let s = now_ms / 1000;
        if s != self.clock_s || self.frames == 0 {
            self.clock_s = s;
            self.damage.add(rc(self.w - 320, 0, 320, TOP_BAR));
            let mut st = gather();
            st.redraws = self.frames;
            st.scale = self.scale as u32;
            st.screen_w = (self.w * self.scale) as u32;
            st.screen_h = (self.h * self.scale) as u32;
            if st != self.stats {
                self.stats = st;
                self.damage_kind(Kind::Monitor);
            }
        }
    }

    /// Rectangle of the terminal's caret cell (and the rest of the input line).
    pub fn caret_rect(&self) -> Rect {
        match self.wins.iter().rev().find(|w| w.kind == Kind::Terminal) {
            Some(w) => {
                let (ox, oy, _, rows) = Self::grid_of(w);
                let row = self.term.lines.len().min(rows.saturating_sub(1));
                rc(ox, oy + row as i32 * TERM_ROW, w.w - 2 * PAD, TERM_ROW)
            }
            None => rc(0, 0, 0, 0),
        }
    }

    /// Statistics as last gathered.
    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    // ---- rendering -----------------------------------------------------------------------

    /// Repaints the damaged region into `c` (which must be `w * scale` x `h * scale` device
    /// pixels) and returns the rectangles that changed in device pixels, for the caller to present.
    /// Empty when nothing was damaged.
    pub fn render<S: AsRef<[u32]> + AsMut<[u32]>>(&mut self, c: &mut gfx::Canvas<S>) -> Vec<Rect> {
        let rects = self.damage.take();
        if rects.is_empty() {
            return rects;
        }
        let s = self.scale;
        {
            let mut g = Gx::new(c, s);
            for r in &rects {
                g.set_clip(r.x, r.y, r.w as i32, r.h as i32);
                self.paint(&mut g);
            }
            g.reset_clip();
        }
        self.frames += 1;
        rects
            .into_iter()
            .map(|r| Rect::new(r.x * s, r.y * s, r.w * s as u32, r.h * s as u32))
            .collect()
    }

    /// Repaints the whole screen (no damage bookkeeping): the reference the partial repaints are
    /// tested against.
    pub fn render_full<S: AsRef<[u32]> + AsMut<[u32]>>(&mut self, c: &mut gfx::Canvas<S>) {
        self.damage.clear();
        let mut g = Gx::new(c, self.scale);
        g.reset_clip();
        self.paint(&mut g);
        self.frames += 1;
    }
}
