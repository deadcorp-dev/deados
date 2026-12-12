//! The digest is an FNV-1a hash of the `CT_CTYPE1`, `CT_CTYPE2` and
//! `CT_CTYPE3` values for every unit, recorded from Windows 11 24H2 build
//! 26100 (AMD64).

use super::*;

const ALL_TYPES: u64 = 0x71685b3b56da8bb1;

#[test]
fn every_unit_matches_windows() {
    let mut hash: u64 = 0xcbf29ce484222325;
    for kind in [Kind::Ctype1, Kind::Ctype2, Kind::Ctype3] {
        for unit in 0..=u16::MAX {
            for byte in string_type(kind, unit).to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
        }
    }
    assert_eq!(hash, ALL_TYPES);
}

#[test]
fn info_types() {
    assert_eq!(Kind::from_info_type(1), Some(Kind::Ctype1));
    assert_eq!(Kind::from_info_type(2), Some(Kind::Ctype2));
    assert_eq!(Kind::from_info_type(4), Some(Kind::Ctype3));
    for info_type in [0, 3, 5, 6, 7, 8, 0x10, 0x100, 0x8000_0000] {
        assert_eq!(Kind::from_info_type(info_type), None);
    }
}

#[test]
fn sample_classes() {
    // 'A', 'b', '1', NUL, and the surrogate halves.
    let samples = [
        (0x41, [0x381, 1, 0x8040]),
        (0x62, [0x382, 1, 0x8040]),
        (0x31, [0x284, 3, 0x40]),
        (0x00, [0x220, 0, 0]),
        (0xd800, [0x200, 1, 0x800]),
        (0xdc00, [0x200, 1, 0x1000]),
    ];
    for (unit, expected) in samples {
        let actual = [Kind::Ctype1, Kind::Ctype2, Kind::Ctype3].map(|kind| string_type(kind, unit));
        assert_eq!(actual, expected, "{unit:#x}");
    }
    assert!(is_composable_mark(0x301));
    assert!(!is_composable_mark(0xe9));
    assert!(!is_composable_mark(0x41));
}
