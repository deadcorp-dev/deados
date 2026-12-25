//! Scheduling and thread transitions own execution state, separate from process
//! image/security ownership and the architecture's saved-register format.
mod lock;
mod scheduler;
pub mod dispatcher;
pub use lock::OwnerLock;
pub use scheduler::{Dispatch, Error, Reaped, Scheduler, ThreadId, ThreadState};
