#![no_std]
#![no_main]

use userland::*;

/// Receives two requests on its bootstrap endpoint (handle 0). Request 1 carries a reply endpoint,
/// request 2 carries a shared-memory object whose contents it checks.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let mut buf = [0u8; 256];
    let (n, reply) = recv(0, &mut buf);
    if n != 5 || &buf[..5] != b"hello" || reply < 0 {
        exit(10);
    }
    let reply = reply as u64;
    send(reply, b"world", NO_CAP);

    let (n, shm) = recv(0, &mut buf);
    if n != 3 || &buf[..3] != b"shm" || shm < 0 {
        exit(11);
    }
    if shm_map(shm as u64, SHM_BASE) != 0 {
        exit(12);
    }
    // SAFETY: SHM_BASE was just mapped (one readable page) by shm_map.
    let seen = unsafe { core::slice::from_raw_parts(SHM_BASE as *const u8, 7) };
    if seen == b"shared!" {
        send(reply, b"shm ok", NO_CAP);
        print("echo-server: served 2 requests\n");
        exit(0)
    }
    send(reply, b"shm bad", NO_CAP);
    exit(13)
}
