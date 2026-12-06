//! The whole path: sign in on the login screen with the development accounts, open the Terminal as
//! that user and check what the user may and may not do.
use authd::argon2::Params;
use authd::auth::Authenticator;
use authd::defaults::{DEV_PARAMS, DEV_POLICY, dev_db};
use deskui::{Desk, Event, Key, Mods, Stats, TermBuf};
use fsh::vfs::Vfs;
use fsh::{Host, MemInfo, Proc};
use gfx::Canvas;
use session::{Effect, MAX_INPUT, Terminal, boot_vfs};

struct TestHost;
impl Host for TestHost {
    fn uptime_ms(&self) -> u64 {
        1000
    }
    fn unix_time(&self) -> u64 {
        1_796_565_789
    }
    fn mem(&self) -> MemInfo {
        MemInfo {
            total_kib: 1,
            free_kib: 1,
            heap_used_kib: 1,
            heap_total_kib: 1,
        }
    }
    fn screen(&self) -> (u32, u32) {
        (1, 1)
    }
    fn kernel_log(&self) -> Vec<String> {
        vec![]
    }
    fn processes(&self) -> Vec<Proc> {
        vec![]
    }
    fn kill(&mut self, _pid: u32) -> bool {
        false
    }
    fn power(&mut self, _reboot: bool) {}
    fn sleep_ms(&mut self, _ms: u64) {}
}

const NOMODS: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: false,
};
const CTRL: Mods = Mods {
    shift: false,
    ctrl: true,
    alt: false,
};

/// A desktop at the login screen over the real development accounts (the full-cost Argon2id).
fn desk() -> Desk {
    let _: Params = DEV_PARAMS;
    let mut d = Desk::new(1152, 720, 1, "t");
    d.set_authenticator(Authenticator::new(dev_db().unwrap(), DEV_POLICY, DEV_PARAMS).unwrap());
    d.begin_login().unwrap();
    d
}

fn stats() -> Stats {
    Stats::default()
}

/// Signs `who` in through the keyboard and returns their Terminal on `vfs`.
fn sign_in(d: &mut Desk, vfs: Vfs, who: &str, pw: &str, now: &mut u64) -> (Terminal, TermBuf) {
    while d.login_name() != who {
        d.key(Key::Down, NOMODS);
    }
    for ch in pw.chars() {
        d.key(Key::Char(ch), NOMODS);
    }
    d.key(Key::Enter, NOMODS);
    let mut c = Canvas::new(d.w, d.h, 0);
    d.render(&mut c);
    *now += 100;
    d.tick(*now, stats);
    let ev = d.take_events();
    let Some(Event::LoggedIn { name, cred }) =
        ev.into_iter().find(|e| matches!(e, Event::LoggedIn { .. }))
    else {
        panic!("{who} did not sign in: {:?}", d.login_notice());
    };
    let home = if cred.is_root() {
        "/root".to_string()
    } else {
        format!("/home/{name}")
    };
    let t = Terminal::open(vfs, &name, cred, &home);
    let mut term = TermBuf::new();
    t.sync(&mut term);
    (t, term)
}

fn type_line(t: &mut Terminal, term: &mut TermBuf, line: &str) -> Effect {
    let mut host = TestHost;
    for ch in line.chars() {
        t.key(term, 80, Key::Char(ch), NOMODS, &mut host);
    }
    t.key(term, 80, Key::Enter, NOMODS, &mut host)
}

