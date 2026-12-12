//! NT 10 version reporting rules shared by the Win32 provider: condition
//! masks, version comparison and application manifest compatibility.
#![no_std]
#![forbid(unsafe_code)]
#[cfg(test)]
extern crate alloc;

pub mod manifest;
pub mod rules;
