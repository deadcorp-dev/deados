//! Kernel state owners. Hardware entry and privileged operations stay in the binary.
#![no_std]
#![forbid(unsafe_code)]
#[path = "drivers/library.rs"]
pub mod drivers;
pub mod executive;
pub mod graphics;
pub mod io;
pub mod memory;
pub mod net;
pub mod objects;
pub mod power;
pub mod process;
pub mod registry;
pub mod security;
pub mod win32k;
