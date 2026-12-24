//! NT/Win32 ABI declarations. No allocator, panic handler or startup policy.
//!
//! The raw-dylib declarations produce ordinary PE imports. Implementations
//! live in the separately loaded runtime providers.
#![no_std]

pub mod advapi32;
pub mod audio;
pub mod bcrypt;
pub mod crypt32;
pub mod cfgmgr32;
pub mod comctl32;
pub mod comdlg32;
pub mod display;
#[cfg(target_arch = "x86")]
pub mod d3d8;
pub mod d3d9;
pub mod d3d12;
pub mod ddraw;
pub mod d3dkmt;
pub mod exception;
pub mod gdi32;
pub mod iphlpapi;
pub mod kernel32;
pub mod ntdll;
pub mod opengl32;
pub mod ole32;
pub mod oleaut32;
pub mod rpcrt4;
pub mod shell32;
pub mod types;
pub use exception::{Context, ExceptionFilter, ExceptionPointers, ExceptionRecord};
#[cfg(target_arch = "x86_64")]
pub use exception::{
    DispatcherContext, ExceptionRoutine, JumpBuffer, NonvolatileContextPointers, RuntimeFunction,
    ScopeRecord,
};
#[cfg(target_arch = "x86")]
pub use exception::{ExceptionRegistration, FloatingSaveArea};
pub mod user32;
pub mod ws2_32;

pub use gdi32::*;
pub use kernel32::*;
pub use ntdll::*;
pub use types::*;
pub use user32::*;
