//! Explicit-input normalized process parameters derived from licensed Wine.
#![no_std]
#![forbid(unsafe_code)]
#[cfg(test)]
extern crate std;
mod wine;
pub use wine::{Error, Input, Plan, HEADER_SIZE};
pub mod association;
pub mod command;
pub mod crt;
pub mod environment;
