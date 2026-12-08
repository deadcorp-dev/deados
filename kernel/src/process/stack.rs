//! Owned stack reservation and the single adjacent page eligible for growth.
use super::{Error, StackLayout};

/// Plan a worker's private stack from the executable's PE defaults. Keep
/// one inaccessible page below the initial commit. Arithmetic is checked
/// before the runtime admits the reservation against its finite capacities.
pub fn thread_layout(
    default: StackLayout,
    bytes: u64,
    reserve_only: bool,
) -> Result<StackLayout, Error> {
    let (reserve, commit) = if bytes == 0 {
        (default.reserve, default.commit)
    } else if reserve_only {
        (
            bytes.checked_add(65535).ok_or(Error::Address)? & !65535,
            default.commit,
        )
    } else {
        let commit = bytes.checked_add(4095).ok_or(Error::Address)? & !4095;
        let reserve = if commit >= default.reserve {
            commit.checked_add(0xfffff).ok_or(Error::Address)? & !0xfffff
        } else {
            default.reserve
        };
        (reserve, commit)
    };
    let reserve = reserve.max(commit.checked_add(4096 + 65535).ok_or(Error::Address)? & !65535);
    Ok(StackLayout { reserve, commit })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Stack {
    base: u64,
    top: u64,
    limit: u64,
}
impl Stack {
    pub fn new(base: u64, layout: StackLayout) -> Result<Self, Error> {
        let top = base.checked_add(layout.reserve).ok_or(Error::Address)?;
        if base < 0x10000
            || base & 4095 != 0
            || layout.reserve == 0
            || layout.reserve & 4095 != 0
            || layout.commit == 0
            || layout.commit & 4095 != 0
            || layout.commit > layout.reserve
            || top > 0x0000_7fff_ffff_0000
        {
            return Err(Error::Address);
        }
        Ok(Self {
            base,
            top,
            limit: top - layout.commit,
        })
    }
    pub fn limit(&self) -> u64 {
        self.limit
    }

    /// Only a user-mode nonpresent data access to the adjacent page can grow
    /// this stack. A skipped page, execute/protection fault or foreign RSP is
    /// not a probe. Keep the reservation's bottom page inaccessible on growth.
    pub fn growth_page(&self, address: u64, error: u64, rsp: u64) -> Option<u64> {
        let page = self.limit.checked_sub(4096)?;
        (matches!(error, 4 | 6)
            && page >= self.base + 4096
            && address & !4095 == page
            && (self.base + 4096..self.top).contains(&rsp))
        .then_some(page)
    }
    /// Publish only after memory has successfully mapped this page. Failed
    /// allocations leave the previous limit and growth eligibility unchanged.
    pub fn committed(&mut self, page: u64) -> Result<(), Error> {
        if self.limit.checked_sub(4096) != Some(page) || page < self.base + 4096 {
            return Err(Error::State);
        }
        self.limit = page;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worker_stack_sizes_preserve_commit_reservation_alignment_and_guard() {
        let default = StackLayout {
            reserve: 524288,
            commit: 65536,
        };
        assert_eq!(thread_layout(default, 0, false), Ok(default));
        assert_eq!(
            thread_layout(default, 4097, false),
            Ok(StackLayout {
                reserve: 524288,
                commit: 8192
            })
        );
        assert_eq!(
            thread_layout(default, 70000, true),
            Ok(StackLayout {
                reserve: 131072,
                commit: 65536
            })
        );
        assert_eq!(
            thread_layout(default, 524289, false),
            Ok(StackLayout {
                reserve: 1048576,
                commit: 528384
            })
        );
        assert_eq!(
            thread_layout(default, 65536, true),
            Ok(StackLayout {
                reserve: 131072,
                commit: 65536
            })
        );
        assert!(thread_layout(default, u64::MAX, false).is_err());
        assert!(thread_layout(default, u64::MAX, true).is_err());
        assert!(thread_layout(default, u64::MAX - 65535, false).is_err());
    }

    #[test]
    fn probes_grow_only_adjacent_pages_and_preserve_the_bottom_guard() {
        let mut stack = Stack::new(
            0x100000,
            StackLayout {
                reserve: 65536,
                commit: 8192,
            },
        )
        .unwrap();
        assert_eq!(stack.limit(), 0x10e000);
        assert_eq!(stack.growth_page(0x10dffc, 4, 0x10fff8), Some(0x10d000));
        assert_eq!(stack.growth_page(0x10d000, 6, 0x10d100), Some(0x10d000));
        for error in [0, 2, 5, 7, 12, 20, 36, 0x8006] {
            assert_eq!(stack.growth_page(0x10d000, error, 0x10fff8), None);
        }
        for address in [0x10cfff, 0x10e000, 0x100000, u64::MAX] {
            assert_eq!(stack.growth_page(address, 4, 0x10fff8), None);
        }
        for rsp in [0x100fff, 0x110000, 0, u64::MAX] {
            assert_eq!(stack.growth_page(0x10d000, 4, rsp), None);
        }
        assert_eq!(stack.committed(0x10c000), Err(Error::State));
        assert_eq!(stack.limit(), 0x10e000);
        while let Some(page) = stack.growth_page(stack.limit() - 1, 4, 0x10fff8) {
            stack.committed(page).unwrap();
            assert_eq!(stack.growth_page(page, 4, 0x10fff8), None);
        }
        assert_eq!(stack.limit(), 0x101000);
        assert_eq!(stack.committed(0x100000), Err(Error::State));
    }
    #[test]
    fn malformed_reservations_cannot_create_stack_ownership() {
        for (base, reserve, commit) in [
            (u64::MAX - 4095, 8192, 4096),
            (0, 65536, 4096),
            (0x100001, 65536, 4096),
            (0x100000, 0, 0),
            (0x100000, 65537, 4096),
            (0x100000, 65536, 4097),
            (0x100000, 65536, 0),
            (0x100000, 65536, 69632),
        ] {
            assert!(Stack::new(base, StackLayout { reserve, commit }).is_err());
        }
        let full = Stack::new(
            0x100000,
            StackLayout {
                reserve: 65536,
                commit: 65536,
            },
        )
        .unwrap();
        assert_eq!(full.growth_page(0xfffff, 4, 0x10fff8), None);
    }
}
