//! The file service's request handler: per-client sessions (identified by the badge of the capability
//! a request arrived through), handle tables, and data transfer through a shared buffer.
//!
//! Everything here is pure logic over [vfs::Vfs]; the user-space `vfsd` program only receives
//! messages, maps shared memory and calls [Server::handle].
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
// Internally an error is just the Reply to send back (a fixed-size inline wire struct); it never
// leaves this crate as an error value, so boxing it would only add an allocation per failure.
#![allow(clippy::result_large_err)]

extern crate alloc;
use alloc::vec;
use fsproto::wire::*;
use perm::{Access, Cred};
use vfs::{Errno, Ino, Kind, Vfs};

pub const MAX_SESSIONS: usize = 16;
pub const MAX_HANDLES: usize = 16;
/// Badges that can be bound to a user at once.
pub const MAX_BINDINGS: usize = 32;
/// Delegated badges start here, far above any badge a login or service hands out by hand.
pub const DELEGATE_BASE: u64 = 1 << 48;

const _: () = assert!(MAX_GROUPS == perm::MAX_GROUPS);

/// The shared-memory buffer of a session. Implemented with volatile copies in the server program,
/// because the client can write to it while the server reads (a plain slice would be a data race).
pub trait Buf {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn copy_out(&self, off: usize, dst: &mut [u8]);
    fn copy_in(&mut self, off: usize, src: &[u8]);
}

impl Buf for vec::Vec<u8> {
    fn len(&self) -> usize {
        self.as_slice().len()
    }
    fn copy_out(&self, off: usize, dst: &mut [u8]) {
        dst.copy_from_slice(&self[off..off + dst.len()]);
    }
    fn copy_in(&mut self, off: usize, src: &[u8]) {
        self[off..off + src.len()].copy_from_slice(src);
    }
}

#[derive(Clone, Copy)]
struct Handle {
    ino: Ino,
    flags: u32,
}

struct Session {
    badge: u64,
    /// Fixed for the life of the session: requests cannot change who the session acts as.
    cred: Cred,
    handles: [Option<Handle>; MAX_HANDLES],
}

pub struct Server {
    vfs: Vfs,
    sessions: [Option<Session>; MAX_SESSIONS],
    /// Slots that can never hold a session again (see [Server::retire_slot]).
    retired: [bool; MAX_SESSIONS],
    /// Who each badge acts as, set over the control channel by the login authority.
    bindings: [Option<(u64, Cred)>; MAX_BINDINGS],
    /// (delegated badge, the badge that delegated it)
    delegated: alloc::vec::Vec<(u64, u64)>,
    next_delegate: u64,
}

fn status(e: Errno) -> i32 {
    match e {
        Errno::NoEnt => ENOENT,
        Errno::Exist => EEXIST,
        Errno::NotDir => ENOTDIR,
        Errno::IsDir => EISDIR,
        Errno::NotEmpty => ENOTEMPTY,
        Errno::Inval => EINVAL,
        Errno::Perm => EPERM,
        Errno::Access => EACCES,
        Errno::Loop => ELOOP,
        Errno::NameTooLong => ENAMETOOLONG,
        Errno::NoSpace => ENOSPC,
    }
}

fn fail(e: Errno) -> Reply {
    Reply::err(status(e))
}

/// Paths must be absolute: the server has no working directory (clients keep their own).
fn abs(path: &str) -> Result<&str, Reply> {
    if path.starts_with('/') {
        Ok(path)
    } else {
        Err(Reply::err(EINVAL))
    }
}

impl Server {
    /// capacity: byte limit of the in-memory filesystem.
    pub fn new(capacity: usize) -> Server {
        let mut vfs = Vfs::new();
        vfs.capacity = capacity;
        Server {
            vfs,
            sessions: [const { None }; MAX_SESSIONS],
            retired: [false; MAX_SESSIONS],
            bindings: [const { None }; MAX_BINDINGS],
            delegated: alloc::vec::Vec::new(),
            next_delegate: DELEGATE_BASE,
        }
    }

