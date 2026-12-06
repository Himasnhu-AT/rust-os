#![no_std]
#![no_main]

use userland::*;

/// Starts the file service and two clients with separately badged capabilities, waits for them,
/// then stops the service.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let ep = ep_create() as u64;
    let vfsd = spawn("vfsd", ep, R_RECV | R_SEND | R_GRANT);
    if vfsd < 0 {
        exit(1);
    }
    // bind both badges to root through the control channel (the unbadged capability); a badge that
    // is not bound would be refused
    let ctl_cap = cap_derive(ep, R_SEND);
    if ctl_cap < 0 {
        exit(5);
    }
    {
        let Ok(ctl) = userland::fs::Control::connect(ctl_cap as u64) else {
            exit(6)
        };
        if ctl.bind(1, 0, 0, &[]).is_err() || ctl.bind(2, 0, 0, &[]).is_err() {
            exit(7);
        }
    }
    // each client gets a send-only capability stamped with its own badge
    let mut clients = 0;
    for (name, badge) in [("vfs-client", 1u64), ("vfs-client2", 2u64)] {
        let c = cap_derive_badged(ep, R_SEND | R_GRANT, badge);
        if c < 0 || spawn(name, c as u64, R_SEND) < 0 {
            exit(2);
        }
        cap_close(c as u64);
        clients += 1;
    }
    let mut bad = 0;
    while clients > 0 {
        let (pid, code) = wait();
        if pid < 0 {
            exit(3);
        }
        if code != 0 {
            print("vfs-demo: a client failed\n");
            bad += 1;
        }
        clients -= 1;
    }
    kill(vfsd);
    wait(); // collect the service so nothing outlives the demo
    if bad == 0 {
        print("vfs-demo: file service OK\n");
        exit(0);
    }
    exit(4)
}
