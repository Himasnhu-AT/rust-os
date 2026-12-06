//! Behaviour of the session: login, lock, logout, minimise, Alt-Tab, tray and popups.
mod common;
use common::tiny_auth;
use deskui::layout::UserItem;
use deskui::{Desk, Event, Key, Kind, Mode, Mods, Net, NoAccounts, Notice, Popup, Stats, Wall};
use gfx::Canvas;

const NOMODS: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: false,
};
const ALT: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: true,
};
const T0: u64 = 10_000;

fn stats() -> Stats {
    Stats {
        uptime_s: 10,
        unix_time: 1_796_565_789,
        net: Net::Up { ip: [10, 0, 2, 15] },
        frames_total: 100,
        heap_total_kib: 100,
        ..Stats::default()
    }
}

fn canvas(d: &Desk) -> Canvas<Vec<u32>> {
    Canvas::new(d.w * d.scale, d.h * d.scale, 0)
}

fn login_desk() -> (Desk, Canvas<Vec<u32>>) {
    let mut d = Desk::new(1152, 720, 1, "test");
    d.set_authenticator(tiny_auth());
    d.begin_login().unwrap();
    d.tick(T0, stats);
    let mut c = canvas(&d);
    d.render(&mut c);
    (d, c)
}

fn type_str(d: &mut Desk, s: &str) {
    for ch in s.chars() {
        assert!(d.key(Key::Char(ch), NOMODS));
    }
}

/// Enter, a render that paints the busy state, then the tick that checks the password.
fn attempt(d: &mut Desk, c: &mut Canvas<Vec<u32>>, now: &mut u64) {
    d.key(Key::Enter, NOMODS);
    d.render(c);
    *now += 100;
    d.tick(*now, stats);
    d.render(c);
}

fn pick(d: &mut Desk, who: &str) {
    while d.user().is_none() && deskui_name(d) != who {
        d.key(Key::Down, NOMODS);
    }
}

fn deskui_name(d: &Desk) -> String {
    // the selected account is the one whose chip is highlighted: read it back from the layout
    // order by stepping until the form's name field matches (the field is public through Login)
    d.login_name().to_string()
}

fn sign_in(d: &mut Desk, c: &mut Canvas<Vec<u32>>, who: &str, pw: &str, now: &mut u64) {
    pick(d, who);
    type_str(d, pw);
    attempt(d, c, now);
}

fn click(d: &mut Desk, x: i32, y: i32) {
    d.pointer_to(x, y);
    d.button(true);
    d.button(false);
}

fn centre(r: (i32, i32, i32, i32)) -> (i32, i32) {
    (r.0 + r.2 / 2, r.1 + r.3 / 2)
}

/// A partial repaint of the pending damage must equal a full repaint.
fn check(d: &mut Desk, inc: &mut Canvas<Vec<u32>>, what: &str) {
    d.render(inc);
    let mut full = canvas(d);
    d.render_full(&mut full);
    if let Some(i) = (0..inc.px.len()).find(|&i| inc.px[i] != full.px[i]) {
        panic!(
            "{what}: partial repaint differs from full at ({}, {})",
            i % inc.w as usize,
            i / inc.w as usize
        );
    }
}

fn desktop(user: &str) -> (Desk, Canvas<Vec<u32>>) {
    let mut d = Desk::new(1152, 720, 1, "test");
    d.adopt_session_unchecked(user, perm::Cred::new(1000, 100, &[10]).unwrap());
    d.tick(T0, stats);
    let mut c = canvas(&d);
    d.render(&mut c);
    (d, c)
}

fn win(d: &Desk, k: Kind) -> deskui::Win {
    d.windows().iter().find(|w| w.kind == k).unwrap().clone()
}

// ---------------------------------------------------------------- login

#[test]
fn begin_login_needs_accounts() {
    let mut d = Desk::new(800, 600, 1, "t");
    assert_eq!(d.begin_login(), Err(NoAccounts));
    assert_eq!(d.mode(), Mode::Desktop);
}

