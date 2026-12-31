//! Bus-master IDE profile, descriptors and completion states.
//! Programming Interface for Bus Master IDE Controller 1.0; ATA/ATAPI-6
//! IDENTIFY DEVICE for the selected transfer mode.
use super::pci_bus::Function;
use crate::io::storage::SECTOR;

/// Registers of the primary channel. The secondary channel follows them.
pub const PORTS: u32 = 8;
pub const DATA_BYTES: usize = 64 * 1024;
/// A page-aligned buffer of `DATA_BYTES` crosses at most one 64 KiB boundary.
pub const DESCRIPTORS: usize = 2;
const BOUNDARY: u64 = 64 * 1024;
const LAST: u32 = 1 << 31;

const ACTIVE: u8 = 1;
const ERROR: u8 = 1 << 1;
const INTERRUPT: u8 = 1 << 2;
/// Writing these status bits clears them.
pub const CLEAR: u8 = ERROR | INTERRUPT;
/// Firmware's note of which drives support DMA. A status write replaces it.
pub const DRIVES: u8 = 3 << 5;

/// QEMU's PIIX3 function with the primary channel at the legacy ports. It
/// has no transfer timing to program. Returns its bus-master registers.
pub fn registers(function: &Function, subsystem: u32) -> Option<u16> {
    if !function.matches(0x8086, 0x7010, 0x0101)
        || function.interface != 0x80
        || subsystem != 0x1100_1af4
    {
        return None;
    }
    function.bars[4]?.ports(2 * PORTS, 2 * PORTS)
}

/// Whether the drive supports DMA and has a mode selected. The driver
/// neither selects a mode nor changes the controller to match one.
pub fn mode_selected(identify: &[u16; 256]) -> bool {
    let ultra = identify[53] & (1 << 2) != 0 && identify[88] & 0x7f00 != 0;
    identify[49] & (1 << 8) != 0 && (ultra || identify[63] & 0x0700 != 0)
}

