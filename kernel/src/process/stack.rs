//! Owned stack reservation and the single adjacent page eligible for growth.
use super::{Error, StackLayout};
use crate::memory::{Access, PageCause};

/// Plan a worker's private stack from the executable's PE defaults. Keep
/// one inaccessible page below the initial commit. Arithmetic is checked
/// before the runtime admits the reservation against its finite capacities.
pub fn thread_layout(
    default: StackLayout,
    bytes: u64,
    reserve_only: bool,
) -> Result<StackLayout, Error> {
    let explicit_reserve = reserve_only && bytes != 0;
    let requested = if bytes == 0 || explicit_reserve { default.commit } else { bytes };
    let commit = requested.checked_add(4095).ok_or(Error::Address)? & !4095;
    // On NT 10 build 26100 even a zero-size CreateThread request gets
    // MiB rounding when the PE commit reaches the raw image reserve.
    let reserve = if explicit_reserve {
        bytes.checked_add(65535).ok_or(Error::Address)? & !65535
    } else if requested >= default.reserve {
        requested.checked_add(0xfffff).ok_or(Error::Address)? & !0xfffff
    } else {
        default.reserve.checked_add(65535).ok_or(Error::Address)? & !65535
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
    /// this stack. A skipped page, execute/protection fault or foreign SP is
    /// not a probe. Keep the reservation's bottom page inaccessible on growth.
    pub fn growth_page(&self, address: u64, cause: PageCause, sp: u64) -> Option<u64> {
        let page = self.limit.checked_sub(4096)?;
        (matches!(cause, PageCause::Missing(Access::Read | Access::Write))
            && page >= self.base + 4096
            && address & !4095 == page
            && (self.base + 4096..self.top).contains(&sp))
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
    const READ: PageCause = PageCause::Missing(Access::Read);
    #[test]
    fn small_image_reserve_is_compared_before_granularity_rounding() {
        let defaults = StackLayout { reserve: 4096, commit: 4096 };
        for requested in [0, 4096, 32768] {
            let layout = thread_layout(defaults, requested, false).unwrap();
            assert_eq!(layout.reserve, 1048576);
            assert_eq!(layout.commit, requested.max(4096));
        }
        let larger = StackLayout { reserve: 8192, ..defaults };
        assert_eq!(thread_layout(larger, 0, false).unwrap().reserve, 65536);
        assert_eq!(thread_layout(larger, 32768, false).unwrap().reserve, 1048576);
    }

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
        assert_eq!(stack.growth_page(0x10dffc, READ, 0x10fff8), Some(0x10d000));
        assert_eq!(
            stack.growth_page(0x10d000, PageCause::Missing(Access::Write), 0x10d100),
            Some(0x10d000)
        );
        for cause in [
            PageCause::Missing(Access::Execute),
            PageCause::ReadOnly,
            PageCause::Denied,
        ] {
            assert_eq!(stack.growth_page(0x10d000, cause, 0x10fff8), None);
        }
        for address in [0x10cfff, 0x10e000, 0x100000, u64::MAX] {
            assert_eq!(stack.growth_page(address, READ, 0x10fff8), None);
        }
        for sp in [0x100fff, 0x110000, 0, u64::MAX] {
            assert_eq!(stack.growth_page(0x10d000, READ, sp), None);
        }
        assert_eq!(stack.committed(0x10c000), Err(Error::State));
        assert_eq!(stack.limit(), 0x10e000);
        while let Some(page) = stack.growth_page(stack.limit() - 1, READ, 0x10fff8) {
            stack.committed(page).unwrap();
            assert_eq!(stack.growth_page(page, READ, 0x10fff8), None);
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
        assert_eq!(full.growth_page(0xfffff, READ, 0x10fff8), None);
    }
}
