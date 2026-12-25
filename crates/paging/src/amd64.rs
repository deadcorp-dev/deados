//! Four-level AMD64 entries.
use super::{Error, Format, Protection};

pub(crate) const ADDRESS: u64 = 0x000f_ffff_ffff_f000;
pub(crate) const PRESENT: u64 = 1;
const WRITE: u64 = 2;
pub(crate) const USER: u64 = 4;
pub(crate) const ACCESSED: u64 = 1 << 5;
const DIRTY: u64 = 1 << 6;
const LARGE: u64 = 1 << 7;
pub(crate) const NX: u64 = 1 << 63;
// Software bits distinguish an owned no-access leaf from an unused slot,
// and retain the requested execute-only policy on AMD64 (which has no
// separate hardware read bit for an executable user page).
const NO_ACCESS: u64 = 1 << 9;
const EXECUTE_ONLY: u64 = 1 << 10;
// The demand-zero bit on a PRESENT user leaf marks a read-only COW alias.
const COPY_ON_WRITE: u64 = 1 << 11;
const LINK: u64 = PRESENT | WRITE | USER;

/// Supervisor PML4 slots shared by every user root: the physical-memory
/// window, the high MMIO aperture and the kernel image.
pub const KERNEL_SLOTS: [usize; 3] = [256, 509, 511];
/// Exact PML4 entry flags of [`KERNEL_SLOTS`]: present, writable,
/// supervisor. Only the kernel image slot permits instruction fetch.
pub const KERNEL_SLOT_FLAGS: [u64; 3] = [NX | 3, NX | 3, 3];

/// Supervisor tables that every user root links but never owns. The lower
/// half (PML4 0..255) belongs entirely to the process.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KernelLinks {
    /// PDPT pages published at [`KERNEL_SLOTS`].
    pub upper: [u64; 3],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Amd64;

impl Format for Amd64 {
    const LEVELS: usize = 4;
    const ADDRESS: u64 = ADDRESS;
    const USER_END: u64 = 0x7fff_ffff_0000;
    const ACCESSED: u64 = ACCESSED;
    const ACTIVITY: u64 = ACCESSED | DIRTY;
    // Page walks set Accessed in links too.
    const WALKED: u64 = ACCESSED;
    const DEMAND_ZERO: u64 = 1 << 11;
    const SECTION_PENDING: u64 = 1 << 10;
    type Links = KernelLinks;

    fn link(table: u64) -> u64 {
        table | LINK
    }
    fn child(entry: u64) -> Result<u64, Error> {
        if entry & PRESENT == 0 {
            return Err(Error::Absent);
        }
        if entry & (PRESENT | USER) != (PRESENT | USER) || entry & LARGE != 0 {
            return Err(Error::KernelRange);
        }
        Ok(entry & ADDRESS)
    }
    fn leaf(physical: u64, protection: Protection) -> u64 {
        physical
            | USER
            | match protection {
                Protection::NoAccess => NO_ACCESS | NX,
                Protection::Read => PRESENT | NX,
                Protection::ReadWrite => PRESENT | NX | WRITE,
                Protection::WriteCopy => PRESENT | NX | COPY_ON_WRITE,
                Protection::Execute => PRESENT | EXECUTE_ONLY,
                Protection::ExecuteRead => PRESENT,
                Protection::ExecuteReadWrite => PRESENT | WRITE,
            }
    }
    fn decode(entry: u64) -> Option<(u64, Protection)> {
        if entry & USER == 0 || entry & (PRESENT | NO_ACCESS) == 0 {
            return None;
        }
        let protection = if entry & PRESENT == 0 {
            Protection::NoAccess
        } else if entry & NX == 0 {
            if entry & WRITE != 0 {
                Protection::ExecuteReadWrite
            } else if entry & EXECUTE_ONLY != 0 {
                Protection::Execute
            } else {
                Protection::ExecuteRead
            }
        } else if entry & WRITE != 0 {
            Protection::ReadWrite
        } else if entry & COPY_ON_WRITE != 0 {
            Protection::WriteCopy
        } else {
            Protection::Read
        };
        Some((entry & ADDRESS, protection))
    }
    fn owns(links: &KernelLinks, physical: u64) -> bool {
        links.upper.contains(&physical)
    }
    fn valid(links: &KernelLinks) -> bool {
        links.upper.iter().all(|&p| p != 0 && p & !ADDRESS == 0)
    }
    fn overlaps(links: &KernelLinks, start: u64, end: u64) -> bool {
        links.upper.iter().any(|p| (start..end).contains(p))
    }
    fn supervisor(links: &KernelLinks) -> impl Iterator<Item = (usize, u64)> {
        (0..KERNEL_SLOTS.len()).map(|index| {
            (
                KERNEL_SLOTS[index],
                links.upper[index] | KERNEL_SLOT_FLAGS[index],
            )
        })
    }
}
