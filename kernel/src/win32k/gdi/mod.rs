//! Pixel surfaces and clipped drawing, independent of the display transport.
pub(super) mod font;
mod surface;
mod text;
pub use surface::{Clipped, Error, Pixels, Rect, Surface, fill_rect};
pub use text::Font;
