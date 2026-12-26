//! Why a program's access to memory raised a page fault.
use super::Access;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageCause {
    /// The page has no valid translation.
    Missing(Access),
    /// The program wrote to a present page that does not allow it.
    ReadOnly,
    /// Any other violation. New mappings cannot resolve it.
    Denied,
}
impl PageCause {
    /// Decode an AMD64 page-fault error code (Intel SDM vol. 3, 4.7).
    pub const fn from_amd64(error: u64) -> Self {
        match error {
            0x04 => Self::Missing(Access::Read),
            0x06 => Self::Missing(Access::Write),
            0x14 | 0x16 => Self::Missing(Access::Execute),
            0x07 => Self::ReadOnly,
            _ => Self::Denied,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_user_accesses_without_other_violations_can_be_resolved() {
        for error in (0..0x80).chain([0x8004, 0x8006, 1 << 32 | 4]) {
            let expected = match error {
                4 => PageCause::Missing(Access::Read),
                6 => PageCause::Missing(Access::Write),
                0x14 | 0x16 => PageCause::Missing(Access::Execute),
                7 => PageCause::ReadOnly,
                _ => PageCause::Denied,
            };
            assert_eq!(PageCause::from_amd64(error), expected, "{error:#x}");
        }
    }
}
