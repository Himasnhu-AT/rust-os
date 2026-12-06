//! The desktop in the kernel: input events, the session (login screen, the shell behind the
//! Terminal as the signed-in user) and the system statistics. Layout, window management, the login
//! and lock screens, the tray, damage tracking and all painting live in the host-tested `deskui`
//! crate; the shell session lives in the host-tested `session` crate. This file feeds them events,
//! time and numbers, and acts on what they report (sign-in, sign-out, power).
use crate::gfx::Canvas;
use crate::input::{Event, key_char};
use crate::mm::{self, frame};
use alloc::vec::Vec;
use authd::auth::Authenticator;
use authd::defaults::{DEV_PARAMS, DEV_POLICY, dev_db};
use authd::userdb::UserDb;
use deskui::{Desk, Key, Kind, Mods, Net, Rect, Stats};
use fsh::Proc;
use fsh::vfs::Vfs;
use session::{Effect, Terminal};

pub struct Desktop {
    desk: Desk,
    /// The account database (home directories for new sessions).
    accounts: UserDb,
    /// The shell of the signed-in user; `None` at the login screen.
    terminal: Option<Terminal>,
    /// The file system while nobody is signed in (a session owns it otherwise).
    vfs: Option<Vfs>,
    mods: Mods,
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

/// The tray's network state from the network stack.
fn net_state() -> Net {
    match crate::netdev::info() {
        Ok(i) => Net::Up { ip: i.ip },
        Err(crate::netdev::ENODEV) => Net::NoDevice,
        Err(crate::netdev::ENETDOWN) => Net::NoLease,
        Err(e) => panic!("netdev::info returned the unexpected errno {e}"),
    }
}

/// Reads the numbers the System Monitor and the tray show.
fn gather_stats() -> Stats {
    let total = frame::total();
    Stats {
        uptime_s: uptime_ms() / 1000,
        frames_used: total - frame::free_count(),
        frames_total: total,
        heap_used_kib: crate::ALLOC.used() / 1024,
        heap_total_kib: mm::HEAP_FRAMES * mm::PAGE / 1024,
        tasks: crate::sched::snapshot().len() + 1,
        // PL031 real-time clock; the desktop decides whether the value is plausible
        unix_time: crate::sys::unix_time(),
        net: net_state(),
        ..Stats::default()
    }
}

impl Desktop {
    pub fn new(w: i32, h: i32, scale: i32) -> Self {
        crate::sys::klog("desktop started");
        let accounts =
            dev_db().unwrap_or_else(|e| panic!("the default accounts do not parse: {e:?}"));
        let vfs = session::boot_vfs(&accounts)
            .unwrap_or_else(|e| panic!("cannot install the accounts in the file system: {e:?}"));
        let auth = Authenticator::new(accounts.clone(), DEV_POLICY, DEV_PARAMS)
            .unwrap_or_else(|e| panic!("invalid password hashing parameters: {e:?}"));
        let mut desk = Desk::new(w, h, scale, env!("CARGO_PKG_VERSION"));
        desk.set_authenticator(auth);
        desk.begin_login()
            .unwrap_or_else(|e| panic!("login screen: {e:?}"));
        Desktop {
            desk,
            accounts,
            terminal: None,
            vfs: Some(vfs),
            mods: Mods::default(),
        }
    }

    /// Re-flows the desktop after the screen size changed.
    pub fn resize(&mut self, w: i32, h: i32, scale: i32) {
        self.desk.resize(w, h, scale);
    }

    /// Advances clocks and statistics; call about once per timer tick.
    pub fn tick(&mut self) {
        self.desk.tick(uptime_ms(), gather_stats);
        self.react();
    }

    /// Repaints what changed into `c`; returns the rectangles (device pixels) to present.
    pub fn render(&mut self, c: &mut Canvas) -> Vec<Rect> {
        self.desk.render(c)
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
            (1, 42 | 54) => self.set_mods(|m, down| m.shift = down, e.value != 0),
            (1, 29 | 97) => self.set_mods(|m, down| m.ctrl = down, e.value != 0),
            (1, 56 | 100) => self.set_mods(|m, down| m.alt = down, e.value != 0),
            (1, code) if e.value != 0 => self.key(code),
            _ => {}
        }
        self.react();
    }

