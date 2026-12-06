//! Widget toolkit for Ferrite OS GUI clients: row/column layout, focus order, hit-testing, a
//! single-line text input model and a small set of widgets driven by `wm` window-protocol events and
//! drawn through `gfx`. Pure logic, tested on the host.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod focus;
pub mod hit;
pub mod layout;
pub mod text;
pub mod ui;

pub use focus::FocusRing;
pub use text::TextInput;
pub use ui::{Kind, Ui, UiEvent, Widget};