    pub fn vfs(&self) -> &Vfs {
        &self.vfs
    }

    /// Direct access to the filesystem for trusted setup (creating /etc, setting owners and modes
    /// before clients attach). Never reachable from a request.
    pub fn vfs_mut(&mut self) -> &mut Vfs {
        &mut self.vfs
    }

    pub fn cred(&self, slot: usize) -> Option<&Cred> {
        self.sessions.get(slot)?.as_ref().map(|s| &s.cred)
    }

    /// Slot of the session for this badge, creating it (acting as cred) if there is room. The
    /// credentials come from whoever authenticated the badge's holder (never from the request).
    /// An existing session keeps the credentials it was created with: a different cred for a known
    /// badge is refused rather than silently ignored or applied. Badge 0 (an unbadged capability)
    /// is refused: it cannot be told apart from other clients.
    pub fn open_session(&mut self, badge: u64, cred: Cred) -> Result<usize, i32> {
        if badge == 0 {
            return Err(EPERM);
        }
        if let Some(i) = self.slot(badge) {
            return if self.sessions[i].as_ref().is_some_and(|s| s.cred == cred) {
                Ok(i)
            } else {
                Err(EPERM)
            };
        }
        let i = (0..MAX_SESSIONS)
            .find(|&i| self.sessions[i].is_none() && !self.retired[i])
            .ok_or(EMFILE)?;
        self.sessions[i] = Some(Session {
            badge,
            cred,
            handles: [None; MAX_HANDLES],
        });
        Ok(i)
    }

    /// Makes a free slot unusable for new sessions. The server program calls this for a slot whose
    /// shared-memory window cannot be mapped again (there is no unmap yet), so the next client is
    /// never given a slot it cannot attach to. A slot with a live session cannot be retired.
    pub fn retire_slot(&mut self, slot: usize) -> Result<(), i32> {
        match self.sessions.get(slot) {
            Some(None) => {
                self.retired[slot] = true;
                Ok(())
            }
            Some(Some(_)) => Err(EBUSY),
            None => Err(EINVAL),
        }
    }

    /// Sessions that can still be created.
    pub fn free_slots(&self) -> usize {
        (0..MAX_SESSIONS)
            .filter(|&i| self.sessions[i].is_none() && !self.retired[i])
            .count()
    }

    /// Binds a badge to the credentials its holder acts with. Binding the same badge again with the
    /// same credentials is a no-op; different credentials are refused (unbind first), so a bound
    /// identity is never changed silently under a running session.
    pub fn bind(&mut self, badge: u64, cred: Cred) -> Result<(), i32> {
        if badge == 0 {
            return Err(EINVAL);
        }
        if let Some((_, c)) = self.bindings.iter().flatten().find(|(b, _)| *b == badge) {
            return if *c == cred { Ok(()) } else { Err(EEXIST) };
        }
        let free = self
            .bindings
            .iter_mut()
            .find(|b| b.is_none())
            .ok_or(EMFILE)?;
        *free = Some((badge, cred));
        Ok(())
    }

    /// Forgets a binding and ends the badge's session (if it had one). An unbound badge is ENOENT.
    pub fn unbind(&mut self, badge: u64) -> Result<(), i32> {
        let b = self
            .bindings
            .iter_mut()
            .find(|b| b.as_ref().is_some_and(|(x, _)| *x == badge))
            .ok_or(ENOENT)?;
        *b = None;
        self.close_session(badge);
        // what this badge delegated ends with it; a delegate that is unbound leaves the table
        for child in self.delegates_of(badge) {
            let _ = self.unbind(child);
        }
        self.delegated.retain(|(c, p)| *c != badge && *p != badge);
        Ok(())
    }