#[test]
fn the_login_screen_lists_the_accounts_that_can_sign_in() {
    let (d, _) = login_desk();
    assert_eq!(d.mode(), Mode::Login);
    // root, alice and bob can sign in; the authd service account has no password
    assert_eq!(d.login_users(), ["root", "alice", "bob"]);
    assert!(d.user().is_none() && d.top_kind().is_none());
}

#[test]
fn a_correct_password_signs_in_with_the_right_credential() {
    let (mut d, mut c) = login_desk();
    let mut now = T0;
    sign_in(&mut d, &mut c, "alice", "wonderland", &mut now);
    assert_eq!(d.mode(), Mode::Desktop);
    let u = d.user().unwrap();
    assert_eq!(
        (u.name.as_str(), u.cred.uid(), u.cred.gid()),
        ("alice", 1000, 100)
    );
    assert!(!u.cred.is_root());
    let ev = d.take_events();
    assert!(
        matches!(&ev[..], [Event::LoggedIn { name, cred }] if name == "alice" && cred.uid() == 1000)
    );
    assert_eq!(d.login_password_len(), 0, "the password is wiped");
    assert_eq!(d.top_kind(), Some(Kind::Terminal));
    // root signs in with its own password and is root
    let (mut d, mut c) = login_desk();
    sign_in(&mut d, &mut c, "root", "ferrite", &mut now);
    assert!(d.user().unwrap().cred.is_root());
}

#[test]
fn nothing_happens_until_the_busy_state_has_been_painted() {
    let (mut d, mut c) = login_desk();
    d.key(Key::Down, NOMODS);
    type_str(&mut d, "wonderland");
    d.key(Key::Enter, NOMODS);
    assert!(d.login_busy());
    // a tick before any render does not run the (slow) check
    d.tick(T0 + 100, stats);
    assert_eq!(d.mode(), Mode::Login);
    assert!(d.login_busy());
    // keys and clicks are ignored while it runs
    type_str(&mut d, "zzz");
    assert_eq!(d.login_password_len(), 0);
    d.render(&mut c);
    d.tick(T0 + 200, stats);
    assert_eq!(d.mode(), Mode::Desktop);
}

#[test]
fn wrong_passwords_and_unknown_names_are_denied_alike() {
    let (mut d, mut c) = login_desk();
    let mut now = T0;
    sign_in(&mut d, &mut c, "alice", "nope", &mut now);
    assert_eq!(d.login_notice(), Some(Notice::Denied));
    assert_eq!(d.mode(), Mode::Login);
    assert_eq!(d.login_password_len(), 0);
    // an unknown name typed into the field
    d.key(Key::Tab, NOMODS);
    for _ in 0..10 {
        d.key(Key::Backspace, NOMODS);
    }
    type_str(&mut d, "mallory");
    d.key(Key::Tab, NOMODS);
    type_str(&mut d, "wonderland");
    attempt(&mut d, &mut c, &mut now);
    assert_eq!(d.login_notice(), Some(Notice::Denied));
    // the passwordless service account cannot sign in either
    d.key(Key::Tab, NOMODS);
    for _ in 0..10 {
        d.key(Key::Backspace, NOMODS);
    }
    type_str(&mut d, "authd");
    d.key(Key::Tab, NOMODS);
    attempt(&mut d, &mut c, &mut now);
    assert_eq!(d.login_notice(), Some(Notice::Denied));
    assert!(d.take_events().is_empty());
}

#[test]
fn an_empty_name_is_reported_without_an_attempt() {
    let (mut d, mut c) = login_desk();
    d.key(Key::Tab, NOMODS); // name field
    for _ in 0..10 {
        d.key(Key::Backspace, NOMODS);
    }
    d.key(Key::Enter, NOMODS);
    assert_eq!(d.login_notice(), Some(Notice::EmptyName));
    assert!(!d.login_busy());
    d.render(&mut c);
}

