//! Graphics resource and presentation policy. Privileged miniport access
//! stays in the kernel binary.
pub mod adapter;
pub mod compositor;
pub mod device;
pub mod frame;
pub mod intel_3d;
pub mod intel_blt;
pub mod intel_frame;
pub mod memory;
pub mod present;
pub mod render;
pub mod scheduler;
pub mod surface;
pub mod tile;
pub mod virtio;

#[cfg(test)]
mod tests;