/// Describe exactly `bytes` at a bus address, in regions that stay inside
/// their 64 KiB window. A zero count means 64 KiB.
pub fn descriptors(address: u64, bytes: usize) -> Option<[[u32; 2]; DESCRIPTORS]> {
    let end = address.checked_add(bytes as u64)?;
    if bytes == 0
        || bytes > DATA_BYTES
        || !bytes.is_multiple_of(SECTOR)
        || address & 1 != 0
        || end > 1 << 32
    {
        return None;
    }
    let first = (bytes as u64).min(BOUNDARY - address % BOUNDARY);
    let rest = bytes as u64 - first;
    let region = |address: u64, bytes: u64| [address as u32, (bytes % BOUNDARY) as u32];
    let mut table = [region(address, first), [0; 2]];
    if rest != 0 {
        table[1] = region(address + first, rest);
    }
    table[usize::from(rest != 0)][1] |= LAST;
    Some(table)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Progress {
    Busy,
    Done,
    Failed,
}
/// Interpret the status of a started transfer. The descriptors always cover
/// it exactly, so an interrupt with regions left over is a failure. With
/// neither bit set, the last region is done but the drive has not reported
/// yet, or never will. The caller limits that wait.
pub fn progress(status: u8) -> Progress {
    if status & ERROR != 0 || status & (INTERRUPT | ACTIVE) == INTERRUPT | ACTIVE {
        Progress::Failed
    } else if status & INTERRUPT != 0 {
        Progress::Done
    } else {
        Progress::Busy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::pci_bus::{Address, Bar, Capabilities};

    #[test]
    fn descriptors_cover_the_transfer_without_crossing_a_window() {
        for address in [0u64, 0x1000, 0x7000, 0xf000, 0x12_3000, 0xffff_0000] {
            for bytes in [512, 4096, 5 * 512, 32 * 1024, 60 * 1024, DATA_BYTES] {
                if address + bytes as u64 > 1 << 32 {
                    assert_eq!(descriptors(address, bytes), None);
                    continue;
                }
                let table = descriptors(address, bytes).unwrap();
                let (mut next, mut left) = (address, bytes as u64);
                for (i, [start, count]) in table.into_iter().enumerate() {
                    assert_eq!(u64::from(start), next);
                    let size = match u64::from(count & 0xffff) {
                        0 => BOUNDARY,
                        size => size,
                    };
                    assert_eq!(next / BOUNDARY, (next + size - 1) / BOUNDARY);
                    next += size;
                    left -= size;
                    assert_eq!(count & LAST != 0, left == 0);
                    assert_eq!(count & 0x7fff_0000, 0);
                    if left == 0 {
                        assert!(table[i + 1..].iter().all(|entry| *entry == [0; 2]));
                        break;
                    }
                }
                assert_eq!(left, 0);
            }
        }
    }

    #[test]
    fn descriptors_refuse_impossible_transfers() {
        assert_eq!(descriptors(0x1000, 0), None);
        assert_eq!(descriptors(0x1000, 511), None);
        assert_eq!(descriptors(0x1000, DATA_BYTES + SECTOR), None);
        assert_eq!(descriptors(0x1001, SECTOR), None);
        assert_eq!(descriptors((1 << 32) - 256, SECTOR), None);
        assert_eq!(descriptors(u64::MAX - 1, SECTOR), None);
    }

    #[test]
    fn only_a_reported_and_exhausted_transfer_is_done() {
        for status in 0..=u8::MAX {
            let expected = match (
                status & ERROR != 0,
                status & INTERRUPT != 0,
                status & ACTIVE != 0,
            ) {
                (false, true, false) => Progress::Done,
                (false, false, _) => Progress::Busy,
                _ => Progress::Failed,
            };
            assert_eq!(progress(status), expected, "{status:#x}");
        }
        // No device answers at the port.
        assert_eq!(progress(0xff), Progress::Failed);
    }

    #[test]
    fn a_transfer_mode_must_be_supported_and_selected() {
        let identify = |capabilities, valid, multiword, ultra| {
            let mut words = [0; 256];
            words[49] = capabilities;
            words[53] = valid;
            words[63] = multiword;
            words[88] = ultra;
            mode_selected(&words)
        };
        assert!(identify(0x0300, 7, 0x0007, 0x203f));
        assert!(identify(0x0300, 0, 0x0407, 0));
        // Supported modes alone, a word marked invalid and no DMA support.
        assert!(!identify(0x0300, 7, 0x0007, 0x003f));
        assert!(!identify(0x0300, 3, 0x0007, 0x203f));
        assert!(!identify(0x0200, 7, 0x0407, 0x203f));
    }

    #[test]
    fn only_the_tested_controller_is_programmed() {
        let mut bars = [None; 6];
        bars[4] = Some(Bar::Io { base: 0xc0a0 });
        let qemu = Function {
            address: Address {
                segment: 0,
                bus: 0,
                device: 1,
                function: 1,
            },
            vendor: 0x8086,
            device_id: 0x7010,
            class: 1,
            subclass: 1,
            interface: 0x80,
            revision: 0,
            header: 0,
            extended_config: false,
            capabilities: Capabilities::default(),
            bars,
            interrupt: None,
            bridge_buses: None,
        };
        const SUBSYSTEM: u32 = 0x1100_1af4;
        assert_eq!(registers(&qemu, SUBSYSTEM), Some(0xc0a0));
        assert_eq!(registers(&qemu, 0), None);
        for changed in [
            Function {
                device_id: 0x7111,
                ..qemu
            },
            Function {
                interface: 0,
                ..qemu
            },
            // The primary channel is not at the legacy ports.
            Function {
                interface: 0x81,
                ..qemu
            },
            Function {
                bars: [None; 6],
                ..qemu
            },
        ] {
            assert_eq!(registers(&changed, SUBSYSTEM), None);
        }
    }
}
