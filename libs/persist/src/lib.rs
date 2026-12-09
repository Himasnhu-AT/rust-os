//! Persistence of the file service's tree on an ffs volume.
//!
//! The file service keeps its tree in a [vfs::Vfs] (owners, modes, links and symlinks included,
//! which ffs does not model). This crate saves that tree as one strictly encoded, versioned,
//! checksummed snapshot file inside an ffs volume ([snap]) and decides, explicitly, what to do with
//! the disk it is given ([Store::open]): a disk that is entirely zero is formatted, a disk with a
//! valid filesystem is mounted (the journal is replayed by ffs, then the offline checker must find
//! nothing wrong), and anything else is an error. A disk that fails verification is never
//! reformatted: that would destroy what might still be recovered.
//!
//! Each [Store::commit] replaces the snapshot with `ffs::Fs::write_file`, which is crash-atomic: after
//! a power cut the snapshot is entirely the old one or entirely the new one. The cost of a commit is
//! the size of the whole tree, not of the change; the in-memory tree stays the authority.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod snap;
mod store;

pub use store::{CommitError, OpenError, Opened, Origin, Probe, SNAPSHOT_PATH, Store, probe};
