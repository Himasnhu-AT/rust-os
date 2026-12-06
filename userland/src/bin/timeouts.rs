#![no_std]
#![no_main]

use userland::*;

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let ep = ep_create() as u64;
    let mut buf = [0u8; 256];
    let t0 = uptime_ms();
    if recv_timeout(ep, &mut buf, 30).0 != ETIMEDOUT {
        exit(1);
    }
    if uptime_ms() < t0 + 30 {
        exit(2); // returned early
    }
    if send_timeout(ep, b"nobody listens", NO_CAP, 30) != ETIMEDOUT {
        exit(3);
    }
    // the timed-out message must not linger: a receiver now finds nothing
    if recv_timeout(ep, &mut buf, 10).0 != ETIMEDOUT {
        exit(4);
    }
    if wait_timeout(10).0 != ECHILD {
        exit(5); // no children
    }
    if kill(getpid() as i64 - 1) != -3 || kill(0) != -3 {
        exit(6); // may only kill own children
    }
    if recv_timeout(ep, &mut buf, 600_000).0 != -22 {
        exit(7); // absurd timeout rejected
    }
    print("timeouts: recv/send/wait timeouts and kill rules OK\n");
    exit(0)
}
