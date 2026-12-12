//! Character types reported by `GetStringTypeW`.
//!
//! Contract: Microsoft `GetStringTypeW` documentation. The values follow
//! black-box results from Windows 11 24H2 build 26100 for PE32 under WOW64
//! and PE32+. Windows classifies each UTF-16 unit on its own: a surrogate
//! pair reports the two surrogate classes, not the supplementary character.

mod tables;
#[cfg(test)]
mod tests;

use tables::{BLOCKS, CLASSES, INDEX};

pub const CT_CTYPE1: u32 = 0x1;
pub const CT_CTYPE2: u32 = 0x2;
pub const CT_CTYPE3: u32 = 0x4;

pub const C3_NONSPACING: u16 = 0x1;
pub const C3_ALPHA: u16 = 0x8000;

/// One of the character type sets a caller can request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ctype1,
    Ctype2,
    Ctype3,
}

impl Kind {
    /// The set named by `dwInfoType`; Windows accepts exactly one flag.
    pub fn from_info_type(info_type: u32) -> Option<Self> {
        match info_type {
            CT_CTYPE1 => Some(Self::Ctype1),
            CT_CTYPE2 => Some(Self::Ctype2),
            CT_CTYPE3 => Some(Self::Ctype3),
            _ => None,
        }
    }
}

fn class(unit: u16) -> &'static [u16; 3] {
    let block = INDEX[usize::from(unit >> 6)];
    &CLASSES[usize::from(BLOCKS[usize::from(block)][usize::from(unit & 0x3f)])]
}

pub fn string_type(kind: Kind, unit: u16) -> u16 {
    class(unit)[kind as usize]
}

/// A mark for `WC_COMPOSITECHECK`: nonspacing and not alphabetic.
pub fn is_composable_mark(unit: u16) -> bool {
    let ctype3 = string_type(Kind::Ctype3, unit);
    ctype3 & C3_NONSPACING != 0 && ctype3 & C3_ALPHA == 0
}
