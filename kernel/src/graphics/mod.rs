//! Graphics resource and presentation policy. Privileged miniport access
//! stays in the kernel binary.
pub mod adapter;
pub mod compositor;
pub mod device;
pub mod memory;
pub mod present;
pub mod render;
pub mod scheduler;
pub mod surface;

#[cfg(test)]
mod tests;