#[test]
fn the_fourth_wrong_attempt_locks_the_name_and_the_countdown_runs() {
    let (mut d, mut c) = login_desk();
    let mut now = T0;
    d.key(Key::Down, NOMODS);
    for i in 0..4 {
        type_str(&mut d, "wrong");
        attempt(&mut d, &mut c, &mut now);
        assert_eq!(d.login_notice(), Some(Notice::Denied), "attempt {i}");
    }
    // the next attempt, even with the right password, is refused as locked
    type_str(&mut d, "wonderland");
    attempt(&mut d, &mut c, &mut now);
    let n = d.login_notice().unwrap();
    assert!(n.is_lock(), "{n:?}");
    assert!(n.text(now).starts_with("Too many attempts. Try again in"));
    assert_eq!(d.mode(), Mode::Login);
    // after the lock (3 s) the right password works
    now += 4_000;
    type_str(&mut d, "wonderland");
    attempt(&mut d, &mut c, &mut now);
    assert_eq!(d.mode(), Mode::Desktop);
}

#[test]
fn the_lock_message_is_repainted_as_it_counts_down() {
    let (mut d, mut c) = login_desk();
    let mut now = T0;
    d.key(Key::Down, NOMODS);
    for _ in 0..5 {
        type_str(&mut d, "wrong");
        attempt(&mut d, &mut c, &mut now);
    }
    d.render(&mut c);
    d.tick(now + 1_000, stats);
    assert!(d.has_damage(), "the countdown must repaint");
    check(&mut d, &mut c, "countdown");
}

#[test]
fn escape_clears_the_password_and_the_message() {
    let (mut d, _) = login_desk();
    type_str(&mut d, "abc");
    d.key(Key::Escape, NOMODS);
    assert_eq!(d.login_password_len(), 0);
}

#[test]
fn clicking_an_account_selects_it_and_buttons_do_their_job() {
    let (mut d, mut c) = login_desk();
    let l = d.login_layout();
    let (x, y) = centre(l.chips[2].1);
    click(&mut d, x, y);
    assert_eq!(d.login_name(), "bob");
    check(&mut d, &mut c, "chip click");
    // typing into the password field then clicking the button signs in
    type_str(&mut d, "builder");
    let (x, y) = centre(l.button);
    click(&mut d, x, y);
    d.render(&mut c);
    d.tick(T0 + 100, stats);
    assert_eq!(d.user().map(|u| u.name.as_str()), Some("bob"));
    assert_eq!(d.user().unwrap().cred.supplementary(), &[] as &[u32]);
}

#[test]
fn shut_down_and_restart_buttons_emit_events() {
    let (mut d, _) = login_desk();
    let l = d.login_layout();
    let (x, y) = centre(l.shutdown);
    click(&mut d, x, y);
    let (x, y) = centre(l.restart);
    click(&mut d, x, y);
    assert_eq!(d.take_events(), vec![Event::Shutdown, Event::Restart]);
}

#[test]
fn login_layout_fits_small_screens() {
    for (w, h) in [(640, 400), (800, 480), (1152, 720), (1920, 1080)] {
        let mut d = Desk::new(w, h, 1, "t");
        d.set_authenticator(tiny_auth());
        d.begin_login().unwrap();
        let l = d.login_layout();
        for r in [
            l.card, l.name, l.pass, l.button, l.notice, l.shutdown, l.restart,
        ] {
            assert!(
                r.0 >= 0 && r.1 >= 0 && r.0 + r.2 <= w && r.1 + r.3 <= h,
                "{w}x{h}: {r:?}"
            );
        }
        for (_, r) in &l.chips {
            assert!(
                r.0 >= l.card.0 && r.0 + r.2 <= l.card.0 + l.card.2,
                "{w}x{h} chip {r:?}"
            );
        }
        let mut c = canvas(&d);
        d.render_full(&mut c);
    }
}

// ---------------------------------------------------------------- lock and logout