    fn set_mods(&mut self, f: impl FnOnce(&mut Mods, bool), down: bool) {
        f(&mut self.mods, down);
        self.desk.mods_changed(self.mods);
    }

    /// Maps a Linux key code to the desktop's key type.
    fn map_key(&self, code: u16) -> Option<Key> {
        Some(match code {
            28 => Key::Enter,
            14 => Key::Backspace,
            15 => Key::Tab,
            1 => Key::Escape,
            103 => Key::Up,
            108 => Key::Down,
            c => Key::Char(key_char(c, self.mods.shift)?),
        })
    }

    fn key(&mut self, code: u16) {
        let Some(key) = self.map_key(code) else {
            return;
        };
        if self.desk.key(key, self.mods) {
            return; // the desktop used it (login and lock screens, Alt-Tab, popups)
        }
        if self.desk.top_kind() != Some(Kind::Terminal) {
            return;
        }
        let cols = self.desk.term_cols();
        let Some(t) = self.terminal.as_mut() else {
            return;
        };
        // commands need the process list only when a line is run
        let mut host = crate::sys::KernelHost {
            screen: (
                (self.desk.w * self.desk.scale) as u32,
                (self.desk.h * self.desk.scale) as u32,
            ),
            procs: if key == Key::Enter {
                self.desk
                    .windows()
                    .iter()
                    .map(|w| Proc {
                        pid: w.pid,
                        name: w.title.into(),
                        state: 'S',
                        mem_kib: 256,
                    })
                    .collect()
            } else {
                Vec::new()
            },
            killed: Vec::new(),
        };
        if key == Key::Enter {
            t.shell_mut().vfs.now = crate::sys::unix_time();
        }
        let effect = t.key(&mut self.desk.term, cols, key, self.mods, &mut host);
        self.desk.damage_kind(Kind::Terminal);
        for pid in host.killed {
            if pid >= 500 {
                crate::sched::kill(pid - 500);
            }
            self.desk.close_pid(pid);
        }
        if effect == Effect::Logout {
            self.desk.logout();
        }
    }

    /// Acts on what the desktop reported: sessions starting and ending, power requests.
    fn react(&mut self) {
        for ev in self.desk.take_events() {
            match ev {
                deskui::Event::LoggedIn { name, cred } => self.start_session(&name, cred),
                deskui::Event::LoggedOut => self.end_session(),
                deskui::Event::Locked | deskui::Event::Unlocked => {}
                deskui::Event::Shutdown => self.power(false),
                deskui::Event::Restart => self.power(true),
            }
        }
    }

    fn start_session(&mut self, name: &str, cred: perm::Cred) {
        let Some(vfs) = self.vfs.take() else {
            panic!("a session started while another one still owns the file system");
        };
        let home = match self.accounts.user(name) {
            Some(u) => u.home.clone(),
            None => panic!("{name} signed in but has no passwd entry"),
        };
        crate::sys::klog(&alloc::format!("login: {name} (uid {})", cred.uid()));
        let t = Terminal::open(vfs, name, cred, &home);
        self.desk.term.clear();
        let cols = self.desk.term_cols();
        let greeting = t.greeting(env!("CARGO_PKG_VERSION"));
        self.desk.term.push_text(&greeting, false, cols);
        t.sync(&mut self.desk.term);
        self.desk.term.input.clear();
        self.terminal = Some(t);
        self.desk.damage_kind(Kind::Terminal);
    }

    fn end_session(&mut self) {
        if let Some(t) = self.terminal.take() {
            self.vfs = Some(t.close());
        }
        crate::sys::klog("logout");
        self.desk.term.clear();
        self.desk.term.prompt.clear();
        self.desk.term.input.clear();
    }

    /// Powers off or restarts the machine. PSCI does not return on success; on failure the reason
    /// goes to the kernel log and the serial console, and the desktop stays up.
    fn power(&mut self, restart: bool) {
        let e = if restart {
            crate::power::restart()
        } else {
            crate::power::power_off()
        };
        crate::println!("desktop: power request failed: {e}");
        crate::sys::klog(&alloc::format!("power request failed: {e}"));
    }
}
