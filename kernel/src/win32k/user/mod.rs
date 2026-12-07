//! USER owns cursor and input presentation state; device bytes stay in drivers.
mod cursor;
pub mod frame;
pub use cursor::{Cursor, Error, Shape};
pub mod clipboard;
