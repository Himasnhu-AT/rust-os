#![no_std]
#![no_main]

use fsproto::wire::*;
use userland::fs::{Control, Fs};
use userland::*;

/// The scripted session sh will run, written to the file service as /test.sh.
static SCRIPT: &str = include_str!("../../sh/session.sh");

/// Starts the file service, uses one client session to store the script, then starts the shell with
/// a second session; waits for the shell and stops the service. Exits 0 only if the shell does.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let ep = ep_create() as u64;
    let vfsd = spawn("vfsd", ep, R_RECV | R_SEND | R_GRANT);
    if vfsd < 0 {
        exit(1);
    }
    // the unbadged send capability is the control channel: bind both badges to root explicitly
    let ctl_cap = cap_derive(ep, R_SEND);
    if ctl_cap < 0 {
        exit(9);
    }
    {
        let Ok(ctl) = Control::connect(ctl_cap as u64) else {
            exit(10)
        };
        if ctl.bind(1, 0, 0, &[]).is_err() || ctl.bind(2, 0, 0, &[]).is_err() {
            exit(11);
        }
    }
    let writer = cap_derive_badged(ep, R_SEND | R_GRANT, 1);
    if writer < 0 {
        exit(2);
    }
    {
        let Ok(fs) = Fs::connect(writer as u64) else {
            exit(3)
        };
        let Ok(f) = fs.open("/test.sh", O_WRITE | O_CREATE | O_EXCL) else {
            exit(4)
        };
        if f.write(0, SCRIPT.as_bytes()) != Ok(SCRIPT.len()) || f.close().is_err() {
            exit(5);
        }
    }
    let shell_cap = cap_derive_badged(ep, R_SEND | R_GRANT, 2);
    if shell_cap < 0 {
        exit(6);
    }
    let sh = spawn("sh", shell_cap as u64, R_SEND);
    if sh < 0 {
        exit(7);
    }
    cap_close(shell_cap as u64);
    let mut result = 8;
    loop {
        let (pid, code) = wait();
        if pid < 0 {
            break;
        }
        if pid == sh {
            result = code as u64;
            break;
        }
    }
    kill(vfsd);
    wait(); // collect the service so nothing outlives the demo
    if result == 0 {
        print("sh-demo: shell session OK\n");
    } else {
        print("sh-demo: the shell failed\n");
    }
    exit(result)
}
