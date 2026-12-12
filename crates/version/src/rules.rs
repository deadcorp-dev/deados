//! NT 10 version-condition rules without process state.
//!
//! Contract: Microsoft `VerSetConditionMask`, `VerifyVersionInfoW` and
//! `RtlVerifyVersionInfo` documentation. Behavior that the documentation
//! leaves open follows black-box results from Windows 11 24H2 build 26100
//! for PE32 under WOW64 and PE32+.

/// `OSVERSIONINFOEXW` facts that a comparison reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub platform: u32,
    pub service_pack_major: u16,
    pub service_pack_minor: u16,
    pub suite: u16,
    pub product: u8,
}

pub const MINOR_VERSION: u32 = 0x01;
pub const MAJOR_VERSION: u32 = 0x02;
pub const BUILD_NUMBER: u32 = 0x04;
pub const PLATFORM_ID: u32 = 0x08;
pub const SERVICE_PACK_MINOR: u32 = 0x10;
pub const SERVICE_PACK_MAJOR: u32 = 0x20;
pub const SUITE_NAME: u32 = 0x40;
pub const PRODUCT_TYPE: u32 = 0x80;

const EQUAL: u8 = 1;
const GREATER: u8 = 2;
const GREATER_EQUAL: u8 = 3;
const LESS: u8 = 4;
const LESS_EQUAL: u8 = 5;
const AND: u8 = 6;
const OR: u8 = 7;

/// NT 10 `VerSetConditionMask` sets this bit in every nonzero result.
pub const CONDITION_MARKER: u64 = 1 << 63;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Satisfied,
    Mismatch,
    Invalid,
}

/// `VerSetConditionMask`. The condition occupies the three-bit slot of the
/// highest set type bit. A zero type mask yields zero. The two entry points
/// differ for slots beyond bit 63: AMD64 wraps the shift count modulo 64,
/// while the x86 entry discards the condition.
pub fn set_condition(mask: u64, type_mask: u32, condition: u8, x86: bool) -> u64 {
    if type_mask == 0 {
        return 0;
    }
    let shift = 3 * (31 - type_mask.leading_zeros());
    let value = u64::from(condition & 7);
    let slot = if x86 {
        value.checked_shl(shift).unwrap_or(0)
    } else {
        value.wrapping_shl(shift)
    };
    mask | CONDITION_MARKER | slot
}

fn holds(current: i64, requested: i64, condition: u8) -> bool {
    match condition {
        EQUAL => current == requested,
        GREATER => current > requested,
        GREATER_EQUAL => current >= requested,
        LESS => current < requested,
        LESS_EQUAL => current <= requested,
        _ => false,
    }
}

