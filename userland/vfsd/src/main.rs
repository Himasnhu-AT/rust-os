//! The file service: receives requests on its bootstrap endpoint (handle 0), tells clients apart by
//! the badge of the capability they used, and answers over each client's reply endpoint.
//!
//! Who a client acts as is not up to the client: a badge acts as the user it was bound to over the
//! control channel, which is the unbadged send capability (badge 0) that only the creator of the
//! endpoint holds, and passes on to the login authority. A badge nobody bound gets EACCES from its
//! first request and nothing else; there is no default user. Binding, unbinding and the rules
//! around them are in fsserver (host-tested); this program only moves messages. All filesystem
//! logic is in fsproto::server (host-tested); this program only moves messages, capabilities and
//! shared memory.
#![no_std]
#![no_main]

extern crate alloc;

use core::ptr::{read_volatile, write_volatile};
use fsproto::wire::*;
use fsserver::{Buf, MAX_SESSIONS, Server};
use linked_list_allocator::LockedHeap;
use userland::*;

const HEAP_SIZE: usize = 2 * 1024 * 1024;
const FS_CAPACITY: usize = 1024 * 1024;
/// Address-space spacing of the per-session shared buffers (BUF_SIZE rounded up generously).
const SLOT_STRIDE: u64 = 0x1_0000;
/// How long to wait for a client to take a reply before treating it as dead.
const REPLY_TIMEOUT_MS: u64 = 200;

#[global_allocator]
static ALLOC: LockedHeap = LockedHeap::empty();

#[unsafe(link_section = ".bss.heap")]
static mut HEAP: [u8; HEAP_SIZE] = [0; HEAP_SIZE];

/// A client's transfer buffer in shared memory. Accessed with volatile reads and writes: the client
/// can modify it at any time, so it is never exposed as a Rust slice.
struct ShmBuf {
    base: *mut u8,
}

impl Buf for ShmBuf {
    fn len(&self) -> usize {
        BUF_SIZE
    }
    fn copy_out(&self, off: usize, dst: &mut [u8]) {
        assert!(off + dst.len() <= BUF_SIZE);
        for (i, d) in dst.iter_mut().enumerate() {
            // SAFETY: base..base+BUF_SIZE is the mapped buffer (checked above).
            *d = unsafe { read_volatile(self.base.add(off + i)) };
        }
    }
    fn copy_in(&mut self, off: usize, src: &[u8]) {
        assert!(off + src.len() <= BUF_SIZE);
        for (i, s) in src.iter().enumerate() {
            // SAFETY: as above; the shared object was mapped writable.
            unsafe { write_volatile(self.base.add(off + i), *s) };
        }
    }
}

#[derive(Clone, Copy)]
struct Link {
    /// Send capability for answering this client (-1 = none yet).
    reply: i64,
    base: Option<*mut u8>,
    /// The slot's address range holds a mapping already (there is no unmap yet, so it cannot be reused).
    mapped: bool,
}