#[test]
fn lock_hides_the_windows_and_only_the_same_user_can_unlock() {
    let (mut d, mut c) = login_desk();
    let mut now = T0;
    sign_in(&mut d, &mut c, "alice", "wonderland", &mut now);
    d.take_events();
    d.lock();
    assert_eq!(d.mode(), Mode::Locked);
    assert_eq!(d.take_events(), vec![Event::Locked]);
    assert!(d.top_kind().is_none(), "no window has focus while locked");
    // another account's correct password does not unlock
    type_str(&mut d, "builder");
    attempt(&mut d, &mut c, &mut now);
    assert_eq!(d.mode(), Mode::Locked);
    assert_eq!(d.login_notice(), Some(Notice::Denied));
    // a wrong password for the session user is denied
    type_str(&mut d, "x");
    attempt(&mut d, &mut c, &mut now);
    assert_eq!(d.mode(), Mode::Locked);
    // the right one unlocks, keeping the session and its windows
    type_str(&mut d, "wonderland");
    attempt(&mut d, &mut c, &mut now);
    assert_eq!(d.mode(), Mode::Desktop);
    assert_eq!(d.take_events(), vec![Event::Unlocked]);
    assert_eq!(d.user().unwrap().name, "alice");
    assert_eq!(d.windows().len(), 3);
    check(&mut d, &mut c, "after unlock");
}

#[test]
fn the_user_menu_locks_and_logs_out() {
    let (mut d, mut c) = desktop("alice");
    let b = d.bar_layout();
    let (x, y) = centre(b.user.expect("a user button"));
    click(&mut d, x, y);
    assert_eq!(d.popup(), Popup::User);
    check(&mut d, &mut c, "menu open");
    let m = d.menu_layout();
    let item = |it| m.items.iter().find(|(i, _)| *i == it).unwrap().1;
    let (x, y) = centre(item(UserItem::Lock));
    click(&mut d, x, y);
    assert_eq!((d.mode(), d.popup()), (Mode::Locked, Popup::None));
    check(&mut d, &mut c, "locked");
}

#[test]
fn logging_out_returns_to_the_login_screen_and_forgets_the_session() {
    let (mut d, mut c) = login_desk();
    let mut now = T0;
    sign_in(&mut d, &mut c, "alice", "wonderland", &mut now);
    d.take_events();
    let (x, y) = centre(d.bar_layout().user.unwrap());
    click(&mut d, x, y);
    let m = d.menu_layout();
    let (x, y) = centre(
        m.items
            .iter()
            .find(|(i, _)| *i == UserItem::Logout)
            .unwrap()
            .1,
    );
    click(&mut d, x, y);
    assert_eq!(d.mode(), Mode::Login);
    assert!(d.user().is_none());
    assert_eq!(d.take_events(), vec![Event::LoggedOut]);
    assert!(d.windows().is_empty());
    check(&mut d, &mut c, "logged out");
    // a different user can sign in afterwards and gets fresh windows
    sign_in(&mut d, &mut c, "bob", "builder", &mut now);
    assert_eq!(d.user().unwrap().name, "bob");
    assert_eq!(d.windows().len(), 3);
}

#[test]
fn shutdown_and_restart_from_the_user_menu() {
    let (mut d, _) = desktop("alice");
    for (item, ev) in [
        (UserItem::Shutdown, Event::Shutdown),
        (UserItem::Restart, Event::Restart),
    ] {
        let (x, y) = centre(d.bar_layout().user.unwrap());
        click(&mut d, x, y);
        let m = d.menu_layout();
        let (x, y) = centre(m.items.iter().find(|(i, _)| *i == item).unwrap().1);
        click(&mut d, x, y);
        assert_eq!(d.take_events(), vec![ev]);
    }
}

// ---------------------------------------------------------------- minimise and Alt-Tab

