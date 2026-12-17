//! A single 64x64 render target for the four quadrants of a mesh.
//! The miniport can also use its first quadrant for the 32x32 boot tests.
use super::{Backing, Error, PAGE, Plan, WORDS, engine};

pub const PAGES: usize = 16;
pub type Canvas = Backing<{ 4 * WORDS }>;
pub(in crate::graphics) type CanvasPlan = Plan<PAGES>;

const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    assert!(align_of::<Canvas>() == 4096);
    assert!(size_of::<Canvas>() == PAGES * PAGE as usize);
    assert!(offset_of!(Canvas, color) == super::OUTPUT_OFFSET);
    assert!(offset_of!(Canvas, color_guard) == 8 * 4096);
    assert!(offset_of!(Canvas, depth) == 9 * 4096);
    assert!(offset_of!(Canvas, depth_guard) == 13 * 4096);
    assert!(offset_of!(Canvas, sync) == 14 * 4096);
    assert!(offset_of!(Canvas, sync_guard) == 15 * 4096);
};

impl CanvasPlan {
    pub(in crate::graphics) fn shadow(first: u64) -> Result<Self, Error> {
        // Separate five-page holes with page-aligned starts. Never assume
        // that all sixteen consecutive physical pages fit one virtual gap.
        Self::layout(
            first,
            [
                0x1000_2000,
                0x1840_0000,
                0x1080_1000,
                0x1fff_9000,
                0x1400_0000,
            ],
        )
    }
}

pub fn rehearse_canvas(memory: &mut Canvas, first: u64) -> Result<(), Error> {
    let faces = [
        [1, 8, 509, 9, 9, 510, 0x1234, 0x156],
        [511, 504, 3, 503, 503, 2, 0x3456, 0x078],
    ];
    let mut session = engine::CanvasSession::new(memory, first)?;
    session.submit(&faces)?;
    session.submit(&faces[1..])?;
    Ok(())
}
