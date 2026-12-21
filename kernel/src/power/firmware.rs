//! ACPI 6.6 sections 4.8 and 5.2.10.1. The F.22 status sampler
//! never queues for the Global Lock, blocks on an SCI or changes SLPT.
use super::{battery::Error, buttons};
use core::sync::atomic::{AtomicU32, Ordering};

const OWNED: u32 = 2;
const PENDING: u32 = 1;
const GBL_RLS: u16 = 1 << 2;
const SLP_EN: u16 = 1 << 13;

pub struct Layout {
    pub facs: u64,
    pub hp_base: u64,
    pub control: u16,
}

impl Layout {
    /// Require both firmware pointers to agree, the observed HP legacy
    /// registers and two disjoint ranges approved by the memory owner.
    pub fn discover(
        fadt: &[u8],
        hp: (u64, u64),
        reserved: impl Fn(u64, u64) -> bool,
    ) -> Option<Self> {
        if fadt.len() != 244
            || fadt[8] != 3
            || &fadt[10..24] != b"HPQOEM161C    "
            || u32::from_le_bytes(fadt[4..8].try_into().ok()?) != 244
            || fadt.iter().copied().fold(0u8, u8::wrapping_add) != 0
            || buttons::fixed_button(fadt, true)? != 0x400
        {
            return None;
        }
        let facs = u64::from_le_bytes(fadt[132..140].try_into().ok()?);
        let (base, length) = hp;
        let end = base.checked_add(length)?;
        if facs != u64::from(u32::from_le_bytes(fadt[36..40].try_into().ok()?))
            || facs < 0x100000
            || facs % 64 != 0
            || base < 0x100000
            || length != 0x17c
            || end > 1 << 32
            || (base < facs + 64 && facs < end)
            || !reserved(facs, facs + 64)
            || !reserved(base, end)
        {
            return None;
        }
        Some(Self {
            facs,
            hp_base: base,
            control: 0x404,
        })
    }
}

/// A failed try never sets Pending. It abandons this sample, so no
/// deferred ownership or interrupt handler is needed. The closure must
/// not invoke AML or EC transactions while firmware is excluded.
pub fn snapshot(
    lock: &AtomicU32,
    control: u16,
    read: impl FnOnce() -> (u8, u32),
    signal: impl FnOnce(u16),
) -> Result<u32, Error> {
    if control & (SLP_EN | 1) != 1 {
        return Err(Error::Busy);
    }
    let prior = lock.load(Ordering::Relaxed);
    if prior & (OWNED | PENDING) != 0
        || lock
            .compare_exchange(prior, prior | OWNED, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
    {
        return Err(Error::Busy);
    }
    let (slpt, dtcd) = read();
    let released = lock.fetch_and(!(OWNED | PENDING), Ordering::Release);
    if released & PENDING != 0 {
        // PM1a_CNT is shared with sleep. Preserve unrelated bits, never
        // write SLP_EN, and only signal a waiting firmware owner.
        signal((control & !SLP_EN) | GBL_RLS);
    }
    if released & OWNED == 0 || slpt & 0x0f != 0 {
        return Err(Error::Changed);
    }
    Ok(dtcd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    fn checksum(f: &mut [u8]) {
        f[9] = 0;
        f[9] = f.iter().copied().fold(0u8, u8::wrapping_sub);
    }

    fn fadt() -> [u8; 244] {
        let mut f = [0; 244];
        f[..4].copy_from_slice(b"FACP");
        f[4] = 244;
        f[8] = 3;
        f[10..24].copy_from_slice(b"HPQOEM161C    ");
        for (off, v) in [
            (36, 0xbcf41000u32),
            (132, 0xbcf41000),
            (48, 0xb2),
            (56, 0x400),
            (64, 0x404),
        ] {
            f[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
        f[46] = 9;
        f[52] = 0xf0;
        f[88..90].copy_from_slice(&[4, 2]);
        checksum(&mut f);
        f
    }

    #[test]
    fn both_ranges_must_belong_to_nvs() {
        let mut f = fadt();
        let hp = (0xbcf66e18, 0x17c);
        let allowed = |a, b| 0xbc947000 <= a && b <= 0xbcf78000;
        let layout = Layout::discover(&f, hp, allowed).unwrap();
        assert_eq!(layout.facs, 0xbcf41000);
        assert!(Layout::discover(&f, hp, |a, _| a == hp.0).is_none());
        assert!(Layout::discover(&f, hp, |a, _| a == layout.facs).is_none());
        for base in [0, 0xbcf41000, 0xbcf40fff, 0xbcf78000, u64::MAX] {
            assert!(Layout::discover(&f, (base, 0x17c), allowed).is_none());
        }
        for i in [8, 10, 36, 64, 132, 136] {
            f[i] ^= 1;
            checksum(&mut f);
            assert!(Layout::discover(&f, hp, allowed).is_none());
            f[i] ^= 1;
        }
    }

    #[test]
    fn lock_abandons_contention_and_signals_only_a_waiter() {
        for (before, pm) in [(0, 0), (0, 0x2001), (1, 1), (2, 1), (3, 1)] {
            let lock = AtomicU32::new(before);
            assert_eq!(
                snapshot(&lock, pm, || panic!(), |_| panic!()),
                Err(Error::Busy)
            );
            assert_eq!(lock.load(Ordering::Relaxed), before);
        }
        let lock = AtomicU32::new(0x40);
        assert_eq!(
            snapshot(&lock, 1, || (0x90, 0x8811), |_| panic!()),
            Ok(0x8811)
        );
        for sleep in [0, 3] {
            let notified = Cell::new(0);
            let result = snapshot(
                &lock,
                3,
                || {
                    assert_eq!(lock.fetch_or(1, Ordering::Relaxed), 0x42);
                    (sleep, 0x1234)
                },
                |v| {
                    assert_eq!(lock.load(Ordering::Relaxed), 0x40);
                    notified.set(v);
                },
            );
            assert_eq!(notified.get(), 7);
            assert_eq!(
                result,
                if sleep == 0 {
                    Ok(0x1234)
                } else {
                    Err(Error::Changed)
                }
            );
        }
    }
}