#[test]
fn minimise_hides_the_window_and_the_dock_restores_it() {
    let (mut d, mut c) = desktop("alice");
    let t = win(&d, Kind::Terminal);
    let (bx, by) = Desk::min_button(&t);
    click(&mut d, bx, by);
    assert!(win(&d, Kind::Terminal).is_minimized());
    assert_ne!(
        d.top_kind(),
        Some(Kind::Terminal),
        "focus moved to a visible window"
    );
    assert!(d.top_kind().is_some());
    check(&mut d, &mut c, "minimised");
    // clicking where the window was does not hit it
    click(&mut d, t.x + 100, t.y + 200);
    assert!(win(&d, Kind::Terminal).is_minimized());
    // the dock icon restores and focuses it
    let (ix, iy, iw, ih) = d.dock_icon(0);
    click(&mut d, ix + iw / 2, iy + ih / 2);
    assert!(!win(&d, Kind::Terminal).is_minimized());
    assert_eq!(d.top_kind(), Some(Kind::Terminal));
    check(&mut d, &mut c, "restored");
}

#[test]
fn minimising_everything_leaves_no_focus_and_a_dock_click_brings_one_back() {
    let (mut d, mut c) = desktop("alice");
    for k in [Kind::Terminal, Kind::Monitor, Kind::About] {
        d.minimize(k);
        check(&mut d, &mut c, "minimise");
    }
    assert_eq!(d.top_kind(), None);
    assert!(d.windows().iter().all(|w| w.is_minimized()));
    let (ix, iy, iw, ih) = d.dock_icon(1);
    click(&mut d, ix + iw / 2, iy + ih / 2);
    assert_eq!(d.top_kind(), Some(Kind::Monitor));
    check(&mut d, &mut c, "one back");
}

#[test]
fn alt_tab_cycles_in_recency_order_and_commits_on_alt_release() {
    let (mut d, mut c) = desktop("alice");
    // stack from the top: Terminal, Monitor, About
    assert_eq!(d.top_kind(), Some(Kind::Terminal));
    assert!(d.key(Key::Tab, ALT));
    assert!(d.switcher_open());
    assert_eq!(d.switcher_selection(), Some(1));
    check(&mut d, &mut c, "switcher open");
    d.key(Key::Tab, ALT);
    assert_eq!(d.switcher_selection(), Some(2));
    d.key(Key::Tab, Mods { shift: true, ..ALT });
    assert_eq!(d.switcher_selection(), Some(1));
    d.key(Key::Tab, ALT);
    d.key(Key::Tab, ALT); // wraps to the focused window
    assert_eq!(d.switcher_selection(), Some(0));
    d.key(Key::Tab, ALT);
    assert_eq!(d.switcher_selection(), Some(1));
    d.mods_changed(NOMODS);
    assert!(!d.switcher_open());
    assert_eq!(d.top_kind(), Some(Kind::Monitor));
    check(&mut d, &mut c, "committed");
    // a quick Alt-Tab goes back to the previous window
    d.key(Key::Tab, ALT);
    d.mods_changed(NOMODS);
    assert_eq!(d.top_kind(), Some(Kind::Terminal));
}

#[test]
fn alt_tab_restores_a_minimised_window_and_escape_cancels() {
    let (mut d, mut c) = desktop("alice");
    d.minimize(Kind::Monitor);
    // stack: Terminal, About, Monitor(minimised)
    d.key(Key::Tab, ALT);
    d.key(Key::Tab, ALT);
    assert_eq!(d.switcher_selection(), Some(2));
    d.mods_changed(NOMODS);
    assert_eq!(d.top_kind(), Some(Kind::Monitor));
    assert!(!win(&d, Kind::Monitor).is_minimized());
    check(&mut d, &mut c, "restored by switcher");
    d.key(Key::Tab, ALT);
    let before = d.top_kind();
    assert!(d.key(Key::Escape, NOMODS));
    assert!(!d.switcher_open());
    d.mods_changed(NOMODS);
    assert_eq!(d.top_kind(), before, "cancelled: nothing switched");
}