/// The scrollback after the echoed command line, as one string.
fn run(t: &mut Terminal, term: &mut TermBuf, line: &str) -> String {
    let before = term.lines.len();
    type_line(t, term, line);
    term.lines[before + 1..]
        .iter()
        .map(|(l, _)| l.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn fresh_vfs() -> Vfs {
    boot_vfs(&dev_db().unwrap()).unwrap()
}

#[test]
fn alice_works_in_her_home_and_cannot_touch_the_system() {
    let mut d = desk();
    let mut now = 1_000;
    let (mut t, mut term) = sign_in(&mut d, fresh_vfs(), "alice", "wonderland", &mut now);
    assert_eq!(term.prompt, "alice@ferrite:~$ ");
    assert_eq!(run(&mut t, &mut term, "whoami"), "alice");
    assert_eq!(run(&mut t, &mut term, "pwd"), "/home/alice");
    assert!(run(&mut t, &mut term, "id").contains("uid=1000"));
    // her own files
    assert_eq!(run(&mut t, &mut term, "echo hello > note.txt"), "");
    assert_eq!(run(&mut t, &mut term, "cat note.txt"), "hello");
    assert!(run(&mut t, &mut term, "ls -l").contains("alice"));
    assert_eq!(run(&mut t, &mut term, "mkdir /tmp/alice-dir"), "");
    // the system is not hers
    for cmd in [
        "touch /root/x",
        "ls /root",
        "cat /etc/shadow",
        "echo x > /etc/passwd",
        "touch /etc/newfile",
        "rm /etc/hostname",
        "mkdir /newdir",
        "chmod 777 /etc/hostname",
        "chown alice /etc/hostname",
        "ls /home/bob",
        "cat /home/bob/x",
    ] {
        let o = run(&mut t, &mut term, cmd);
        assert!(
            o.to_lowercase().contains("permission denied")
                || o.contains("not permitted")
                || o.contains("denied"),
            "{cmd}: {o:?}"
        );
    }
    // she can read what is public
    assert!(run(&mut t, &mut term, "cat /etc/passwd").contains("alice:x:1000"));
    // and root-only commands are refused
    assert!(run(&mut t, &mut term, "hostname evil").contains("root"));
    assert!(run(&mut t, &mut term, "hostname") == "ferrite");
    assert!(run(&mut t, &mut term, "sudo ls").contains("sudo"));
}

#[test]
fn root_may_do_what_alice_may_not() {
    let mut d = desk();
    let mut now = 1_000;
    let (mut t, mut term) = sign_in(&mut d, fresh_vfs(), "root", "ferrite", &mut now);
    assert_eq!(term.prompt, "root@ferrite:~# ");
    assert_eq!(run(&mut t, &mut term, "whoami"), "root");
    assert_eq!(run(&mut t, &mut term, "pwd"), "/root");
    assert!(run(&mut t, &mut term, "cat /etc/shadow").contains("alice:$argon2id$"));
    assert_eq!(run(&mut t, &mut term, "ls /home/alice"), "");
    assert_eq!(run(&mut t, &mut term, "touch /etc/rootfile"), "");
    assert_eq!(run(&mut t, &mut term, "hostname rooted"), "");
}

#[test]
fn sessions_do_not_leak_into_each_other_and_files_persist() {
    let mut d = desk();
    let mut now = 1_000;
    let (mut t, mut term) = sign_in(&mut d, fresh_vfs(), "alice", "wonderland", &mut now);
    run(&mut t, &mut term, "echo secret > private.txt");
    run(&mut t, &mut term, "alias zz='echo hi'");
    run(&mut t, &mut term, "cd /tmp");
    // exit ends the session
    assert_eq!(type_line(&mut t, &mut term, "exit"), Effect::Logout);
    let vfs = t.close();
    d.logout();
    assert_eq!(d.take_events(), vec![Event::LoggedOut]);
    // bob signs in on the same machine
    let (mut b, mut bterm) = sign_in(&mut d, vfs, "bob", "builder", &mut now);
    assert_eq!(bterm.prompt, "bob@ferrite:~$ ");
    assert_eq!(run(&mut b, &mut bterm, "pwd"), "/home/bob");
    assert_eq!(b.shell().history.len(), 1, "only bob's own first command");
    assert!(!b.shell().aliases.contains_key("zz"));
    // alice's file is there but private
    let o = run(&mut b, &mut bterm, "cat /home/alice/private.txt");
    assert!(o.to_lowercase().contains("denied"), "{o}");
    assert!(
        run(&mut b, &mut bterm, "ls /home/alice")
            .to_lowercase()
            .contains("denied")
    );
    run(&mut b, &mut bterm, "echo b > bob.txt");
    type_line(&mut b, &mut bterm, "exit");
    let vfs = b.close();
    d.logout();
    // root sees both
    let (mut r, mut rterm) = sign_in(&mut d, vfs, "root", "ferrite", &mut now);
    assert_eq!(
        run(&mut r, &mut rterm, "cat /home/alice/private.txt"),
        "secret"
    );
    assert_eq!(run(&mut r, &mut rterm, "cat /home/bob/bob.txt"), "b");
}

#[test]
fn the_shadow_file_is_private_and_owned_by_the_login_service() {
    let vfs = fresh_vfs();
    let st = vfs.stat("/", "/etc/shadow", true).unwrap();
    assert_eq!((st.uid, st.gid, st.mode & 0o777), (50, 50, 0o600));
    for h in ["/home/alice", "/home/bob"] {
        let s = vfs.stat("/", h, true).unwrap();
        assert_eq!(s.mode & 0o777, 0o700, "{h}");
    }
    assert_eq!(vfs.stat("/", "/home/alice", true).unwrap().uid, 1000);
    assert_eq!(vfs.stat("/", "/home/bob", true).unwrap().uid, 1001);
}

#[test]
fn the_terminals_line_editing() {
    let mut d = desk();
    let mut now = 1_000;
    let (mut t, mut term) = sign_in(&mut d, fresh_vfs(), "alice", "wonderland", &mut now);
    let mut host = TestHost;
    for ch in "whoamx".chars() {
        t.key(&mut term, 80, Key::Char(ch), NOMODS, &mut host);
    }
    t.key(&mut term, 80, Key::Backspace, NOMODS, &mut host);
    t.key(&mut term, 80, Key::Char('i'), NOMODS, &mut host);
    assert_eq!(term.input, "whoami");
    // Ctrl-U clears the line, Ctrl-C abandons it with ^C, Ctrl-L clears the screen
    t.key(&mut term, 80, Key::Char('u'), CTRL, &mut host);
    assert_eq!(term.input, "");
    type_line(&mut t, &mut term, "whoami");
    for ch in "ec".chars() {
        t.key(&mut term, 80, Key::Char(ch), NOMODS, &mut host);
    }
    t.key(&mut term, 80, Key::Char('c'), CTRL, &mut host);
    assert!(term.lines.last().unwrap().0.ends_with("ec^C"));
    assert_eq!(term.input, "");
    // history
    t.key(&mut term, 80, Key::Up, NOMODS, &mut host);
    assert_eq!(term.input, "whoami");
    t.key(&mut term, 80, Key::Down, NOMODS, &mut host);
    assert_eq!(term.input, "");
    // completion of a unique command
    for ch in "whoa".chars() {
        t.key(&mut term, 80, Key::Char(ch), NOMODS, &mut host);
    }
    t.key(&mut term, 80, Key::Tab, NOMODS, &mut host);
    assert_eq!(term.input, "whoami ");
    t.key(&mut term, 80, Key::Char('l'), CTRL, &mut host);
    assert!(term.lines.is_empty());
    // the line is bounded
    term.input.clear();
    for _ in 0..(MAX_INPUT + 50) {
        t.key(&mut term, 80, Key::Char('x'), NOMODS, &mut host);
    }
    assert_eq!(term.input.len(), MAX_INPUT);
    // control characters never enter the line
    t.key(&mut term, 80, Key::Char('\u{7}'), NOMODS, &mut host);
    assert_eq!(term.input.len(), MAX_INPUT);
}

#[test]
fn an_empty_line_runs_nothing_and_unknown_commands_report_an_error() {
    let mut d = desk();
    let mut now = 1_000;
    let (mut t, mut term) = sign_in(&mut d, fresh_vfs(), "bob", "builder", &mut now);
    let n = term.lines.len();
    assert_eq!(type_line(&mut t, &mut term, "   "), Effect::None);
    assert_eq!(term.lines.len(), n + 1, "only the echoed prompt");
    run(&mut t, &mut term, "nosuchcommand");
    assert!(term.lines.last().unwrap().1, "errors are flagged");
}
