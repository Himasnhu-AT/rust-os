//! The logic of the desktop's small applications: calculator, text editor, file manager and
//! settings. Pure state machines with no drawing and no system calls: the desktop (`deskui`) feeds
//! them keys and file-service replies and paints what they hold, so everything here is tested on
//! the host. File access goes through `deskproto` requests that the desktop sends to the session
//! daemon, one outstanding request per application.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod calc;
pub mod editor;
pub mod files;
pub mod settings;
pub mod xfer;