fn send_reply(reply: i64, r: &Reply) -> bool {
    let mut m = [0u8; MAX_MSG];
    let Ok(n) = r.encode(&mut m) else {
        return false;
    };
    send_timeout(reply as u64, &m[..n], NO_CAP, REPLY_TIMEOUT_MS) == 0
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    // SAFETY: HEAP is a private static handed to the allocator exactly once, before any allocation.
    unsafe { ALLOC.lock().init((&raw mut HEAP).cast::<u8>(), HEAP_SIZE) };
    let mut server = Server::new(FS_CAPACITY);
    let mut links = [Link {
        reply: -1,
        base: None,
        mapped: false,
    }; MAX_SESSIONS];
    print("vfsd: serving\n");
    // the control channel's reply endpoint (-1 = not attached)
    let mut ctl_reply: i64 = -1;
    let mut buf = [0u8; 256];
    loop {
        let (n, cap, badge) = recv_full(0, &mut buf, FOREVER);
        if n < 0 {
            print("vfsd: receive failed\n");
            exit(1);
        }
        let msg = &buf[..n as usize];
        if badge == 0 {
            control(&mut server, &mut links, &mut ctl_reply, msg, cap);
            continue;
        }
        let Ok(slot) = server.session_for(badge) else {
            // a badge nobody bound (or too many clients): no session. The only thing a client can
            // be told is the refusal of its attach request, which carries the capability to answer on.
            refuse(msg, cap);
            continue;
        };
        let req = match Request::decode(msg) {
            Ok(r) => r,
            Err(_) => {
                if cap >= 0 {
                    cap_close(cap as u64);
                }
                if links[slot].reply >= 0 {
                    send_reply(links[slot].reply, &Reply::err(EPROTO));
                }
                continue;
            }
        };
        let link = &mut links[slot];
        let reply = match req {
            Request::AttachReply => {
                if cap < 0 {
                    continue; // nothing to answer on
                }
                if link.reply >= 0 {
                    cap_close(link.reply as u64);
                }
                link.reply = cap;
                Reply::new(OK, 0, 0)
            }
            Request::AttachShm { pages } => {
                if cap < 0 || link.reply < 0 {
                    if cap >= 0 {
                        cap_close(cap as u64);
                    }
                    continue;
                }
                let va = SHM_BASE + slot as u64 * SLOT_STRIDE;
                let r = if pages as usize != BUF_PAGES {
                    Reply::err(EINVAL)
                } else if link.mapped {
                    Reply::err(EBUSY)
                } else if shm_map(cap as u64, va) < 0 {
                    Reply::err(EINVAL)
                } else {
                    link.mapped = true;
                    link.base = Some(va as *mut u8);
                    Reply::new(OK, 0, 0)
                };
                cap_close(cap as u64);
                r
            }
            other => {
                if cap >= 0 {
                    cap_close(cap as u64); // requests carry no capability: do not let clients fill our table
                }
                match (link.reply >= 0, link.base) {
                    (true, Some(base)) => server.handle(slot, other, &mut ShmBuf { base }),
                    (true, None) => Reply::err(EPROTO), // not attached to shared memory yet
                    (false, _) => continue,
                }
            }
        };
        if link.reply >= 0 && !send_reply(link.reply, &reply) {
            // the client is gone or stuck: forget it and release what it held open
            print("vfsd: client unresponsive, dropping session\n");
            release(&mut server, &mut links, slot, badge);
        }
    }
}

/// Ends the session in this slot: closes its reply endpoint and, because a shared-memory window
/// cannot be unmapped yet, retires the slot if it ever had one.
fn release(server: &mut Server, links: &mut [Link; MAX_SESSIONS], slot: usize, badge: u64) {
    server.close_session(badge);
    let link = &mut links[slot];
    if link.reply >= 0 {
        cap_close(link.reply as u64);
    }
    link.reply = -1;
    link.base = None;
    if link.mapped && server.retire_slot(slot).is_err() {
        print("vfsd: cannot retire a session slot\n");
        exit(2);
    }
}

/// Answers the refusal of an attach request from a badge without a session, and drops anything else.
fn refuse(msg: &[u8], cap: i64) {
    if cap < 0 {
        return;
    }
    if matches!(Request::decode(msg), Ok(Request::AttachReply)) {
        send_reply(cap, &Reply::err(EACCES));
    }
    cap_close(cap as u64);
}

/// One message on the control channel (badge 0).
fn control(
    server: &mut Server,
    links: &mut [Link; MAX_SESSIONS],
    ctl_reply: &mut i64,
    msg: &[u8],
    cap: i64,
) {
    let req = match Request::decode(msg) {
        Ok(r) => r,
        Err(_) => {
            if cap >= 0 {
                cap_close(cap as u64);
            }
            if *ctl_reply >= 0 {
                send_reply(*ctl_reply, &Reply::err(EPROTO));
            }
            return;
        }
    };
    if let Request::AttachReply = req {
        if cap < 0 {
            return;
        }
        if *ctl_reply >= 0 {
            cap_close(*ctl_reply as u64);
        }
        *ctl_reply = cap;
        send_reply(cap, &Reply::new(OK, 0, 0));
        return;
    }
    if cap >= 0 {
        cap_close(cap as u64);
    }
    if *ctl_reply < 0 {
        return; // nothing to answer on
    }
    // the session of a badge about to be unbound is released here too (its reply endpoint, its slot)
    let ending = match req {
        Request::Unbind { badge } => server.slot(badge).map(|s| (s, badge)),
        _ => None,
    };
    let reply = server.control(req);
    if reply.status == OK
        && let Some((slot, badge)) = ending
    {
        release(server, links, slot, badge);
    }
    if !send_reply(*ctl_reply, &reply) {
        print("vfsd: control client unresponsive\n");
        cap_close(*ctl_reply as u64);
        *ctl_reply = -1;
    }
}
