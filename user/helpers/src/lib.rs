//! Optional Rust helpers; callers choose their own allocator and startup policy.
#![no_std]
extern crate alloc;

pub use deados_bindings::*;
pub use deados_branding::program;
pub mod command;
pub mod comdlg32;
pub mod dialog;
pub mod files;
pub mod gui;
pub mod runtime;
pub mod shell32;
pub mod text;
