//! The desktop: window manager, dock, top bar and built-in apps (Terminal, Monitor, About).
//! Layout is relative to the screen size and re-flows when the host window is resized.
use crate::gfx::{self, Canvas, rgb};
use crate::input::{Event, key_char};
use crate::mm::{self, frame};
use alloc::{format, string::String, vec::Vec};
use fsh::{Proc, Shell};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Terminal,
    Monitor,
    About,
}

pub struct Win {
    kind: Kind,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    title: &'static str,
    pid: u32,
    restore: Option<(i32, i32, i32, i32)>, // set while maximized
}

#[derive(Clone, Copy)]
enum Grab {
    None,
    Move(i32, i32),
    Size(i32, i32),
}

pub struct Desktop {
    pub w: i32,
    pub h: i32,
    pub scale: i32,
    wins: Vec<Win>, // last = top
    mx: i32,
    my: i32,
    grab: Grab,
    lines: Vec<(String, bool)>,
    input: String,
    shell: Shell,
    hist_pos: Option<usize>,
    next_pid: u32,
    ctrl: bool,
    shift: bool,
    pub dirty: bool,
    pub frames: u64,
}

const TITLE_H: i32 = 30;
const TOP_BAR: i32 = 26;
const DOCK_AREA: i32 = 100;
const MIN_WIN_W: i32 = 240;
const MIN_WIN_H: i32 = 120;
const DOCK: [(&str, Option<Kind>, u32); 6] = [
    ("Terminal", Some(Kind::Terminal), rgb(40, 44, 60)),
    ("Monitor", Some(Kind::Monitor), rgb(52, 168, 120)),
    ("About", Some(Kind::About), rgb(90, 120, 230)),
    ("Files", None, rgb(230, 170, 60)),
    ("Editor", None, rgb(200, 90, 130)),
    ("Settings", None, rgb(130, 130, 150)),
];

pub fn uptime_ms() -> u64 {
    let (cnt, frq): (u64, u64);
    // SAFETY: reading the generic timer counter registers has no side effects.
    unsafe {
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) cnt, options(nomem, nostack));
        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) frq, options(nomem, nostack));
    }
    assert!(
        frq != 0,
        "CNTFRQ_EL0 is zero: the firmware did not program the generic timer"
    );
    cnt * 1000 / frq
}

impl Desktop {
    pub fn new(w: i32, h: i32, scale: i32) -> Self {
        let mut d = Desktop {
            w,
            h,
            scale,
            wins: Vec::new(),
            mx: w / 2,
            my: h / 2,
            grab: Grab::None,
            lines: Vec::new(),
            input: String::new(),
            shell: Shell::new(),
            hist_pos: None,
            next_pid: 100,
            ctrl: false,
            shift: false,
            dirty: true,
            frames: 0,
        };
        crate::sys::klog("desktop started");
        d.lines.push((
            format!(
                "Ferrite OS {} - fsh with {} commands. Type 'help'.",
                env!("CARGO_PKG_VERSION"),
                fsh::command_names().len()
            ),
            false,
        ));
        d.open(Kind::About);
        d.open(Kind::Monitor);
        d.open(Kind::Terminal);
        d
    }

    /// Re-flows the desktop after the screen size changed.
    pub fn resize(&mut self, w: i32, h: i32, scale: i32) {
        (self.w, self.h, self.scale) = (w, h, scale);
        self.mx = self.mx.clamp(0, w - 1);
        self.my = self.my.clamp(0, h - 1);
        for i in 0..self.wins.len() {
            if self.wins[i].restore.is_some() {
                self.fit_max(i);
            } else {
                self.clamp_win(i);
            }
        }
        self.dirty = true;
    }

    fn max_rect(&self) -> (i32, i32, i32, i32) {
        (
            0,
            TOP_BAR,
            self.w,
            (self.h - TOP_BAR - DOCK_AREA).max(MIN_WIN_H),
        )
    }

