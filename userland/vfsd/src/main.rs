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
//!
//! With `--disk` the tree is kept on the block device (see the `persist` crate): a blank disk is
//! formatted, a valid one is mounted and checked, anything else is a fatal error with the reason
//! printed, and every request that changes the tree is saved before it is answered. Without
//! `--disk` the tree lives in memory only. If `--disk` is given on a machine with no block device
//! the service says so and runs in memory.
#![no_std]
#![no_main]

extern crate alloc;

use core::ptr::{read_volatile, write_volatile};
use ffs::{BLOCK_SIZE, BlockDevice, IoError};
use fsproto::wire::*;
use fsserver::{BindPolicy, Buf, MAX_SESSIONS, Server};
use linked_list_allocator::LockedHeap;
use persist::{OpenError, Origin, Store};
use userland::*;

/// The tree (up to FS_CAPACITY), a copy of it while it is encoded or decoded, and the filesystem's buffers.
const HEAP_SIZE: usize = 6 * 1024 * 1024;
const FS_CAPACITY: usize = 1024 * 1024;
/// Address-space spacing of the per-session shared buffers (BUF_SIZE rounded up generously).
const SLOT_STRIDE: u64 = 0x1_0000;
/// How long to wait for a client to take a reply before treating it as dead.
const REPLY_TIMEOUT_MS: u64 = 200;

/// What the control channel (badge 0) may bind. Today vfsd has exactly one control channel, held by
/// whoever created the endpoint and passed on to authd and the installer, so it is unrestricted.
/// Narrower channels (appd: [BindPolicy::APP]; authd: [BindPolicy::SYSTEM]) need the kernel to hand
/// out more than one control badge; until then this constant is the single place that decides.
const CONTROL_POLICY: BindPolicy = BindPolicy::UNRESTRICTED;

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

/// The disk behind the block-device system calls, one 4 KiB filesystem block at a time.
struct KernelDisk {
    blocks: u64,
}

impl BlockDevice for KernelDisk {
    fn block_count(&self) -> u64 {
        self.blocks
    }
    fn read_block(&mut self, block: u64, buf: &mut [u8; BLOCK_SIZE]) -> Result<(), IoError> {
        if block >= self.blocks {
            return Err(IoError::OutOfRange);
        }
        match blk_read(block, buf) {
            0 => Ok(()),
            _ => Err(IoError::Device),
        }
    }
    fn write_block(&mut self, block: u64, buf: &[u8; BLOCK_SIZE]) -> Result<(), IoError> {
        if block >= self.blocks {
            return Err(IoError::OutOfRange);
        }
        match blk_write(block, buf) {
            0 => Ok(()),
            _ => Err(IoError::Device),
        }
    }
    fn flush(&mut self) -> Result<(), IoError> {
        match blk_flush() {
            0 => Ok(()),
            _ => Err(IoError::Device),
        }
    }
}

fn fatal(what: &str) -> ! {
    print(what);
    exit(1)
}

/// Brings the disk up as the policy in `persist` says. Returns None when the machine has no block
/// device (said out loud); every other problem is fatal and nothing is written to a disk that
/// failed verification.
fn open_disk(server: &mut Server) -> Option<Store<KernelDisk>> {
    let blocks = blk_open();
    if blocks == ENODEV {
        print("vfsd: no block device: files live in memory only and are lost at power off\n");
        return None;
    }
    if blocks <= 0 {
        fatal(&alloc::format!(
            "vfsd: cannot claim the disk (error {blocks})\n"
        ));
    }
    let disk = KernelDisk {
        blocks: blocks as u64,
    };
    match Store::open(disk, FS_CAPACITY) {
        Ok(o) => {
            match o.origin {
                Origin::Formatted => print(&alloc::format!(
                    "vfsd: formatted a blank disk ({blocks} blocks of 4096 bytes)\n"
                )),
                Origin::Mounted => print(&alloc::format!(
                    "vfsd: mounted the disk: journal replayed if needed, filesystem check clean, snapshot {} ({} bytes of files)\n",
                    o.store.generation(),
                    o.vfs.used_bytes()
                )),
            }
            if !o.found_snapshot && o.origin == Origin::Mounted {
                print("vfsd: the disk holds a filesystem but no saved tree: starting empty\n");
            }
            *server.vfs_mut() = o.vfs;
            Some(o.store)
        }
        Err(e) => {
            let why = match e {
                OpenError::NotBlank { block } => alloc::format!(
                    "block 0 is empty but block {block} is not: this disk holds data or is damaged, it is NOT being formatted"
                ),
                OpenError::Fsck { issues, first } => {
                    alloc::format!(
                        "the filesystem check found {issues} problem(s), the first is {first:?}"
                    )
                }
                other => alloc::format!("{other:?}"),
            };
            fatal(&alloc::format!(
                "vfsd: FATAL: the disk is not usable and was left untouched: {why}\n"
            ))
        }
    }
}

/// Saves the tree; failing to do so is fatal (stopping is better than telling clients that data is
/// safe when it is not).
fn save(store: &mut Store<KernelDisk>, server: &Server) {
    if let Err(e) = store.commit(server.vfs()) {
        print(&alloc::format!(
            "vfsd: FATAL: cannot save the tree to the disk: {e:?}\n"
        ));
        exit(3);
    }
}

