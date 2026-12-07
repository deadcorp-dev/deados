//! Scheduling and thread transitions own execution state, separate from process
//! image/security ownership and the architecture's saved-register format.
mod scheduler;
pub use scheduler::{Dispatch, Error, Reaped, Scheduler, ThreadId, ThreadState};
