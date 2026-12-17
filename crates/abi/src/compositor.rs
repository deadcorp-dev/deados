//! Private session compositor service. All buffer lengths are in u32 words.
//! WAIT sleeps until damage is pending. ACQUIRE returns the input word count
//! or zero for no visible damage. A count above the supplied capacity is
//! a sizing reply only. No bytes or fence are published, and damage stays
//! pending for another ACQUIRE. PRESENT returns the retired fence on success,
//! zero for a discarded frame. All operations reserve u64::MAX for failure.
pub const WAIT: u64 = 1;
pub const ACQUIRE: u64 = 2;
pub const PRESENT: u64 = 3;

// Snapshot stream: fence low/high, damage count, then for each damage box
// [x, y, width, height, layer count]. Each layer has the same five words
// with window ID last, followed by its tightly packed BGRX pixels. Each
// (window ID, fence) publication retires with the whole frame. The return
// buffer consists solely of packed damage pixels in the original order.
pub const MAX_DAMAGE: usize = 16;
pub const HEADER: usize = 3;
pub const BOX_WORDS: usize = 5;
pub const ARENA_BYTES: usize = 24 * 1024 * 1024;
pub const INPUT_WORDS: usize =
    HEADER + MAX_DAMAGE * (1 + crate::WINDOW_CAPACITY) * BOX_WORDS + ARENA_BYTES / 4;
pub const OUTPUT_WORDS: usize = 1920 * 1200;
