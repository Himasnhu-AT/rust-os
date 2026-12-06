//! The session screens rendered for inspection (not pinned) and their behaviour.
mod common;
use common::{png, tiny_auth, write_out};
use deskui::{Desk, Key, Mode, Mods, Net, Stats};
use gfx::Canvas;

const NOMODS: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: false,
};

fn stats() -> Stats {
    Stats {
        uptime_s: 100,
        unix_time: 1_796_565_789,
        net: Net::Up { ip: [10, 0, 2, 15] },
        frames_total: 1000,
        heap_total_kib: 1000,
        ..Stats::default()
    }
}

fn login_desk(w: i32, h: i32, scale: i32) -> Desk {
    let mut d = Desk::new(w, h, scale, "0.0.0-test");
    d.set_authenticator(tiny_auth());
    d.begin_login().unwrap();
    d.tick(1_000, stats);
    d
}

fn shot(d: &mut Desk, name: &str) {
    let mut c = Canvas::new(d.w * d.scale, d.h * d.scale, 0);
    d.render_full(&mut c);
    write_out(name, &png(&c));
}

fn type_str(d: &mut Desk, s: &str) {
    for ch in s.chars() {
        d.key(Key::Char(ch), NOMODS);
    }
}

/// Presses Enter and lets the attempt run: a render shows the busy state, then a tick checks it.
fn submit(d: &mut Desk, now: u64) {
    d.key(Key::Enter, NOMODS);
    let mut c = Canvas::new(d.w * d.scale, d.h * d.scale, 0);
    d.render(&mut c);
    d.tick(now, stats);
}

#[test]
fn screens_are_written_for_inspection() {
    let mut d = login_desk(1152, 720, 1);
    shot(&mut d, "login.png");
    d.key(Key::Down, NOMODS); // root -> alice
    type_str(&mut d, "wrong");
    submit(&mut d, 2_000);
    shot(&mut d, "login-denied.png");
    for _ in 0..4 {
        type_str(&mut d, "wrong");
        submit(&mut d, 3_000);
    }
    shot(&mut d, "login-locked.png");
    let mut d = login_desk(1152, 720, 1);
    d.key(Key::Down, NOMODS);
    type_str(&mut d, "wonderland");
    submit(&mut d, 2_000);
    assert_eq!(d.mode(), Mode::Desktop);
    d.tick(3_000, stats);
    shot(&mut d, "session-alice.png");
    d.lock();
    shot(&mut d, "lock.png");
}

#[test]
fn tray_popups_and_switcher_are_written_for_inspection() {
    use power::{Battery, Charge, Fake, Mains, Status};
    let mut d = Desk::new(1152, 720, 1, "0.0.0-test");
    d.adopt_session_unchecked("alice", perm::Cred::new(1000, 100, &[10]).unwrap());
    d.tick(1_000, stats);
    // QEMU: AC power, no battery, no audio device
    d.toggle_quick();
    shot(&mut d, "quick-qemu.png");
    // a laptop-like device: 42% battery on battery power, an audio device at 70%
    d.set_power_supply(Box::new(Fake(Status {
        mains: Mains::Offline,
        battery: Some(Battery::new(42, Charge::Discharging, Some(125)).unwrap()),
    })));
    d.set_audio(Box::new(audio::Fake::default()));
    d.tick(2_000, stats);
    d.key(Key::Escape, NOMODS); // closes the popup left open above
    d.toggle_quick();
    shot(&mut d, "quick-laptop.png");
    d.toggle_user_menu();
    shot(&mut d, "user-menu.png");
    // minimise the monitor, then Alt-Tab
    d.key(Key::Escape, NOMODS);
    d.minimize(deskui::Kind::Monitor);
    d.key(
        Key::Tab,
        Mods {
            alt: true,
            ..NOMODS
        },
    );
    shot(&mut d, "alt-tab.png");
}