    /// Badges delegated by `parent` that are still bound.
    pub fn delegates_of(&self, parent: u64) -> alloc::vec::Vec<u64> {
        self.delegated
            .iter()
            .filter(|(_, p)| *p == parent)
            .map(|(c, _)| *c)
            .collect()
    }

    /// Mints a badge for a new session that acts as the user of `parent`'s session. Refused (EPERM)
    /// for a delegate (no chains), for an unbound badge (EACCES), and (EMFILE) when no session slot
    /// or binding would be left for it: slots promised to delegates that have not attached yet
    /// count as taken, so the failure is reported to the delegator and not to the child.
    pub fn delegate(&mut self, parent: u64) -> Result<u64, i32> {
        if self.delegated.iter().any(|(c, _)| *c == parent) {
            return Err(EPERM);
        }
        let cred = *self.bound(parent).ok_or(EACCES)?;
        let pending = self
            .delegated
            .iter()
            .filter(|(c, _)| self.slot(*c).is_none())
            .count();
        if self.free_slots() <= pending {
            return Err(EMFILE);
        }
        // a badge that is not in use (the counter wraps only after 2^48 delegations)
        let mut badge = self.next_delegate;
        while self.bound(badge).is_some() {
            badge = badge.wrapping_add(1).max(DELEGATE_BASE);
        }
        self.bind(badge, cred)?;
        self.next_delegate = badge.wrapping_add(1).max(DELEGATE_BASE);
        self.delegated.push((badge, parent));
        Ok(badge)
    }

    /// Ends a delegated session. Only the badge that delegated it may (EPERM); a badge that is not
    /// a delegate, or was already revoked, is ENOENT.
    pub fn revoke(&mut self, caller: u64, child: u64) -> Result<(), i32> {
        let (_, parent) = *self
            .delegated
            .iter()
            .find(|(c, _)| *c == child)
            .ok_or(ENOENT)?;
        if parent != caller {
            return Err(EPERM);
        }
        self.unbind(child)
    }

    pub fn bound(&self, badge: u64) -> Option<&Cred> {
        self.bindings
            .iter()
            .flatten()
            .find(|(b, _)| *b == badge)
            .map(|(_, c)| c)
    }

    /// The session for a badge that has been bound to a user (EACCES if it has not).
    pub fn session_for(&mut self, badge: u64) -> Result<usize, i32> {
        let cred = *self.bound(badge).ok_or(EACCES)?;
        self.open_session(badge, cred)
    }

    /// Executes a request that arrived on the control channel. Only Bind and Unbind are control
    /// requests; everything else is refused with EPERM, and Bind/Unbind are refused on a session.
    pub fn control(&mut self, req: Request<'_>) -> Reply {
        let r = match req {
            Request::Bind {
                badge,
                uid,
                gid,
                groups,
                ngroups,
            } => {
                // u32::MAX is not an id (it means "unchanged" in Chown)
                if uid == NO_ID || gid == NO_ID || groups[..ngroups as usize].contains(&NO_ID) {
                    return Reply::err(EINVAL);
                }
                Cred::new(uid, gid, &groups[..ngroups as usize])
                    .map_err(|_| EINVAL)
                    .and_then(|c| self.bind(badge, c))
            }
            Request::Unbind { badge } => self.unbind(badge),
            _ => Err(EPERM),
        };
        match r {
            Ok(()) => Reply::new(OK, 0, 0),
            Err(e) => Reply::err(e),
        }
    }

