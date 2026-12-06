#![no_std]
#![no_main]

use userland::*;

/// What init does when a service exits.
#[derive(Clone, Copy, PartialEq)]
enum Restart {
    /// Run once; a failure is reported but not retried.
    Never,
    /// Restart after a non-zero exit, up to `max` times; then give up.
    OnFailure,
}

struct Service {
    name: &'static str,
    policy: Restart,
    max_restarts: u32,
    restarts: u32,
    pid: i64,
}

/// Services are started in table order. There is no readiness protocol yet, so ordering only
/// controls who is created first, not who is ready first (see ROADMAP M5).
const SERVICES: usize = 3;

fn start(s: &mut Service) {
    s.pid = spawn(s.name, NO_CAP, 0);
    if s.pid < 0 {
        print("init: cannot start ");
        print(s.name);
        print("\n");
        exit(2);
    }
}

fn say_num(prefix: &str, n: u64, suffix: &str) {
    let mut digits = [0u8; 20];
    let mut i = digits.len();
    let mut v = n;
    loop {
        i -= 1;
        digits[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    print(prefix);
    write(1, &digits[i..]);
    print(suffix);
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let mut svc = [
        Service { name: "crasher", policy: Restart::OnFailure, max_restarts: 3, restarts: 0, pid: -1 },
        Service { name: "capfill", policy: Restart::Never, max_restarts: 0, restarts: 0, pid: -1 },
        Service { name: "hello", policy: Restart::Never, max_restarts: 0, restarts: 0, pid: -1 },
    ];
    debug_assert!(svc.len() == SERVICES);
    print("init: starting services\n");
    for s in svc.iter_mut() {
        start(s);
    }
    // Supervise: wait() returns each exit as it happens; -10 (no children) means all have settled.
    // A long-running init would block here forever once its services are all up.
    loop {
        let (pid, code) = wait();
        if pid < 0 {
            break;
        }
        let Some(s) = svc.iter_mut().find(|s| s.pid == pid) else {
            continue;
        };
        if code == 0 {
            print("init: ");
            print(s.name);
            print(" finished\n");
        } else if s.policy == Restart::OnFailure && s.restarts < s.max_restarts {
            s.restarts += 1;
            print("init: ");
            print(s.name);
            say_num(" failed with status ", code as u64, ", restarting\n");
            start(s);
        } else {
            print("init: ");
            print(s.name);
            say_num(" failed permanently after ", s.restarts as u64, " restarts\n");
        }
    }
    print("init: all services settled\n");
    exit(0)
}
