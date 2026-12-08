//! NT/Win32 ABI declarations. No allocator, panic handler or startup policy.
//!
//! The raw-dylib declarations produce ordinary PE imports. Implementations
//! live in the separately loaded runtime providers.
#![no_std]

pub mod cfgmgr32;
pub mod comctl32;
pub mod comdlg32;
pub mod display;
pub mod exception;
pub mod gdi32;
pub mod iphlpapi;
pub mod kernel32;
pub mod ntdll;
pub mod shell32;
pub mod types;
pub use exception::{
    Context, DispatcherContext, ExceptionFilter, ExceptionPointers, ExceptionRecord,
    ExceptionRoutine, NonvolatileContextPointers, RuntimeFunction, ScopeRecord,
};
pub mod user32;

pub use gdi32::*;
pub use kernel32::*;
pub use ntdll::*;
pub use types::*;
pub use user32::*;