/// Compare `current` with `requested` for the fields in `type_mask`.
///
/// A suite request is validated before the other fields. Product type,
/// platform and build compare independently. Major, minor, service pack major
/// and service pack minor form one ordered version: the first unequal field
/// decides with the first field's condition, and an `EQUAL` condition defers
/// to the next field's own condition. Equal leading fields satisfy the request
/// unless service pack minor is included, which always compares. 32-bit fields
/// compare as signed values.
///
/// Condition masks from NT 10 `VerSetConditionMask` carry
/// [`CONDITION_MARKER`]. A zero mask compares every field with condition zero.
/// Windows reads other unmarked masks in a layout this profile does not
/// reproduce, so they are rejected as invalid.
pub fn verify(current: &Version, requested: &Version, type_mask: u32, conditions: u64) -> Outcome {
    if type_mask == 0 || (conditions != 0 && conditions & CONDITION_MARKER == 0) {
        return Outcome::Invalid;
    }
    let condition = |slot: u32| ((conditions >> (3 * slot)) & 7) as u8;
    let signed = |value: u32| i64::from(value as i32);

    if type_mask & SUITE_NAME != 0 && requested.suite != 0 {
        let present = requested.suite & current.suite;
        match condition(6) {
            AND if present != requested.suite => return Outcome::Mismatch,
            OR if present == 0 => return Outcome::Mismatch,
            AND | OR => {}
            _ => return Outcome::Invalid,
        }
    }
    let independent = [
        (
            PRODUCT_TYPE,
            7,
            i64::from(current.product),
            i64::from(requested.product),
        ),
        (
            PLATFORM_ID,
            3,
            signed(current.platform),
            signed(requested.platform),
        ),
        (
            BUILD_NUMBER,
            2,
            signed(current.build),
            signed(requested.build),
        ),
    ];
    for (bit, slot, have, want) in independent {
        if type_mask & bit != 0 && !holds(have, want, condition(slot)) {
            return Outcome::Mismatch;
        }
    }
    let ordered = [
        (
            MAJOR_VERSION,
            1,
            signed(current.major),
            signed(requested.major),
        ),
        (
            MINOR_VERSION,
            0,
            signed(current.minor),
            signed(requested.minor),
        ),
        (
            SERVICE_PACK_MAJOR,
            5,
            i64::from(current.service_pack_major),
            i64::from(requested.service_pack_major),
        ),
        (
            SERVICE_PACK_MINOR,
            4,
            i64::from(current.service_pack_minor),
            i64::from(requested.service_pack_minor),
        ),
    ];
    let mut governing = None;
    for (bit, slot, have, want) in ordered {
        if type_mask & bit == 0 {
            continue;
        }
        let active = match governing {
            None | Some(EQUAL) => condition(slot),
            Some(previous) => previous,
        };
        governing = Some(active);
        if have != want || bit == SERVICE_PACK_MINOR {
            return if holds(have, want, active) {
                Outcome::Satisfied
            } else {
                Outcome::Mismatch
            };
        }
    }
    Outcome::Satisfied
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: Version = Version {
        major: 10,
        minor: 0,
        build: 26100,
        platform: 2,
        service_pack_major: 0,
        service_pack_minor: 0,
        suite: 0x100,
        product: 1,
    };

    fn request(major: u32, minor: u32, service_pack_major: u16) -> Version {
        Version {
            major,
            minor,
            service_pack_major,
            ..HOST
        }
    }

    fn mask(fields: &[(u32, u8)]) -> u64 {
        fields
            .iter()
            .fold(0, |mask, &(bit, op)| set_condition(mask, bit, op, false))
    }

    #[test]
    fn condition_mask_matches_both_windows_entry_points() {
        // Windows 11 24H2 results for the AMD64 and WOW64 entry points.
        assert_eq!(set_condition(0x0123_4567_89ab_cdef, 0, 1, false), 0);
        assert_eq!(set_condition(0, 1, 0, false), CONDITION_MARKER);
        assert_eq!(set_condition(0, 2, 9, false), CONDITION_MARKER | 1 << 3);
        assert_eq!(set_condition(0, 0x81, 7, true), CONDITION_MARKER | 7 << 21);
        assert_eq!(
            set_condition(0, 0x300, 1, false),
            CONDITION_MARKER | 1 << 27
        );
        let base = 0xc00f_5e46_5336_ff05;
        assert_eq!(
            set_condition(base, 0x1615_34ae, 46, false),
            0xc00f_5e46_5376_ff05
        );
        assert_eq!(set_condition(base, 0x1615_34ae, 46, true), base);
    }

    #[test]
    fn ordered_versions_follow_windows_results() {
        let at_least = mask(&[
            (MAJOR_VERSION, GREATER_EQUAL),
            (MINOR_VERSION, GREATER_EQUAL),
            (SERVICE_PACK_MAJOR, GREATER_EQUAL),
        ]);
        let fields = MAJOR_VERSION | MINOR_VERSION | SERVICE_PACK_MAJOR;
        for (major, minor, expected) in [
            (6, 1, Outcome::Satisfied),
            (10, 0, Outcome::Satisfied),
            (10, 1, Outcome::Mismatch),
            (11, 0, Outcome::Mismatch),
        ] {
            assert_eq!(
                verify(&HOST, &request(major, minor, 0), fields, at_least),
                expected
            );
        }
        // An equal major satisfies any condition when nothing else differs.
        let greater = mask(&[(MAJOR_VERSION, GREATER)]);
        assert_eq!(
            verify(&HOST, &HOST, MAJOR_VERSION, greater),
            Outcome::Satisfied
        );
        // EQUAL defers to the next field's own condition.
        let deferred = mask(&[(MAJOR_VERSION, EQUAL), (MINOR_VERSION, LESS)]);
        let fields = MAJOR_VERSION | MINOR_VERSION;
        assert_eq!(
            verify(&HOST, &request(10, 2, 0), fields, deferred),
            Outcome::Satisfied
        );
        // Any other first condition governs the later fields.
        let governed = mask(&[(MAJOR_VERSION, LESS), (MINOR_VERSION, EQUAL)]);
        assert_eq!(
            verify(&HOST, &request(10, 1, 0), fields, governed),
            Outcome::Satisfied
        );
        // Service pack minor always compares, with the governing condition.
        let fields = SERVICE_PACK_MAJOR | SERVICE_PACK_MINOR;
        let strict = mask(&[
            (SERVICE_PACK_MAJOR, GREATER_EQUAL),
            (SERVICE_PACK_MINOR, GREATER),
        ]);
        assert_eq!(verify(&HOST, &HOST, fields, strict), Outcome::Satisfied);
        let strict = mask(&[(SERVICE_PACK_MINOR, GREATER)]);
        assert_eq!(
            verify(&HOST, &HOST, SERVICE_PACK_MINOR, strict),
            Outcome::Mismatch
        );
        // 32-bit fields are signed.
        let negative = Version {
            major: u32::MAX,
            ..HOST
        };
        let greater = mask(&[(MAJOR_VERSION, GREATER)]);
        assert_eq!(
            verify(&HOST, &negative, MAJOR_VERSION, greater),
            Outcome::Satisfied
        );
    }

    #[test]
    fn suite_and_marker_rules_follow_windows_results() {
        let suite = |value| Version {
            suite: value,
            ..HOST
        };
        let and = mask(&[(SUITE_NAME, AND)]);
        let or = mask(&[(SUITE_NAME, OR)]);
        let equal = mask(&[(SUITE_NAME, EQUAL)]);
        assert_eq!(
            verify(&HOST, &suite(0x101), SUITE_NAME, and),
            Outcome::Mismatch
        );
        assert_eq!(
            verify(&HOST, &suite(0x101), SUITE_NAME, or),
            Outcome::Satisfied
        );
        assert_eq!(
            verify(&HOST, &suite(0x100), SUITE_NAME, equal),
            Outcome::Invalid
        );
        assert_eq!(
            verify(&HOST, &suite(0), SUITE_NAME, equal),
            Outcome::Satisfied
        );
        // The suite check precedes every other field.
        let both = mask(&[(SUITE_NAME, EQUAL), (BUILD_NUMBER, GREATER)]);
        assert_eq!(
            verify(&HOST, &suite(1), SUITE_NAME | BUILD_NUMBER, both),
            Outcome::Invalid
        );
        assert_eq!(
            verify(&HOST, &HOST, 0, CONDITION_MARKER | 1),
            Outcome::Invalid
        );
        // A zero mask reads every condition as zero.
        assert_eq!(verify(&HOST, &HOST, MAJOR_VERSION, 0), Outcome::Satisfied);
        assert_eq!(verify(&HOST, &HOST, BUILD_NUMBER, 0), Outcome::Mismatch);
        assert_eq!(
            verify(&HOST, &request(9, 0, 0), MAJOR_VERSION, 0),
            Outcome::Mismatch
        );
        // Other unmarked masks are outside the reproduced profile.
        assert_eq!(
            verify(&HOST, &HOST, MAJOR_VERSION, 3 << 3),
            Outcome::Invalid
        );
    }
}