#[test]
fn alt_tab_with_one_window_does_nothing_and_with_none_does_not_panic() {
    let mut d = Desk::new(800, 600, 1, "t");
    for k in [Kind::Monitor, Kind::About] {
        let pid = win(&d, k).pid;
        d.close_pid(pid);
    }
    d.key(Key::Tab, ALT);
    assert!(!d.switcher_open());
    d.minimize(Kind::Terminal);
    d.key(Key::Tab, ALT); // restores the only window
    assert_eq!(d.top_kind(), Some(Kind::Terminal));
    let pid = win(&d, Kind::Terminal).pid;
    d.close_pid(pid);
    assert!(d.key(Key::Tab, ALT) || !d.switcher_open());
    assert!(!d.switcher_open());
}

#[test]
fn keys_are_left_to_the_terminal_on_the_desktop() {
    let (mut d, _) = desktop("alice");
    assert!(!d.key(Key::Char('a'), NOMODS));
    assert!(!d.key(Key::Enter, NOMODS));
    assert!(!d.key(Key::Tab, NOMODS), "plain Tab is for completion");
}

// ---------------------------------------------------------------- tray

#[test]
fn the_clock_shows_the_rtc_or_says_it_has_none() {
    let (mut d, _) = desktop("alice");
    assert_eq!(d.wall(), Wall::Rtc(1_796_565_789));
    let mut d2 = Desk::new(800, 600, 1, "t");
    d2.tick(5_000, || Stats {
        uptime_s: 5,
        unix_time: 0,
        ..Stats::default()
    });
    assert_eq!(d2.wall(), Wall::Uptime(5));
    // a clock that was never set (a few seconds after the epoch) is not shown as a date
    d2.tick(6_000, || Stats {
        uptime_s: 6,
        unix_time: 42,
        ..Stats::default()
    });
    assert_eq!(d2.wall(), Wall::Uptime(6));
    d.tick(T0 + 61_000, || Stats {
        uptime_s: 71,
        unix_time: 1_796_565_789 + 61,
        ..Stats::default()
    });
    assert_eq!(d.wall().bar_text(), "Sun 6 Dec  14:04");
}

#[test]
fn the_tray_opens_quick_settings_and_an_outside_click_closes_it() {
    let (mut d, mut c) = desktop("alice");
    let (x, y) = centre(d.bar_layout().tray);
    click(&mut d, x, y);
    assert_eq!(d.popup(), Popup::Quick);
    check(&mut d, &mut c, "quick open");
    // clicks inside the panel keep it open
    let q = d.quick_layout();
    let (x, y) = centre(q.title);
    click(&mut d, x, y);
    assert_eq!(d.popup(), Popup::Quick);
    // a click on the desktop closes it and does not reach the window below
    let t = win(&d, Kind::Terminal);
    let before = (t.x, t.y);
    click(&mut d, t.x + 50, t.y + 10);
    assert_eq!(d.popup(), Popup::None);
    assert_eq!(
        (win(&d, Kind::Terminal).x, win(&d, Kind::Terminal).y),
        before
    );
    check(&mut d, &mut c, "quick closed");
    // the tray button toggles
    let (x, y) = centre(d.bar_layout().tray);
    click(&mut d, x, y);
    click(&mut d, x, y);
    assert_eq!(d.popup(), Popup::None);
    // Escape closes it too
    click(&mut d, x, y);
    assert!(d.key(Key::Escape, NOMODS));
    assert_eq!(d.popup(), Popup::None);
    check(&mut d, &mut c, "escape");
}

#[test]
fn switching_between_the_two_popups() {
    let (mut d, mut c) = desktop("alice");
    let (x, y) = centre(d.bar_layout().tray);
    click(&mut d, x, y);
    let (x, y) = centre(d.bar_layout().user.unwrap());
    click(&mut d, x, y);
    assert_eq!(d.popup(), Popup::User);
    check(&mut d, &mut c, "switched");
}

