//! Boot test of the desktop's Terminal path, without a display: the kernel's end of the link to
//! `deskd` starts a session as alice, types into her EL0 shell and reads what it prints, uses the
//! file requests the file manager and editor use, checks that her identity is enforced, ends the
//! shell with `exit`, opens a second session, and finally closes the link (the daemon must stop
//! its file service and exit).
use crate::{deskd, desktop, irq, sched};
use alloc::{string::String, vec::Vec};
use deskproto::{FromDeskd, FsRep, FsReq, ToDeskd};

/// Reads the daemon's messages until `done` accepts what has arrived; panics after `ms`.
fn until(
    link: &mut deskd::Link,
    ms: u64,
    what: &str,
    seen: &mut Vec<FromDeskd>,
    mut done: impl FnMut(&[FromDeskd]) -> bool,
) {
    let t0 = desktop::uptime_ms();
    loop {
        link.poll(seen)
            .unwrap_or_else(|e| panic!("desktop session: {what}: {e}"));
        if done(seen) {
            return;
        }
        assert!(
            desktop::uptime_ms() < t0 + ms,
            "desktop session: timed out waiting for {what}; got {seen:?} (text {:?})",
            text(seen)
        );
        irq::wait();
    }
}

fn text(seen: &[FromDeskd]) -> String {
    let mut b = Vec::new();
    for m in seen {
        if let FromDeskd::Output(o) = m {
            b.extend_from_slice(o);
        }
    }
    String::from_utf8_lossy(&b).into_owned()
}

fn fs(link: &mut deskd::Link, id: u32, req: FsReq) -> FsRep {
    link.send(&ToDeskd::Fs { id, req })
        .unwrap_or_else(|e| panic!("desktop session: {e}"));
    let mut seen = Vec::new();
    until(link, 20_000, "a file reply", &mut seen, |s| {
        s.iter()
            .any(|m| matches!(m, FromDeskd::Fs { id: i, .. } if *i == id))
    });
    seen.into_iter()
        .find_map(|m| match m {
            FromDeskd::Fs { id: i, rep } if i == id => Some(rep),
            _ => None,
        })
        .expect("reply present")
}

fn start(link: &mut deskd::Link) {
    link.send(&ToDeskd::Start {
        uid: 1000,
        gid: 100,
        groups: Vec::new(),
        home: "/home/alice".into(),
    })
    .unwrap_or_else(|e| panic!("desktop session: {e}"));
}

pub fn run() {
    let mut link = deskd::spawn().unwrap_or_else(|e| panic!("desktop session: {e}"));
    let pid = link.pid;
    let mut seen = Vec::new();
    until(&mut link, 90_000, "the file service", &mut seen, |s| {
        s.contains(&FromDeskd::Ready)
    });

    start(&mut link);
    until(&mut link, 20_000, "the shell prompt", &mut seen, |s| {
        s.contains(&FromDeskd::Started) && text(s).ends_with("$ ")
    });
    let mut seen = Vec::new();
    link.send(&ToDeskd::Input(
        b"echo hi from the desktop shell\n".to_vec(),
    ))
    .unwrap_or_else(|e| panic!("desktop session: {e}"));
    until(&mut link, 20_000, "the echo output", &mut seen, |s| {
        text(s).contains("\nhi from the desktop shell\n") && text(s).ends_with("$ ")
    });

    // the file requests of the file manager and the editor, as alice
    let path = || String::from("/home/alice/desk-note.txt");
    let w = fs(
        &mut link,
        1,
        FsReq::Write {
            path: path(),
            offset: 0,
            truncate: true,
            data: b"written by the desktop".to_vec(),
        },
    );
    assert_eq!(w, FsRep::Wrote(22), "write through the daemon");
    let r = fs(
        &mut link,
        2,
        FsReq::Read {
            path: path(),
            offset: 0,
            len: 100,
        },
    );
    assert_eq!(r, FsRep::Data(b"written by the desktop".to_vec()));
    assert!(matches!(
        fs(&mut link, 3, FsReq::Stat { path: path() }),
        FsRep::Stat {
            size: 22,
            dir: false,
            ..
        }
    ));
    assert!(matches!(
        fs(
            &mut link,
            4,
            FsReq::Entry {
                path: "/home/alice".into(),
                index: 0
            }
        ),
        FsRep::Entry(Some(_))
    ));
    // and the shell sees the same file
    let mut seen = Vec::new();
    link.send(&ToDeskd::Input(b"cat desk-note.txt\n".to_vec()))
        .unwrap_or_else(|e| panic!("desktop session: {e}"));
    until(&mut link, 20_000, "cat output", &mut seen, |s| {
        text(s).contains("written by the desktop") && text(s).ends_with("$ ")
    });
    // her identity is enforced: no reading the password hashes, no writing in /etc
    assert_eq!(
        fs(
            &mut link,
            5,
            FsReq::Read {
                path: "/etc/shadow".into(),
                offset: 0,
                len: 10
            }
        ),
        FsRep::Err(fsproto::wire::EACCES)
    );
    assert_eq!(
        fs(
            &mut link,
            6,
            FsReq::Write {
                path: "/etc/evil".into(),
                offset: 0,
                truncate: true,
                data: b"x".to_vec()
            }
        ),
        FsRep::Err(fsproto::wire::EACCES)
    );

    // exit ends the session; the shell's status comes back
    let mut seen = Vec::new();
    link.send(&ToDeskd::Input(b"exit\n".to_vec()))
        .unwrap_or_else(|e| panic!("desktop session: {e}"));
    until(&mut link, 20_000, "the shell to exit", &mut seen, |s| {
        s.contains(&FromDeskd::Exited(0))
    });

    // a second session sees the files of the first (the file service lives for the whole boot),
    // and Stop ends it without the shell's help
    start(&mut link);
    let mut seen = Vec::new();
    until(&mut link, 20_000, "the second shell", &mut seen, |s| {
        s.contains(&FromDeskd::Started) && text(s).ends_with("$ ")
    });
    assert_eq!(
        fs(
            &mut link,
            7,
            FsReq::Read {
                path: path(),
                offset: 0,
                len: 100
            }
        ),
        FsRep::Data(b"written by the desktop".to_vec())
    );
    link.send(&ToDeskd::Stop)
        .unwrap_or_else(|e| panic!("desktop session: {e}"));
    assert_eq!(
        fs(&mut link, 8, FsReq::Stat { path: path() }),
        FsRep::Err(fsproto::wire::EACCES),
        "after Stop nobody may use the user's identity"
    );

    // closing the link stops the daemon and its file service
    drop(link);
    let t0 = desktop::uptime_ms();
    while sched::snapshot().iter().any(|t| t.0 == pid) {
        assert!(
            desktop::uptime_ms() < t0 + 10_000,
            "deskd did not exit when the link closed"
        );
        sched::yield_now();
        irq::wait();
    }
    crate::println!(
        "selftest: desktop session OK (EL0 shell on pipes as alice, file requests, identity, restart, stop)"
    );
}