    fn fit_max(&mut self, i: usize) {
        let (x, y, w, h) = self.max_rect();
        let win = &mut self.wins[i];
        (win.x, win.y, win.w, win.h) = (x, y, w, h);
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

    fn open(&mut self, k: Kind) {
        if let Some(i) = self.wins.iter().position(|w| w.kind == k) {
            let w = self.wins.remove(i);
            self.wins.push(w);
            return;
        }
        let n = self.wins.len() as i32;
        let (w, h, title) = match k {
            Kind::Terminal => (700, 380, "Terminal"),
            Kind::Monitor => (360, 250, "System Monitor"),
            Kind::About => (400, 220, "About Ferrite"),
        };
        self.wins.push(Win {
            kind: k,
            x: 40 + n * 60,
            y: TOP_BAR + 40 + n * 44,
            w,
            h,
            title,
            pid: {
                self.next_pid += 1;
                self.next_pid
            },
            restore: None,
        });
        let i = self.wins.len() - 1;
        self.clamp_win(i);
        // new windows open fully visible and clear of the dock when they fit
        let (sw, sh) = (self.w, self.h);
        let win = &mut self.wins[i];
        win.x = win.x.clamp(8, (sw - win.w - 8).max(8));
        win.y = win
            .y
            .clamp(TOP_BAR + 8, (sh - win.h - DOCK_AREA).max(TOP_BAR + 8));
    }

    fn dock_rect(&self, i: usize) -> (i32, i32, i32, i32) {
        let n = DOCK.len() as i32;
        let total = n * 64 + (n - 1) * 14;
        (
            (self.w / 2 - total / 2 + i as i32 * 78).max(0),
            self.h - 84,
            64,
            64,
        )
    }

    pub fn handle(&mut self, e: Event) {
        self.dirty = true;
        match (e.kind, e.code) {
            (3, 0) => self.mx = (e.value as i64 * self.w as i64 / 32768) as i32,
            (3, 1) => self.my = (e.value as i64 * self.h as i64 / 32768) as i32,
            (2, 0) => self.mx = (self.mx + e.value as i32).clamp(0, self.w - 1),
            (2, 1) => self.my = (self.my + e.value as i32).clamp(0, self.h - 1),
            (1, 0x110) => {
                if e.value == 1 {
                    self.click()
                } else {
                    self.grab = Grab::None
                }
            }
            (1, 42 | 54) => self.shift = e.value != 0,
            (1, 29 | 97) => self.ctrl = e.value != 0,
            (1, code) if e.value != 0 => self.key(code),
            _ => {}
        }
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

    fn click(&mut self) {
        let (mx, my) = (self.mx, self.my);
        for (i, item) in DOCK.iter().enumerate() {
            let (x, y, w, h) = self.dock_rect(i);
            if mx >= x && mx < x + w && my >= y && my < y + h {
                if let Some(k) = item.1 {
                    self.open(k);
                }
                return;
            }
        }
        let Some(i) = self
            .wins
            .iter()
            .rposition(|w| mx >= w.x && mx < w.x + w.w && my >= w.y && my < w.y + w.h)
        else {
            return;
        };
        let win = self.wins.remove(i);
        let (wx, wy) = (win.x, win.y);
        let in_title = my < wy + TITLE_H;
        let hit = |cx: i32, cy: i32| (mx - cx).pow(2) + (my - cy).pow(2) <= 64;
        if in_title && hit(wx + 18, wy + 15) {
            return; // close: window dropped
        }
        self.wins.push(win);
        let top = self.wins.len() - 1;
        if in_title && hit(wx + 58, wy + 15) {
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

    fn key(&mut self, code: u16) {
        if self.wins.last().map(|w| w.kind) != Some(Kind::Terminal) {
            return;
        }
        match code {
            28 => {
                let cmd = core::mem::take(&mut self.input);
                self.hist_pos = None;
                let prompt = self.shell.prompt();
                self.push_text(&format!("{prompt}{cmd}"), false);
                self.run(&cmd);
            }
            14 => {
                self.input.pop();
            }
            15 => self.complete(),
            103 | 108 => self.history(code == 103),
            38 if self.ctrl => {
                self.lines.clear();
            }
            46 if self.ctrl => {
                self.push_text(&format!("{}{}^C", self.shell.prompt(), self.input), false);
                self.input.clear();
            }
            22 if self.ctrl => self.input.clear(),
            _ if self.ctrl => {}
            c => {
                if let Some(ch) = key_char(c, self.shift)
                    && self.input.len() < 400
                {
                    self.input.push(ch);
                }
            }
        }
    }

    /// Terminal width in character cells (glyphs are 16 px wide at scale 2).
    fn term_cols(&self) -> usize {
        let w = self
            .wins
            .iter()
            .rev()
            .find(|w| w.kind == Kind::Terminal)
            .map(|w| w.w)
            .unwrap_or(700);
        (((w - 28) / 16).max(20)) as usize
    }

    /// Appends text to the scrollback, expanding tabs and wrapping at the terminal width.
    fn push_text(&mut self, text: &str, err: bool) {
        let cols = self.term_cols();
        for raw in text.split('\n') {
            let line: String = raw.replace('\r', "").replace('\t', "    ");
            let chars: Vec<char> = line.chars().collect();
            if chars.is_empty() {
                self.lines.push((String::new(), err));
            }
            for ch in chars.chunks(cols) {
                self.lines.push((ch.iter().collect(), err));
            }
        }
        if self.lines.len() > 1000 {
            self.lines.drain(..self.lines.len() - 1000);
        }
    }

    fn history(&mut self, up: bool) {
        let n = self.shell.history.len();
        if n == 0 {
            return;
        }
        let pos = match (self.hist_pos, up) {
            (None, true) => Some(n - 1),
            (Some(p), true) => Some(p.saturating_sub(1)),
            (Some(p), false) if p + 1 < n => Some(p + 1),
            _ => None,
        };
        self.hist_pos = pos;
        self.input = pos
            .map(|p| self.shell.history[p].clone())
            .unwrap_or_default();
    }

    fn complete(&mut self) {
        let (start, cands) = self.shell.complete(&self.input);
        match cands.len() {
            0 => {}
            1 => {
                self.input.truncate(start);
                self.input.push_str(&cands[0]);
                if !cands[0].ends_with('/') {
                    self.input.push(' ');
                }
            }
            _ => {
                // extend to the longest common prefix, then list the candidates
                let first: Vec<char> = cands[0].chars().collect();
                let mut common = first.len();
                for c in &cands[1..] {
                    common = common.min(
                        first
                            .iter()
                            .zip(c.chars())
                            .take_while(|(a, b)| **a == *b)
                            .count(),
                    );
                }
                let prefix: String = first[..common].iter().collect();
                let listing = cands.join("  ");
                let prompt = self.shell.prompt();
                self.push_text(&format!("{prompt}{}", self.input), false);
                self.push_text(&listing, false);
                self.input.truncate(start);
                self.input.push_str(&prefix);
            }
        }
    }

    fn run(&mut self, cmd: &str) {
        if cmd.trim().is_empty() {
            return;
        }
        let cols = self.term_cols();
        self.shell.env.insert("COLUMNS".into(), format!("{cols}"));
        self.shell.vfs.now = crate::sys::unix_time();
        let procs: Vec<Proc> = self
            .wins
            .iter()
            .map(|w| Proc {
                pid: w.pid,
                name: w.title.into(),
                state: 'S',
                mem_kib: 256,
            })
            .chain(
                crate::sched::snapshot()
                    .into_iter()
                    .map(|(id, name, st, ticks)| Proc {
                        pid: 500 + id,
                        name,
                        state: match st {
                            crate::sched::State::Running => 'R',
                            crate::sched::State::Ready => 'R',
                            crate::sched::State::Sleeping(_) | crate::sched::State::Blocked => 'S',
                            crate::sched::State::Dead => 'Z',
                        },
                        mem_kib: 64 + ticks / 1000,
                    }),
            )
            .chain(core::iter::once(Proc {
                pid: 1,
                name: "kernel".into(),
                state: 'R',
                mem_kib: 1024,
            }))
            .collect();
        let mut host = crate::sys::KernelHost {
            screen: ((self.w * self.scale) as u32, (self.h * self.scale) as u32),
            procs,
            killed: Vec::new(),
        };
        let out = self.shell.exec_line(&mut host, cmd);
        if out.clear {
            self.lines.clear();
        }
        let (o, e) = (
            String::from_utf8_lossy(&out.out).into_owned(),
            String::from_utf8_lossy(&out.err).into_owned(),
        );
        if !o.is_empty() {
            self.push_text(o.strip_suffix('\n').unwrap_or(&o), false);
        }
        if !e.is_empty() {
            self.push_text(e.strip_suffix('\n').unwrap_or(&e), true);
        }
        for pid in host.killed {
            if pid >= 500 {
                crate::sched::kill(pid - 500);
            }
            self.wins.retain(|w| w.pid != pid);
        }
        if out.exit.is_some() {
            self.push_text(
                "logout (the terminal stays open until login arrives in M8)",
                false,
            );
        }
    }

    pub fn render(&mut self, c: &mut Canvas) {
        self.frames += 1;
        c.reset_clip();
        c.vgrad(0, 0, self.w, self.h, rgb(18, 24, 56), rgb(88, 40, 96));
        c.text(self.w - 330, TOP_BAR + 30, "FERRITE", rgb(120, 96, 150), 5);
        let n = self.wins.len();
        for i in 0..n {
            self.draw_win(c, i, i + 1 == n);
        }
        c.reset_clip();
        // top bar
        c.rect_a(0, 0, self.w, TOP_BAR, 0, 150);
        c.text(12, 9, "Ferrite", rgb(255, 255, 255), 1);
        let t = uptime_ms() / 1000;
        let clock = format!("up {:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60);
        let res = format!(
            "{}x{}{}",
            self.w * self.scale,
            self.h * self.scale,
            if self.scale > 1 { " @2x" } else { "" }
        );
        let cx = self.w - 12 - clock.len() as i32 * 8;
        c.text(cx, 9, &clock, rgb(220, 220, 240), 1);
        c.text(
            cx - 24 - res.len() as i32 * 8,
            9,
            &res,
            rgb(150, 160, 190),
            1,
        );
        // dock
        let (x0, y0, ..) = self.dock_rect(0);
        c.rrect(
            x0 - 16,
            y0 - 12,
            DOCK.len() as i32 * 78 + 2,
            90,
            22,
            rgb(255, 255, 255),
            50,
            false,
        );
        for (i, (name, kind, col)) in DOCK.iter().enumerate() {
            let (x, y, w, h) = self.dock_rect(i);
            let hot = self.mx >= x && self.mx < x + w && self.my >= y && self.my < y + h;
            let lift = if hot { 6 } else { 0 };
            c.rrect(
                x,
                y - lift,
                w,
                h,
                16,
                *col,
                if kind.is_some() { 255 } else { 150 },
                false,
            );
            c.glyph(
                x + 20,
                y + 16 - lift,
                name.chars().next().unwrap_or('?'),
                rgb(255, 255, 255),
                3,
            );
            if kind
                .map(|k| self.wins.iter().any(|w| w.kind == k))
                .unwrap_or(false)
            {
                c.rect(x + 28, y + 70, 8, 3, rgb(255, 255, 255));
            }
            if hot {
                c.text(
                    x + 32 - name.len() as i32 * 4,
                    y - 24,
                    name,
                    rgb(255, 255, 255),
                    1,
                );
            }
        }
        gfx::cursor(c, self.mx, self.my);
        self.dirty = false;
    }

    fn draw_win(&self, c: &mut Canvas, i: usize, focused: bool) {
        let w = &self.wins[i];
        c.reset_clip();
        c.shadow(w.x, w.y, w.w, w.h);
        c.rrect(w.x, w.y, w.w, w.h, 10, rgb(28, 30, 40), 255, false);
        let tb = if focused {
            rgb(58, 62, 84)
        } else {
            rgb(42, 44, 58)
        };
        c.rrect(w.x, w.y, w.w, TITLE_H, 10, tb, 255, true);
        c.rrect(w.x + 11, w.y + 8, 14, 14, 7, rgb(255, 95, 86), 255, false);
        c.rrect(w.x + 31, w.y + 8, 14, 14, 7, rgb(255, 189, 46), 255, false);
        c.rrect(w.x + 51, w.y + 8, 14, 14, 7, rgb(39, 201, 63), 255, false);
        c.set_clip(w.x + 72, w.y, w.w - 80, TITLE_H);
        c.text(
            w.x + w.w / 2 - w.title.len() as i32 * 4,
            w.y + 11,
            w.title,
            rgb(230, 230, 240),
            1,
        );
        // resize grip
        c.set_clip(w.x, w.y, w.w, w.h);
        for k in 0..3 {
            let o = 6 + k * 5;
            for d in 0..o {
                c.rect(
                    w.x + w.w - 3 - d,
                    w.y + w.h - 3 - (o - d),
                    1,
                    1,
                    rgb(110, 114, 140),
                );
            }
        }
        // content area: everything below is clipped to the window body
        c.set_clip(w.x + 1, w.y + TITLE_H, w.w - 2, w.h - TITLE_H - 1);
        let (cx, cy) = (w.x + 14, w.y + TITLE_H + 12);
        let fg = rgb(210, 220, 235);
        match w.kind {
            Kind::Terminal => {
                let rows = (((w.h - TITLE_H - 24) / 18).max(2)) as usize;
                let shown = self.lines.len().min(rows - 1);
                for (n, (l, err)) in self.lines[self.lines.len() - shown..].iter().enumerate() {
                    let col = if *err {
                        rgb(240, 120, 120)
                    } else {
                        rgb(150, 230, 170)
                    };
                    c.text(cx, cy + n as i32 * 18, l, col, 2);
                }
                let y = cy + shown as i32 * 18;
                let prompt = format!("{}{}", self.shell.prompt(), self.input);
                let end = c.text(cx, y, &prompt, fg, 2);
                if (uptime_ms() / 500).is_multiple_of(2) {
                    c.rect(end, y, 10, 14, fg);
                }
            }
            Kind::Monitor => {
                let (free, total) = (frame::free_count(), frame::total());
                let used = total - free;
                let heap = crate::ALLOC.used();
                let heap_total = mm::HEAP_FRAMES * mm::PAGE;
                let rows = [
                    format!("Uptime   {}s", uptime_ms() / 1000),
                    format!("Frames   {} used / {}", used, total),
                    format!("Heap     {} / {} KiB", heap / 1024, heap_total / 1024),
                    format!("Redraws  {}", self.frames),
                    format!(
                        "Screen   {}x{} (ui {}x)",
                        self.w * self.scale,
                        self.h * self.scale,
                        self.scale
                    ),
                ];
                for (n, r) in rows.iter().enumerate() {
                    c.text(cx, cy + n as i32 * 20, r, fg, 1);
                }
                let bw = (w.w - 28).max(40);
                let by = cy + 120;
                c.rrect(cx, by, bw, 14, 7, rgb(60, 64, 80), 255, false);
                c.rrect(
                    cx,
                    by,
                    ((bw as usize * used / total) as i32).max(14),
                    14,
                    7,
                    rgb(52, 168, 120),
                    255,
                    false,
                );
                c.rrect(cx, by + 24, bw, 14, 7, rgb(60, 64, 80), 255, false);
                c.rrect(
                    cx,
                    by + 24,
                    ((bw as usize * heap / heap_total) as i32).max(14),
                    14,
                    7,
                    rgb(90, 120, 230),
                    255,
                    false,
                );
            }
            Kind::About => {
                c.text(cx, cy, "Ferrite OS", rgb(255, 255, 255), 3);
                let lines = [
                    format!("version {}", env!("CARGO_PKG_VERSION")),
                    "100% Rust, aarch64".into(),
                    "W^X MMU, frame allocator, heap".into(),
                    "virtio gpu + input, resizable display".into(),
                    "Next: interrupts, processes (M3-M4)".into(),
                ];
                for (n, l) in lines.iter().enumerate() {
                    c.text(cx, cy + 40 + n as i32 * 20, l, rgb(170, 178, 200), 1);
                }
            }
        }
        c.reset_clip();
    }
}
