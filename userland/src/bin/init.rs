#![no_std]
#![no_main]

use userland::*;

/// The first user process: creates an endpoint and starts the server and client, handing each
/// only the rights it needs (server: receive; client: send).
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    print("init: starting servers\n");
    let ep = ep_create();
    if ep < 0 {
        exit(1);
    }
    if spawn("echo-server", ep as u64, R_RECV) < 0 {
        exit(2);
    }
    if spawn("echo-client", ep as u64, R_SEND) < 0 {
        exit(3);
    }
    print("init: done\n");
    exit(0)
}
