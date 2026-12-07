//! Object incarnation, reference lifetime, and per-process handle ownership.
mod handles;
mod store;
pub use handles::{Handle, HandleFlags, HandleTable, Secured};
pub use store::{Error, ObjectStore, Reference, Statistics};