#[derive(Clone, Copy)]
struct Link {
    /// Send capability for answering this client (-1 = none yet).
    reply: i64,
    base: Option<*mut u8>,
    /// The slot's address range holds a mapping (it is unmapped when the session ends, so the slot
    /// can be used again).
    mapped: bool,
}

fn send_reply(reply: i64, r: &Reply) -> bool {
    send_reply_cap(reply, r, NO_CAP)
}

/// Answers a client, handing it the capability `xfer` (a handle of ours, or NO_CAP) along with it.
fn send_reply_cap(reply: i64, r: &Reply, xfer: u64) -> bool {
    let mut m = [0u8; MAX_MSG];
    let Ok(n) = r.encode(&mut m) else {
        return false;
    };
    send_timeout(reply as u64, &m[..n], xfer, REPLY_TIMEOUT_MS) == 0
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start(ptr: usize, len: usize) -> ! {
    // SAFETY: HEAP is a private static handed to the allocator exactly once, before any allocation.
    unsafe { ALLOC.lock().init((&raw mut HEAP).cast::<u8>(), HEAP_SIZE) };
    let want_disk = match args(ptr, len) {
        Ok(a) if a.is_empty() => false,
        Ok(a) if a.len() == 1 && a.get(0) == Some("--disk") => true,
        _ => {
            print("usage: vfsd [--disk]\n");
            exit(2)
        }
    };
    let mut server = Server::new(FS_CAPACITY);
    let mut store = if want_disk {
        open_disk(&mut server)
    } else {
        None
    };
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
        let mutates = req.mutates();
        let link = &mut links[slot];
        // the capability to hand over with the reply (Delegate), closed here once sent
        let mut xfer = NO_CAP;
        let mut delegated = None;
        let reply = match req {
            Request::Delegate => {
                if cap >= 0 {
                    cap_close(cap as u64);
                }
                if link.reply < 0 {
                    continue;
                }
                match server.delegate(badge) {
                    Ok(child) => {
                        // vfsd's own handle 0 is the unbadged endpoint: derive a send capability for the new badge
                        let c = cap_derive_badged(0, R_SEND | R_GRANT, child);
                        if c < 0 {
                            let _ = server.revoke(badge, child);
                            Reply::err(EMFILE)
                        } else {
                            xfer = c as u64;
                            delegated = Some(child);
                            Reply::new(OK, child, 0)
                        }
                    }
                    Err(e) => Reply::err(e),
                }
            }
            Request::Revoke { badge: child } => {
                if cap >= 0 {
                    cap_close(cap as u64);
                }
                if link.reply < 0 {
                    continue;
                }
                let child_slot = server.slot(child);
                match server.revoke(badge, child) {
                    Ok(()) => {
                        if let Some(s) = child_slot {
                            release_link(&mut links[s]);
                        }
                        Reply::new(OK, 0, 0)
                    }
                    Err(e) => Reply::err(e),
                }
            }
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
        // what changed is on the disk before anyone is told it succeeded
        if mutates && let Some(st) = store.as_mut() {
            save(st, &server);
        }
        let reply_to = links[slot].reply;
        if reply_to >= 0 && !send_reply_cap(reply_to, &reply, xfer) {
            // the client is gone or stuck: forget it and release what it held open
            print("vfsd: client unresponsive, dropping session\n");
            if let Some(child) = delegated {
                let _ = server.revoke(badge, child);
            }
            release(&mut server, &mut links, slot, badge);
        }
        if xfer != NO_CAP {
            cap_close(xfer);
        }
    }
}

/// Ends the session in this slot: closes its handles, its reply endpoint and unmaps its window.
fn release(server: &mut Server, links: &mut [Link; MAX_SESSIONS], slot: usize, badge: u64) {
    server.close_session(badge);
    release_link(&mut links[slot]);
}

/// Closes a session slot's reply endpoint and unmaps its shared buffer, so the slot can serve the
/// next client.
fn release_link(link: &mut Link) {
    if link.reply >= 0 {
        cap_close(link.reply as u64);
    }
    link.reply = -1;
    if let Some(base) = link.base.take()
        && shm_unmap(base as u64) < 0
    {
        print("vfsd: cannot unmap a session window\n");
        exit(2);
    }
    link.mapped = false;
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
    // the sessions of a badge about to be unbound, and of the sessions it delegated, are released
    // here too (their reply endpoints, their windows)
    let mut ending = alloc::vec::Vec::new();
    if let Request::Unbind { badge } = req {
        ending.extend(server.slot(badge));
        for child in server.delegates_of(badge) {
            ending.extend(server.slot(child));
        }
    }
    let reply = server.control_with(&CONTROL_POLICY, req);
    if reply.status == OK {
        for slot in ending {
            release_link(&mut links[slot]);
        }
    }
    if !send_reply(*ctl_reply, &reply) {
        print("vfsd: control client unresponsive\n");
        cap_close(*ctl_reply as u64);
        *ctl_reply = -1;
    }
}