    pub fn slot(&self, badge: u64) -> Option<usize> {
        self.sessions
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.badge == badge))
    }

    /// Ends a session: all its handles are closed (unlinked files they kept alive are freed).
    pub fn close_session(&mut self, badge: u64) {
        if let Some(i) = self.slot(badge)
            && let Some(s) = self.sessions[i].take()
        {
            for h in s.handles.into_iter().flatten() {
                self.vfs.unpin(h.ino);
            }
        }
    }

    fn cred_of(&self, slot: usize) -> Result<Cred, Reply> {
        self.cred(slot).copied().ok_or(Reply::err(EPROTO))
    }

    /// The parent directory of path and the final name, requiring write and search permission on
    /// that parent (what adding or removing a directory entry needs).
    fn parent_for_change(
        &self,
        cred: &Cred,
        path: &str,
    ) -> Result<(Ino, alloc::string::String), Reply> {
        let (parent, name) = self.vfs.split_parent_as(cred, "/", path).map_err(fail)?;
        self.vfs
            .check_access(cred, parent, Access::WX)
            .map_err(fail)?;
        Ok((parent, name))
    }

    /// parent_for_change for a path about to be removed or replaced. "/", "." and ".." forms have
    /// no parent entry to check permissions on (EEXIST / EINVAL); when they name a protected
    /// system path the answer is the protection's EPERM, not those. Everything else keeps its
    /// permission error, and the Vfs itself refuses protected entries afterwards.
    fn parent_for_removal(
        &self,
        cred: &Cred,
        path: &str,
    ) -> Result<(Ino, alloc::string::String), Reply> {
        match self.parent_for_change(cred, path) {
            Err(r) if r.status == EEXIST || r.status == EINVAL => {
                self.vfs.check_removable("/", path).map_err(fail)?;
                Err(r)
            }
            other => other,
        }
    }

    fn handle_of(&self, slot: usize, h: u32, need: u32) -> Result<Handle, Reply> {
        let s = self.sessions[slot].as_ref().ok_or(Reply::err(EPROTO))?;
        let h = s
            .handles
            .get(h as usize)
            .copied()
            .flatten()
            .ok_or(Reply::err(EBADF))?;
        if h.flags & need != need {
            return Err(Reply::err(EBADF)); // opened without the access this call needs
        }
        Ok(h)
    }

    /// Executes one request for the session at slot. Attach requests are not handled here (they
    /// carry capabilities, which only the server program can accept).
    pub fn handle(&mut self, slot: usize, req: Request<'_>, buf: &mut dyn Buf) -> Reply {
        match self.exec(slot, req, buf) {
            Ok(r) | Err(r) => r,
        }
    }

    fn exec(&mut self, slot: usize, req: Request<'_>, buf: &mut dyn Buf) -> Result<Reply, Reply> {
        if self.sessions.get(slot).is_none_or(|s| s.is_none()) {
            return Err(Reply::err(EPROTO));
        }
        match req {
            Request::AttachReply | Request::AttachShm { .. } => Err(Reply::err(EPROTO)),
            Request::Bind { .. } | Request::Unbind { .. } => Err(Reply::err(EPERM)),
            // these carry a capability or end a session's link; only the server program does them
            Request::Delegate | Request::Revoke { .. } => Err(Reply::err(EPROTO)),
            Request::Whoami => {
                let cred = self.cred_of(slot)?;
                Ok(Reply::new(OK, cred.uid() as u64, cred.gid() as u64))
            }
            Request::Owner { path } => {
                let cred = self.cred_of(slot)?;
                let ino = self
                    .vfs
                    .resolve_as(&cred, "/", abs(path)?, true)
                    .map_err(fail)?;
                let st = self.vfs.stat_ino(ino).map_err(fail)?;
                Ok(Reply::new(OK, st.uid as u64, st.gid as u64))
            }
            Request::Chmod { path, mode } => {
                let cred = self.cred_of(slot)?;
                let ino = self
                    .vfs
                    .resolve_as(&cred, "/", abs(path)?, true)
                    .map_err(fail)?;
                self.vfs.chmod_as(&cred, ino, mode).map_err(fail)?;
                Ok(Reply::new(OK, 0, 0))
            }
            Request::Chown { path, uid, gid } => {
                let cred = self.cred_of(slot)?;
                let ino = self
                    .vfs
                    .resolve_as(&cred, "/", abs(path)?, true)
                    .map_err(fail)?;
                let keep = |v: u32| (v != NO_ID).then_some(v);
                self.vfs
                    .chown_as(&cred, ino, keep(uid), keep(gid))
                    .map_err(fail)?;
                Ok(Reply::new(OK, 0, 0))
            }
            Request::Open { flags, path } => self.open(slot, flags, abs(path)?),
            Request::Close { handle } => {
                let h = self.handle_of(slot, handle, 0)?;
                if let Some(s) = self.sessions[slot].as_mut() {
                    s.handles[handle as usize] = None;
                }
                self.vfs.unpin(h.ino);
                Ok(Reply::new(OK, 0, 0))
            }
            Request::Read {
                handle,
                offset,
                len,
            } => {
                let h = self.handle_of(slot, handle, O_READ)?;
                let len = len as usize;
                if len > buf.len() {
                    return Err(Reply::err(EINVAL));
                }
                let off = usize::try_from(offset).map_err(|_| Reply::err(EINVAL))?;
                let mut tmp = vec![0u8; len];
                let n = self.vfs.read_at(h.ino, off, &mut tmp).map_err(fail)?;
                buf.copy_in(0, &tmp[..n]);
                Ok(Reply::new(OK, n as u64, 0))
            }
            Request::Write {
                handle,
                offset,
                len,
            } => {
                let h = self.handle_of(slot, handle, O_WRITE)?;
                let len = len as usize;
                if len > buf.len() {
                    return Err(Reply::err(EINVAL));
                }
                let mut tmp = vec![0u8; len];
                buf.copy_out(0, &mut tmp);
                let off = if h.flags & O_APPEND != 0 {
                    self.vfs.stat_ino(h.ino).map_err(fail)?.size
                } else {
                    usize::try_from(offset).map_err(|_| Reply::err(EINVAL))?
                };
                let n = self.vfs.write_at(h.ino, off, &tmp).map_err(fail)?;
                Ok(Reply::new(OK, n as u64, 0))
            }
            Request::Truncate { handle, len } => {
                let h = self.handle_of(slot, handle, O_WRITE)?;
                let len = usize::try_from(len).map_err(|_| Reply::err(EINVAL))?;
                self.vfs.set_len(h.ino, len).map_err(fail)?;
                Ok(Reply::new(OK, 0, 0))
            }
            Request::Fstat { handle } => {
                let h = self.handle_of(slot, handle, 0)?;
                Ok(self.stat_reply(h.ino)?)
            }
            Request::Stat { path } => {
                let cred = self.cred_of(slot)?;
                let ino = self
                    .vfs
                    .resolve_as(&cred, "/", abs(path)?, true)
                    .map_err(fail)?;
                Ok(self.stat_reply(ino)?)
            }
            Request::Mkdir { path } => {
                let cred = self.cred_of(slot)?;
                self.parent_for_change(&cred, abs(path)?)?;
                let ino = self.vfs.mkdir("/", abs(path)?, 0o755).map_err(fail)?;
                self.vfs
                    .set_owner(ino, cred.uid(), cred.gid())
                    .map_err(fail)?;
                Ok(Reply::new(OK, 0, 0))
            }
            Request::Unlink { path } => {
                let cred = self.cred_of(slot)?;
                self.parent_for_removal(&cred, abs(path)?)?;
                self.vfs.unlink("/", abs(path)?).map_err(fail)?;
                Ok(Reply::new(OK, 0, 0))
            }
            Request::Rmdir { path } => {
                let cred = self.cred_of(slot)?;
                self.parent_for_removal(&cred, abs(path)?)?;
                self.vfs.rmdir("/", abs(path)?).map_err(fail)?;
                Ok(Reply::new(OK, 0, 0))
            }
            Request::Rename { from, to } => {
                let cred = self.cred_of(slot)?;
                let (from_parent, _) = self.parent_for_removal(&cred, abs(from)?)?;
                let (to_parent, _) = self.parent_for_removal(&cred, abs(to)?)?;
                if from_parent != to_parent {
                    // moving a directory to another parent rewrites its ".." entry: needs write on it
                    let src = self
                        .vfs
                        .resolve_as(&cred, "/", abs(from)?, false)
                        .map_err(fail)?;
                    if matches!(self.vfs.node(src).map_err(fail)?.kind, Kind::Dir { .. }) {
                        self.vfs.check_access(&cred, src, Access::W).map_err(fail)?;
                    }
                }
                self.vfs.rename("/", abs(from)?, abs(to)?).map_err(fail)?;
                Ok(Reply::new(OK, 0, 0))
            }
            Request::ReadDir { path, index } => {
                let cred = self.cred_of(slot)?;
                let ino = self
                    .vfs
                    .resolve_as(&cred, "/", abs(path)?, true)
                    .map_err(fail)?;
                self.vfs.check_access(&cred, ino, Access::R).map_err(fail)?;
                let entries = self.vfs.readdir(ino).map_err(fail)?;
                let mut names = entries
                    .iter()
                    .map(|(n, _)| n.as_str())
                    .filter(|n| *n != "." && *n != "..");
                match names.nth(index as usize) {
                    Some(n) => Reply::new(OK, 0, 0)
                        .with_name(n)
                        .map_err(|_| Reply::err(ENAMETOOLONG)),
                    None => Ok(Reply::err(END)),
                }
            }
        }
    }

    fn open(&mut self, slot: usize, flags: u32, path: &str) -> Result<Reply, Reply> {
        if flags & (O_READ | O_WRITE) == 0 || (flags & O_EXCL != 0 && flags & O_CREATE == 0) {
            return Err(Reply::err(EINVAL));
        }
        if flags & O_TRUNC != 0 && flags & O_WRITE == 0 {
            return Err(Reply::err(EINVAL));
        }
        let free = self.sessions[slot]
            .as_ref()
            .and_then(|s| s.handles.iter().position(|h| h.is_none()))
            .ok_or(Reply::err(EMFILE))?;
        let cred = self.cred_of(slot)?;
        let ino = match self.vfs.resolve_as(&cred, "/", path, true) {
            Ok(_) if flags & O_EXCL != 0 => return Err(Reply::err(EEXIST)),
            Ok(i) => i,
            Err(Errno::NoEnt) if flags & O_CREATE != 0 => {
                self.parent_for_change(&cred, path)?;
                let ino = self.vfs.create_file("/", path, 0o644).map_err(fail)?;
                self.vfs
                    .set_owner(ino, cred.uid(), cred.gid())
                    .map_err(fail)?;
                ino
            }
            Err(e) => return Err(fail(e)),
        };
        if matches!(self.vfs.node(ino).map_err(fail)?.kind, Kind::Dir { .. }) {
            return Err(Reply::err(EISDIR));
        }
        // permissions are checked once, here; the handle then carries the granted access
        let mut want = Access::NONE;
        if flags & O_READ != 0 {
            want = want.union(Access::R);
        }
        if flags & O_WRITE != 0 {
            want = want.union(Access::W);
        }
        self.vfs.check_access(&cred, ino, want).map_err(fail)?;
        if flags & O_TRUNC != 0 {
            self.vfs.set_len(ino, 0).map_err(fail)?;
        }
        self.vfs.pin(ino).map_err(fail)?;
        if let Some(s) = self.sessions[slot].as_mut() {
            s.handles[free] = Some(Handle { ino, flags });
        }
        Ok(Reply::new(OK, free as u64, 0))
    }

    fn stat_reply(&self, ino: Ino) -> Result<Reply, Reply> {
        let st = self.vfs.stat_ino(ino).map_err(fail)?;
        Ok(StatInfo {
            size: st.size as u64,
            kind: st.kind as u8,
            mode: st.mode,
            nlink: st.nlink,
        }
        .to_reply())
    }
}
