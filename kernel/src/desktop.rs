//! The desktop: window manager, dock, top bar and three built-in apps (Terminal, Monitor, About).
use crate::gfx::{self, Canvas, blend, rgb};
use crate::input::{Event, key_char};
use crate::mm::{self, frame};
use alloc::{format, string::String, vec::Vec};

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
}

pub struct Desktop {
    pub w: i32,
    pub h: i32,
    wins: Vec<Win>, // last = top
    mx: i32,
    my: i32,
    dragging: Option<(i32, i32)>,
    lines: Vec<String>,
    input: String,
    shift: bool,
    pub dirty: bool,
    pub frames: u64,
}

const TITLE_H: i32 = 30;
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
    cnt * 1000 / frq.max(1)
}

impl Desktop {
    pub fn new(w: i32, h: i32) -> Self {
        let mut d = Desktop {
            w,
            h,
            wins: Vec::new(),
            mx: w / 2,
            my: h / 2,
            dragging: None,
            lines: Vec::new(),
            input: String::new(),
            shift: false,
            dirty: true,
            frames: 0,
        };
        d.lines.push(format!(
            "Ferrite OS {} - type 'help'",
            env!("CARGO_PKG_VERSION")
        ));
        d.open(Kind::About);
        d.open(Kind::Monitor);
        d.open(Kind::Terminal);
        d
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
            x: 60 + n * 70,
            y: 70 + n * 50,
            w,
            h,
            title,
        });
    }

    fn dock_rect(&self, i: usize) -> (i32, i32, i32, i32) {
        let n = DOCK.len() as i32;
        let total = n * 64 + (n - 1) * 14;
        (self.w / 2 - total / 2 + i as i32 * 78, self.h - 84, 64, 64)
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
                    self.dragging = None
                }
            }
            (1, 42 | 54) => self.shift = e.value != 0,
            (1, code) if e.value != 0 => self.key(code),
            _ => {}
        }
        if let (Some((dx, dy)), Some(top)) = (self.dragging, self.wins.last_mut()) {
            top.x = self.mx - dx;
            top.y = (self.my - dy).max(28);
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
        if let Some(i) = self
            .wins
            .iter()
            .rposition(|w| mx >= w.x && mx < w.x + w.w && my >= w.y && my < w.y + w.h)
        {
            let win = self.wins.remove(i);
            let (wx, wy, tb) = (win.x, win.y, my < win.y + TITLE_H);
            let close = tb && (mx - (wx + 18)).pow(2) + (my - (wy + 15)).pow(2) <= 64;
            if !close {
                self.wins.push(win);
                if tb {
                    self.dragging = Some((mx - wx, my - wy));
                }
            }
        }
    }

    fn key(&mut self, code: u16) {
        if self.wins.last().map(|w| w.kind) != Some(Kind::Terminal) {
            return;
        }
        match code {
            28 => {
                let cmd = core::mem::take(&mut self.input);
                self.lines.push(format!("$ {cmd}"));
                self.run(cmd.trim());
            }
            14 => {
                self.input.pop();
            }
            c => {
                if let Some(ch) = key_char(c, self.shift)
                    && self.input.len() < 60
                {
                    self.input.push(ch);
                }
            }
        }
    }

    fn run(&mut self, cmd: &str) {
        let (name, arg) = cmd.split_once(' ').unwrap_or((cmd, ""));
        match name {
            "" => {}
            "help" => self
                .lines
                .push("help clear uptime mem ver echo whoami ls shutdown".into()),
            "clear" => self.lines.clear(),
            "uptime" => self.lines.push(format!(
                "up {}.{:01}s",
                uptime_ms() / 1000,
                uptime_ms() / 100 % 10
            )),
            "mem" => {
                let used = crate::ALLOC.lock().used() / 1024;
                let (free, total) = (frame::free_count(), frame::total());
                self.lines
                    .push(format!("frames free {free}/{total}  heap used {used} KiB"))
            }
            "ver" => self
                .lines
                .push(format!("Ferrite {} aarch64", env!("CARGO_PKG_VERSION"))),
            "echo" => self.lines.push(arg.into()),
            "whoami" => self.lines.push("root (login arrives in M8)".into()),
            "ls" => self.lines.push("no filesystem yet (M6)".into()),
            "shutdown" => crate::semihosting::exit(0),
            _ => self.lines.push(format!("{name}: command not found")),
        }
        let max = 14;
        if self.lines.len() > max {
            self.lines.drain(..self.lines.len() - max);
        }
    }

    pub fn render(&mut self, c: &mut Canvas) {
        self.frames += 1;
        c.vgrad(0, 0, self.w, self.h, rgb(18, 24, 56), rgb(88, 40, 96));
        c.text(self.w - 330, 56, "FERRITE", rgb(120, 96, 150), 5);
        let n = self.wins.len();
        for i in 0..n {
            self.draw_win(c, i, i + 1 == n);
        }
        // top bar
        c.rect_a(0, 0, self.w, 26, 0, 150);
        c.text(12, 9, "Ferrite", rgb(255, 255, 255), 1);
        let t = uptime_ms() / 1000;
        let clock = format!("up {:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60);
        c.text(
            self.w - 12 - clock.len() as i32 * 8,
            9,
            &clock,
            rgb(220, 220, 240),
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
            c.rrect(
                x,
                y - if hot { 6 } else { 0 },
                w,
                h,
                16,
                *col,
                if kind.is_some() { 255 } else { 150 },
                false,
            );
            let initial = name.chars().next().unwrap_or('?');
            c.glyph(
                x + 20,
                y + 16 - if hot { 6 } else { 0 },
                initial,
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
                    y - 22,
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
        c.shadow(w.x, w.y, w.w, w.h);
        c.rrect(w.x, w.y, w.w, w.h, 10, rgb(28, 30, 40), 255, false);
        let tb = if focused {
            rgb(58, 62, 84)
        } else {
            rgb(42, 44, 58)
        };
        c.rrect(w.x, w.y, w.w, TITLE_H, 10, tb, 255, true);
        c.rect(w.x + 14, w.y + 11, 8, 8, rgb(255, 95, 86));
        c.rrect(w.x + 11, w.y + 8, 14, 14, 7, rgb(255, 95, 86), 255, false);
        c.rrect(w.x + 31, w.y + 8, 14, 14, 7, rgb(255, 189, 46), 255, false);
        c.rrect(w.x + 51, w.y + 8, 14, 14, 7, rgb(39, 201, 63), 255, false);
        c.text(
            w.x + w.w / 2 - w.title.len() as i32 * 4,
            w.y + 11,
            w.title,
            rgb(230, 230, 240),
            1,
        );
        let (cx, cy) = (w.x + 14, w.y + TITLE_H + 12);
        let fg = rgb(210, 220, 235);
        match w.kind {
            Kind::Terminal => {
                for (n, l) in self.lines.iter().enumerate() {
                    c.text(cx, cy + n as i32 * 18, l, rgb(150, 230, 170), 2);
                }
                let y = cy + self.lines.len() as i32 * 18;
                let prompt = format!("$ {}", self.input);
                let end = c.text(cx, y, &prompt, fg, 2);
                if (uptime_ms() / 500).is_multiple_of(2) {
                    c.rect(end, y, 10, 14, fg);
                }
            }
            Kind::Monitor => {
                let (free, total) = (frame::free_count(), frame::total());
                let used = total - free;
                let heap = crate::ALLOC.lock().used();
                let heap_total = mm::HEAP_FRAMES * mm::PAGE;
                let rows = [
                    format!("Uptime   {}s", uptime_ms() / 1000),
                    format!("Frames   {} used / {}", used, total),
                    format!("Heap     {} / {} KiB", heap / 1024, heap_total / 1024),
                    format!("Redraws  {}", self.frames),
                    format!("Screen   {}x{}", self.w, self.h),
                ];
                for (n, r) in rows.iter().enumerate() {
                    c.text(cx, cy + n as i32 * 20, r, fg, 1);
                }
                let by = cy + 120;
                c.rrect(cx, by, w.w - 28, 14, 7, rgb(60, 64, 80), 255, false);
                c.rrect(
                    cx,
                    by,
                    ((w.w - 28) as usize * used / total).max(14) as i32,
                    14,
                    7,
                    rgb(52, 168, 120),
                    255,
                    false,
                );
                c.rrect(cx, by + 24, w.w - 28, 14, 7, rgb(60, 64, 80), 255, false);
                c.rrect(
                    cx,
                    by + 24,
                    ((w.w - 28) as usize * heap / heap_total).max(14) as i32,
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
                    "virtio input, ramfb display".into(),
                    "Next: interrupts, processes (M3-M4)".into(),
                ];
                for (n, l) in lines.iter().enumerate() {
                    c.text(cx, cy + 40 + n as i32 * 20, l, blend(fg, 0, 20), 1);
                }
            }
        }
    }
}