#[test]
fn without_an_audio_device_the_volume_controls_are_disabled() {
    let (mut d, mut c) = desktop("alice");
    assert_eq!(d.volume_view(), audio::View::Unavailable);
    d.toggle_quick();
    let q = d.quick_layout();
    for r in [q.mute, q.slider] {
        let (x, y) = centre(r);
        click(&mut d, x, y);
    }
    assert_eq!(d.volume_view(), audio::View::Unavailable);
    assert_eq!(d.popup(), Popup::Quick);
    check(&mut d, &mut c, "disabled volume");
}

#[test]
fn the_volume_slider_and_mute_drive_the_device() {
    let (mut d, mut c) = desktop("alice");
    d.set_audio(Box::new(audio::Fake::default()));
    d.toggle_quick();
    let q = d.quick_layout();
    // the far left is 0%, the far right 100%, the middle about half
    click(&mut d, q.slider.0 + q.slider.2 / 2, q.slider.1 + 10);
    let audio::View::Level { volume } = d.volume_view() else {
        panic!("{:?}", d.volume_view())
    };
    assert!((48..=52).contains(&volume), "{volume}");
    check(&mut d, &mut c, "slider");
    click(&mut d, q.slider.0 + q.slider.2 - 1, q.slider.1 + 10);
    assert_eq!(d.volume_view(), audio::View::Level { volume: 99 });
    click(&mut d, q.slider.0, q.slider.1 + 10);
    assert_eq!(d.volume_view(), audio::View::Level { volume: 0 });
    let (x, y) = centre(q.mute);
    click(&mut d, x, y);
    assert!(matches!(d.volume_view(), audio::View::Muted { .. }));
    check(&mut d, &mut c, "muted");
    click(&mut d, x, y);
    assert!(matches!(d.volume_view(), audio::View::Level { .. }));
}

#[test]
fn a_battery_is_shown_in_the_tray_and_changes_the_layout() {
    use power::{Battery, Charge, Fake, Mains, Status};
    let (mut d, mut c) = desktop("alice");
    let ac = d.bar_layout();
    d.set_power_supply(Box::new(Fake(Status {
        mains: Mains::Offline,
        battery: Some(Battery::new(7, Charge::Discharging, None).unwrap()),
    })));
    assert!(d.power_status().battery.is_some());
    let bat = d.bar_layout();
    assert!(
        bat.tray.2 > ac.tray.2,
        "the battery needs more room than the AC label"
    );
    check(&mut d, &mut c, "battery");
    // the supply is polled each second: a charge change shows up
    d.set_power_supply(Box::new(Fake(Status {
        mains: Mains::Online,
        battery: Some(Battery::new(100, Charge::Full, None).unwrap()),
    })));
    d.tick(T0 + 1_000, stats);
    check(&mut d, &mut c, "charged");
}

#[test]
fn network_states_repaint_the_tray() {
    let (mut d, mut c) = desktop("alice");
    for (i, net) in [
        Net::NoLease,
        Net::NoDevice,
        Net::Up {
            ip: [192, 168, 1, 2],
        },
    ]
    .into_iter()
    .enumerate()
    {
        d.tick(T0 + 1_000 * (i as u64 + 1), || Stats {
            net,
            uptime_s: 10 + i as u64,
            unix_time: 1_796_565_789 + i as u64,
            ..Stats::default()
        });
        assert_eq!(d.stats().net, net);
        check(&mut d, &mut c, "net state");
    }
}

#[test]
fn timers_repaint_only_the_bar_when_nothing_else_changes() {
    let (mut d, mut c) = desktop("alice");
    d.tick(T0 + 1_000, stats);
    let rects = d.render(&mut c);
    let area: u64 = rects.iter().map(|r| r.w as u64 * r.h as u64).sum();
    // the right-hand half of the bar and, at most, the monitor window
    assert!(area < 1152 * 32 + 520 * 320, "{area}");
}
