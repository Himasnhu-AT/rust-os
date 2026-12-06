//! Capabilities and synchronous message passing.
//!
//! A process can only touch kernel objects through handles in its own capability table. Handles are
//! small integers handed out by the kernel; rights can only be reduced when a capability is copied
//! (derived, passed in a message or given to a child at spawn).
use crate::mm::uspace::Shm;
use crate::sched;
use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use spin::Mutex;

pub const R_SEND: u8 = 1;
pub const R_RECV: u8 = 2;
pub const R_GRANT: u8 = 4;
pub const R_MAP: u8 = 8;
pub const R_WRITE: u8 = 16;

pub const MAX_MSG: usize = 256;
const MAX_CAPS: usize = 64;

#[derive(Default)]
pub struct Endpoint {
    senders: VecDeque<(u32, Vec<u8>, Option<Cap>)>,
    receivers: VecDeque<u32>,
}

#[derive(Clone)]
pub enum Obj {
    Endpoint(Arc<Mutex<Endpoint>>),
    Shm(Arc<Shm>),
}

#[derive(Clone)]
pub struct Cap {
    pub obj: Obj,
    pub rights: u8,
}

impl Cap {
    pub fn new_endpoint() -> Cap {
        Cap {
            obj: Obj::Endpoint(Arc::new(Mutex::new(Endpoint::default()))),
            rights: R_SEND | R_RECV | R_GRANT,
        }
    }
    /// A copy with at most the given rights (never more than this capability has).
    pub fn derive(&self, mask: u8) -> Cap {
        Cap {
            obj: self.obj.clone(),
            rights: self.rights & mask,
        }
    }
}

#[derive(Default)]
pub struct CapTable {
    slots: Vec<Option<Cap>>,
}

impl CapTable {
    pub fn insert(&mut self, cap: Cap) -> Option<usize> {
        if let Some(i) = self.slots.iter().position(|s| s.is_none()) {
            self.slots[i] = Some(cap);
            return Some(i);
        }
        if self.slots.len() >= MAX_CAPS {
            return None;
        }
        self.slots.push(Some(cap));
        Some(self.slots.len() - 1)
    }
    pub fn get(&self, h: u64) -> Option<&Cap> {
        self.slots.get(usize::try_from(h).ok()?)?.as_ref()
    }
    pub fn remove(&mut self, h: u64) -> bool {
        match self.slots.get_mut(usize::try_from(h).unwrap_or(usize::MAX)) {
            Some(s) if s.is_some() => {
                *s = None;
                true
            }
            _ => false,
        }
    }
}

/// Blocks until a receiver has taken the message (rendezvous).
pub fn send(ep: &Arc<Mutex<Endpoint>>, me: u32, data: Vec<u8>, cap: Option<Cap>) {
    let mut data = data;
    let mut cap = cap;
    loop {
        let mut e = ep.lock();
        match e.receivers.pop_front() {
            Some(r) => {
                drop(e);
                match sched::deliver(r, data, cap) {
                    Ok(()) => return,
                    Err((d, c)) => {
                        // receiver died while waiting: try the next one
                        data = d;
                        cap = c;
                    }
                }
            }
            None => {
                e.senders.push_back((me, data, cap));
                drop(e);
                sched::block();
                return;
            }
        }
    }
}

/// Blocks until a message arrives.
pub fn recv(ep: &Arc<Mutex<Endpoint>>, me: u32) -> (Vec<u8>, Option<Cap>) {
    loop {
        let mut e = ep.lock();
        if let Some((sid, data, cap)) = e.senders.pop_front() {
            drop(e);
            sched::wake(sid);
            return (data, cap);
        }
        e.receivers.push_back(me);
        drop(e);
        sched::block();
        if let Some(m) = sched::take_mailbox() {
            return m;
        }
    }
}
