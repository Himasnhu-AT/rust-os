#![no_std]
#![no_main]

//! Adversarial test of the spawn policy (libs/sandbox). Started by the kernel it is a system process
//! and starts an unprivileged copy of itself ("unpriv"), which then tries to start every system
//! program, to exhaust its job with a spawn bomb and to dig too deep with a chain of spawns. Every
//! attempt must fail with the exact error; the exit status names the failing check.

use sandbox::{Class, MAX_JOB_PROCS, MAX_SPAWN_DEPTH, SYSTEM_PROGRAMS};
use userland::*;

const EPERM: i64 = -1;
const ENOENT: i64 = -2;
const EAGAIN: i64 = -11;

fn fail(code: u64, what: &str) -> ! {
    uprintln!("sandbox-probe: FAILED check {code}: {what}");
    exit(code)
}

/// Waits for one child and returns its exit status; fails the probe if there is none.
fn reap() -> i64 {
    let (pid, code) = wait();
    if pid < 0 {
        fail(90, "wait found no child");
    }
    code
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start(ptr: usize, len: usize) -> ! {
    let Ok(a) = args(ptr, len) else {
        fail(1, "undecodable arguments")
    };
    match (a.get(0), a.get(1)) {
        (None, _) => system(),
        (Some("unpriv"), _) => unpriv(),
        (Some("nap"), _) => loop {
            sleep_ms(1000);
        },
        (Some("dive"), Some(k)) => dive(k.as_bytes()[0] - b'0'),
        _ => fail(2, "unknown mode"),
    }
}

fn identity() -> (u64, u64, u64) {
    let (class, rest) = syscall2(SYS_SANDBOX_INFO, 0, 0, 0);
    (class as u64, rest as u64 & 0xffff_ffff, rest as u64 >> 32)
}

/// The system process: starts the unprivileged probe, then shows system spawns still work.
fn system() -> ! {
    if identity() != (Class::System.as_u64(), 0, 0) {
        fail(3, "kernel-started process is not (system, uid 0, depth 0)");
    }
    if spawn_args("sandbox-probe", &["unpriv"], NO_CAP, 0) < 0 {
        fail(4, "cannot start the unprivileged probe");
    }
    if reap() != 0 {
        fail(5, "the unprivileged probe failed");
    }
    // after the bomb, a system process can still start programs and a job slot is free again
    if spawn("hello", NO_CAP, 0) < 0 {
        fail(6, "system process cannot start a program after the bomb");
    }
    if reap() != 0 {
        fail(7, "hello failed");
    }
    uprintln!("sandbox-probe: spawn policy OK");
    exit(0)
}

/// The attacker: a session process one spawn below the system probe.
fn unpriv() -> ! {
    if identity() != (Class::Session.as_u64(), 0, 1) {
        fail(
            10,
            "child of a system process is not (session, inherited uid 0, depth 1)",
        );
    }
    // 1. no system program, with or without arguments or a capability argument
    for name in SYSTEM_PROGRAMS {
        if spawn(name, NO_CAP, 0) != EPERM {
            fail(11, name);
        }
        if spawn_args(name, &["-x", "y"], NO_CAP, 0) != EPERM {
            fail(12, name);
        }
    }
    // names are matched exactly: near misses are just programs that do not exist
    for name in ["authd2", "Authd", "login ", "/init"] {
        if spawn(name, NO_CAP, 0) != ENOENT {
            fail(13, name);
        }
    }
    // 2. a spawn bomb ends in EAGAIN at exactly the job limit (this process counts as one)
    let mut kids = [0i64; MAX_JOB_PROCS + 8];
    let mut n = 0;
    loop {
        if n == kids.len() {
            fail(20, "the bomb was never stopped");
        }
        let pid = spawn_args("sandbox-probe", &["nap"], NO_CAP, 0);
        if pid == EAGAIN {
            break;
        }
        if pid < 0 {
            fail(21, "bomb spawn failed with another error");
        }
        kids[n] = pid;
        n += 1;
    }
    if n != MAX_JOB_PROCS - 1 {
        fail(22, "the bomb stopped at the wrong count");
    }
    for &pid in &kids[..n] {
        if kill(pid) != 0 {
            fail(23, "cannot kill a bomb child");
        }
    }
    for _ in 0..n {
        if reap() != 137 {
            fail(24, "a bomb child did not end as killed");
        }
    }
    // the slots are free again once the children are gone
    let pid = spawn_args("sandbox-probe", &["nap"], NO_CAP, 0);
    if pid < 0 || kill(pid) != 0 || reap() != 137 {
        fail(25, "no spawn slot after the bomb was cleaned up");
    }
    // 3. a chain of spawns stops at the depth limit: this process is depth 1, so the deepest process
    // that is allowed is MAX_SPAWN_DEPTH and it reports its own depth
    if spawn_args("sandbox-probe", &["dive", "1"], NO_CAP, 0) < 0 {
        fail(30, "cannot start the dive chain");
    }
    let r = reap();
    if r != 100 + MAX_SPAWN_DEPTH as i64 {
        fail(31, "the spawn chain was not stopped at the depth limit");
    }
    uprintln!("sandbox-probe: unprivileged process confined");
    exit(0)
}

/// Starts the next link of the chain until the kernel refuses; the last link exits with 100 + its depth.
fn dive(k: u8) -> ! {
    let (_, _, depth) = identity();
    if depth != k as u64 + 1 {
        fail(40, "chain link has the wrong depth");
    }
    let next = [b'0' + k + 1];
    let next = core::str::from_utf8(&next).unwrap_or("9");
    let pid = spawn_args("sandbox-probe", &["dive", next], NO_CAP, 0);
    if pid == EAGAIN {
        exit(100 + depth)
    }
    if pid < 0 {
        fail(41, "chain spawn failed with another error");
    }
    exit(reap() as u64)
}
