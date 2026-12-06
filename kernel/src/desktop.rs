//! The desktop in the kernel: input events, the shell behind the Terminal window, and the system
//! statistics. Layout, window management, damage tracking and all painting live in the host-tested
//! `deskui` crate; this file only feeds it events, time and numbers.
use crate::gfx::Canvas;
use crate::input::{Event, key_char};
use crate::mm::{self, frame};
use alloc::{format, string::String, vec::Vec};
use deskui::{Desk, Kind, Rect, Stats};
use fsh::{Proc, Shell};

pub struct Desktop {
    desk: Desk,
    shell: Shell,
    hist_pos: Option<usize>,
    ctrl: bool,
    shift: bool,
}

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

/// Reads the numbers the System Monitor shows.
fn gather_stats() -> Stats {
    let total = frame::total();
    Stats {
        uptime_s: uptime_ms() / 1000,
        frames_used: total - frame::free_count(),
        frames_total: total,
        heap_used_kib: crate::ALLOC.used() / 1024,
        heap_total_kib: mm::HEAP_FRAMES * mm::PAGE / 1024,
        tasks: crate::sched::snapshot().len() + 1,
        ..Stats::default()
    }
}

impl Desktop {
    pub fn new(w: i32, h: i32, scale: i32) -> Self {
        crate::sys::klog("desktop started");
        let mut d = Desktop {
            desk: Desk::new(w, h, scale, env!("CARGO_PKG_VERSION")),
            shell: Shell::new(),
            hist_pos: None,
            ctrl: false,
            shift: false,
        };
        let cols = d.desk.term_cols();
        d.desk.term.push_text(
            &format!(
                "Ferrite OS {} - fsh with {} commands. Type 'help'.",
                env!("CARGO_PKG_VERSION"),
                fsh::command_names().len()
            ),
            false,
            cols,
        );
        d.sync_prompt();
        d
    }

    /// Re-flows the desktop after the screen size changed.
    pub fn resize(&mut self, w: i32, h: i32, scale: i32) {
        self.desk.resize(w, h, scale);
    }

    /// Advances clocks and statistics; call about once per timer tick.
    pub fn tick(&mut self) {
        self.desk.tick(uptime_ms(), gather_stats);
    }

    /// Repaints what changed into `c`; returns the rectangles to present.
    pub fn render(&mut self, c: &mut Canvas) -> Vec<Rect> {
        self.desk.render(c)
    }

    fn sync_prompt(&mut self) {
        self.desk.term.prompt = self.shell.prompt();
        self.desk.damage_kind(Kind::Terminal);
    }

    pub fn handle(&mut self, e: Event) {
        let (w, h) = (self.desk.w as i64, self.desk.h as i64);
        let (mx, my) = self.desk.pointer();
        match (e.kind, e.code) {
            (3, 0) => self
                .desk
                .pointer_to((e.value as i64 * w / 32768) as i32, my),
            (3, 1) => self
                .desk
                .pointer_to(mx, (e.value as i64 * h / 32768) as i32),
            (2, 0) => self.desk.pointer_by(e.value as i32, 0),
            (2, 1) => self.desk.pointer_by(0, e.value as i32),
            (1, 0x110) => self.desk.button(e.value == 1),
            (1, 42 | 54) => self.shift = e.value != 0,
            (1, 29 | 97) => self.ctrl = e.value != 0,
            (1, code) if e.value != 0 => self.key(code),
            _ => {}
        }
    }

    fn key(&mut self, code: u16) {
        if self.desk.top_kind() != Some(Kind::Terminal) {
            return;
        }
        match code {
            28 => {
                let cmd = core::mem::take(&mut self.desk.term.input);
                self.hist_pos = None;
                let prompt = self.shell.prompt();
                self.push_text(&format!("{prompt}{cmd}"), false);
                self.run(&cmd);
            }
            14 => {
                self.desk.term.input.pop();
            }
            15 => self.complete(),
            103 | 108 => self.history(code == 103),
            38 if self.ctrl => self.desk.term.clear(),
            46 if self.ctrl => {
                let line = format!("{}{}^C", self.shell.prompt(), self.desk.term.input);
                self.push_text(&line, false);
                self.desk.term.input.clear();
            }
            22 if self.ctrl => self.desk.term.input.clear(),
            _ if self.ctrl => {}
            c => {
                if let Some(ch) = key_char(c, self.shift)
                    && self.desk.term.input.len() < 400
                {
                    self.desk.term.input.push(ch);
                }
            }
        }
        self.sync_prompt();
    }

    /// Appends text to the scrollback, wrapped at the terminal width.
    fn push_text(&mut self, text: &str, err: bool) {
        let cols = self.desk.term_cols();
        self.desk.term.push_text(text, err, cols);
        self.desk.damage_kind(Kind::Terminal);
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
        self.desk.term.input = pos
            .map(|p| self.shell.history[p].clone())
            .unwrap_or_default();
    }

    fn complete(&mut self) {
        let (start, cands) = self.shell.complete(&self.desk.term.input);
        match cands.len() {
            0 => {}
            1 => {
                let input = &mut self.desk.term.input;
                input.truncate(start);
                input.push_str(&cands[0]);
                if !cands[0].ends_with('/') {
                    input.push(' ');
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
                let line = format!("{prompt}{}", self.desk.term.input);
                self.push_text(&line, false);
                self.push_text(&listing, false);
                self.desk.term.input.truncate(start);
                self.desk.term.input.push_str(&prefix);
            }
        }
    }

    fn run(&mut self, cmd: &str) {
        if cmd.trim().is_empty() {
            return;
        }
        let cols = self.desk.term_cols();
        self.shell.env.insert("COLUMNS".into(), format!("{cols}"));
        self.shell.vfs.now = crate::sys::unix_time();
        let procs: Vec<Proc> = self
            .desk
            .windows()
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
            screen: (
                (self.desk.w * self.desk.scale) as u32,
                (self.desk.h * self.desk.scale) as u32,
            ),
            procs,
            killed: Vec::new(),
        };
        let out = self.shell.exec_line(&mut host, cmd);
        if out.clear {
            self.desk.term.clear();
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
            self.desk.close_pid(pid);
        }
        if out.exit.is_some() {
            self.push_text(
                "logout (the terminal stays open until login arrives in M8)",
                false,
            );
        }
    }
}
