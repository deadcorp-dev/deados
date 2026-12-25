//! Addresses for PCI functions that no firmware has set up (PCI Local Bus
//! Specification 3.0, section 6.2.5.1).
use super::pci_bus::{Address, Configuration};

const COMMAND: u16 = 4;
const HEADER: u16 = 0x0c;
const BARS: u16 = 0x10;
const PORTS: u32 = 1;
const MEMORY: u32 = 2;
const MASTER: u32 = 4;

pub trait Writable: Configuration {
    fn write(&self, address: Address, offset: u16, value: u32);
}

/// Bus addresses that are still free in one window of the host bridge.
#[derive(Clone, Copy, Debug, Default)]
pub struct Window {
    next: u64,
    end: u64,
}
impl Window {
    /// Both windows end below 4 GiB, since a register may have only 32 bits.
    pub fn new(start: u64, end: u64) -> Self {
        Self {
            // Zero means that a register has no address.
            next: start.max(1),
            end: end.min(1 << 32),
        }
    }
    /// The size is a power of two and also the alignment.
    fn take(&mut self, size: u64) -> Option<u64> {
        let start = self.next.checked_next_multiple_of(size)?;
        let next = start.checked_add(size).filter(|&next| next <= self.end)?;
        self.next = next;
        Some(start)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Report {
    pub assigned: usize,
    /// Functions left off, because a window has no room for them or a
    /// register is malformed.
    pub refused: usize,
    /// Bridges stay as they are, with whatever is behind them.
    pub bridges: usize,
}

/// Give every function on a bus its addresses, and let it decode them. It may
/// not start transfers yet, which is for its driver to allow. No driver may
/// use the bus.
pub fn assign(
    config: &impl Writable,
    segment: u16,
    bus: u8,
    ports: &mut Window,
    memory: &mut Window,
) -> Report {
    let mut report = Report::default();
    for device in 0..32 {
        for function in 0..8 {
            let address = Address {
                segment,
                bus,
                device,
                function,
            };
            let absent = matches!(config.read(address, 0) as u16, 0 | 0xffff);
            let header = config.read(address, HEADER) >> 16;
            if !absent {
                match header & 0x7f {
                    0 if place(config, address, ports, memory).is_some() => report.assigned += 1,
                    0 => report.refused += 1,
                    _ => report.bridges += 1,
                }
            }
            // Only a device that says so has more than one function.
            if function == 0 && (absent || header & 0x80 == 0) {
                break;
            }
        }
    }
    report
}

fn place(
    config: &impl Writable,
    address: Address,
    ports: &mut Window,
    memory: &mut Window,
) -> Option<()> {
    // The status bits in the upper half are cleared by ones, so write zeros.
    let command = config.read(address, COMMAND) & 0xffff & !(PORTS | MEMORY | MASTER);
    config.write(address, COMMAND, command);
    // The writable bits of a register show its size.
    let probe = |offset| {
        config.write(address, offset, u32::MAX);
        config.read(address, offset)
    };
    let mut decode = 0;
    let mut index = 0;
    while index < 6 {
        let offset = BARS + 4 * index;
        let raw = probe(offset);
        index += 1;
        if raw == 0 {
            continue;
        }
        if raw & 1 != 0 {
            let size = lowest(u64::from(raw & !3))?;
            config.write(address, offset, ports.take(size)? as u32);
            decode |= PORTS;
            continue;
        }
        let mut mask = u64::from(raw & !15);
        let wide = match raw & 6 {
            0 => false,
            4 if index < 6 => true,
            _ => return None,
        };
        if wide {
            mask |= u64::from(probe(offset + 4)) << 32;
            index += 1;
        }
        let start = memory.take(lowest(mask)?)?;
        config.write(address, offset, start as u32);
        if wide {
            config.write(address, offset + 4, (start >> 32) as u32);
        }
        decode |= MEMORY;
    }
    config.write(address, COMMAND, command | decode);
    Some(())
}

fn lowest(mask: u64) -> Option<u64> {
    (mask != 0).then(|| mask & mask.wrapping_neg())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::drivers::pci_bus::{self, Bar};
    use std::{cell::RefCell, collections::BTreeMap, vec::Vec};

    /// Registers, and the bits of each that software can change.
    #[derive(Default)]
    struct Bus {
        registers: RefCell<BTreeMap<(u8, u8, u16), (u32, u32)>>,
        /// Every write to a command register.
        commands: RefCell<Vec<(u8, u32)>>,
    }
    impl Bus {
        fn set(&self, device: u8, function: u8, offset: u16, value: u32, writable: u32) {
            self.registers
                .borrow_mut()
                .insert((device, function, offset), (value, writable));
        }
        fn add(&self, device: u8, function: u8, header: u32, bars: &[(u32, u32)]) {
            self.set(device, function, 0, 0x1001_1af4, 0);
            // A status bit is set, and the device was a bus master.
            self.set(device, function, COMMAND, 0x2010_0404, 0x0000_07ff);
            self.set(device, function, HEADER, header << 16, 0);
            for (index, &(fixed, writable)) in bars.iter().enumerate() {
                self.set(device, function, BARS + 4 * index as u16, fixed, writable);
            }
        }
        fn get(&self, device: u8, function: u8, offset: u16) -> u32 {
            let key = (device, function, offset);
            self.registers.borrow().get(&key).map_or(0, |r| r.0)
        }
    }
    impl Configuration for Bus {
        fn read(&self, address: Address, offset: u16) -> u32 {
            assert_eq!((address.segment, address.bus), (2, 5));
            let registers = self.registers.borrow();
            if !registers.contains_key(&(address.device, address.function, 0)) {
                return u32::MAX;
            }
            registers
                .get(&(address.device, address.function, offset))
                .map_or(0, |r| r.0)
        }
    }
    impl Writable for Bus {
        fn write(&self, address: Address, offset: u16, value: u32) {
            let mut registers = self.registers.borrow_mut();
            let command = registers[&(address.device, address.function, COMMAND)].0;
            if offset == COMMAND {
                assert_eq!(value >> 16, 0, "status bits");
                self.commands.borrow_mut().push((address.device, value));
            } else {
                assert!((BARS..BARS + 24).contains(&offset));
                assert_eq!(command & 7, 0, "the device decodes while it is sized");
            }
            if let Some((now, writable)) =
                registers.get_mut(&(address.device, address.function, offset))
            {
                *now = *now & !*writable | value & *writable;
            }
        }
    }
    const NONE: (u32, u32) = (0, 0);
    fn port(size: u32) -> (u32, u32) {
        (1, !(size - 1))
    }
    fn small(size: u32) -> (u32, u32) {
        (0, !(size - 1))
    }
    fn run(bus: &Bus, ports: (u64, u64), memory: (u64, u64)) -> Report {
        assign(
            bus,
            2,
            5,
            &mut Window::new(ports.0, ports.1),
            &mut Window::new(memory.0, memory.1),
        )
    }
    const PORT_WINDOW: (u64, u64) = (0x1000, 0x1_0000);
    const MEMORY_WINDOW: (u64, u64) = (0x4000_0000, 0x8000_0000);

    #[test]
    fn functions_get_aligned_separate_addresses_and_decode_them() {
        let bus = Bus::default();
        bus.add(0, 0, 0, &[]);
        // A transitional VirtIO disk: ports, a small table and a 64-bit
        // prefetchable range.
        let wide = (0xc, !0x3fff);
        let disk = [port(0x80), small(0x1000), NONE, NONE, wide, (0, u32::MAX)];
        bus.add(1, 0, 0, &disk);
        // The upper half of a port register may be fixed at zero.
        bus.add(3, 0, 0x80, &[(1, 0xffe0), small(0x100_0000)]);
        bus.add(3, 2, 0, &[port(4), small(16)]);
        // Without the bit in function 0, there are no others.
        bus.add(4, 0, 0, &[]);
        bus.add(4, 1, 0, &[port(0x80)]);
        let report = run(&bus, PORT_WINDOW, MEMORY_WINDOW);
        let expected = Report {
            assigned: 5,
            refused: 0,
            bridges: 0,
        };
        assert_eq!(report, expected);
        let bars = |device, function| {
            let address = Address {
                segment: 2,
                bus: 5,
                device,
                function,
            };
            pci_bus::Function::read(&bus, address).unwrap().bars
        };
        let memory = |base, wide| {
            Some(Bar::Memory {
                base,
                wide,
                prefetch: wide,
            })
        };
        let disk = bars(1, 0);
        assert_eq!(disk[0], Some(Bar::Io { base: 0x1000 }));
        assert_eq!(disk[0].unwrap().ports(32, 32), Some(0x1000));
        assert_eq!(disk[1], memory(0x4000_0000, false));
        assert_eq!(disk[2..4], [None; 2]);
        assert_eq!(disk[4..], [memory(0x4000_4000, true), None]);
        assert_eq!(bars(3, 0)[0], Some(Bar::Io { base: 0x1080 }));
        assert_eq!(bars(3, 0)[1], memory(0x4100_0000, false));
        assert_eq!(bars(3, 2)[0], Some(Bar::Io { base: 0x10a0 }));
        assert_eq!(bars(3, 2)[1], memory(0x4200_0000, false));
        // Bit 10 was set and stays. Nothing may start transfers.
        assert_eq!(bus.get(0, 0, COMMAND) & 0xffff, 0x400);
        assert_eq!(bus.get(1, 0, COMMAND) & 0xffff, 0x403);
        assert_eq!(bus.get(4, 1, COMMAND) & 0xffff, 0x404);
        assert!(
            bus.commands
                .borrow()
                .iter()
                .all(|(_, value)| value & 4 == 0)
        );
    }

    #[test]
    fn what_does_not_fit_stays_off() {
        let bus = Bus::default();
        bus.add(1, 0, 0, &[port(0x20), small(0x2000)]);
        bus.add(2, 0, 0, &[small(0x1000)]);
        // The first fits in both windows, and takes all of the memory.
        let report = run(&bus, PORT_WINDOW, (0x2000, 0x4000));
        assert_eq!((report.assigned, report.refused), (1, 1));
        assert_eq!(bus.get(1, 0, COMMAND) & 7, 3);
        assert_eq!(bus.get(2, 0, COMMAND) & 7, 0);
        // An empty window, a kind of register that no longer exists, a wide
        // register without its second half, and one without a size.
        for bars in [
            &[port(0x20)][..],
            &[(2, !0xfff)],
            &[NONE, NONE, NONE, NONE, NONE, (4, !0xfff)],
            &[(8, 0)],
        ] {
            let bus = Bus::default();
            bus.add(1, 0, 0, bars);
            let report = run(&bus, (0, 0), MEMORY_WINDOW);
            assert_eq!((report.assigned, report.refused), (0, 1));
            assert_eq!(bus.get(1, 0, COMMAND) & 7, 0);
        }
    }

    #[test]
    fn bridges_keep_their_settings() {
        let bus = Bus::default();
        bus.add(1, 0, 1, &[small(0x1000)]);
        let report = run(&bus, PORT_WINDOW, MEMORY_WINDOW);
        assert_eq!((report.assigned, report.bridges), (0, 1));
        assert!(bus.commands.borrow().is_empty());
        assert_eq!(bus.get(1, 0, BARS), 0);
    }

    #[test]
    fn windows_never_give_out_zero_or_pass_their_end() {
        let mut window = Window::new(0, 0x3000);
        assert_eq!(window.take(0x1000), Some(0x1000));
        assert_eq!(window.take(0x1000), Some(0x2000));
        assert_eq!(window.take(16), None);
        let mut window = Window::new(0xffff_f000, u64::MAX);
        assert_eq!(window.take(0x1000), Some(0xffff_f000));
        assert_eq!(window.take(16), None);
        assert_eq!(Window::new(1 << 63, u64::MAX).take(1 << 63), None);
    }
}
