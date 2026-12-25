//! PCI configuration through the ECAM windows that the platform describes.
//! Conventional mechanism 1 remains available for uncovered segment zero of
//! a PC. Every driver access remains on the stopped BSP I/O lane.
#[cfg(target_arch = "x86_64")]
mod acpi;
#[cfg(target_arch = "riscv64")]
mod tree;
use crate::{
    arch::{in32, out8, out16, out32},
    drivers::hal::MmioMapping,
};
pub(crate) use deados_kernel::drivers::pci_bus::{Bar, Function as Record};
use deados_kernel::drivers::{
    acpi::mcfg::{self, Allocation},
    pci_bus::{Address, Configuration},
};

#[derive(Clone, Copy, Debug)]
enum Transport {
    Ports(Address),
    Ecam(u64), // permanent, checked function-sized MMIO mapping
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Function(Transport);
impl Function {
    pub(crate) fn read(self, offset: u16) -> u32 {
        match self.0 {
            Transport::Ports(address) => {
                let Some(select) = address.mechanism1(offset) else {
                    return u32::MAX;
                };
                unsafe {
                    out32(0xcf8, select);
                    in32(0xcfc)
                }
            }
            Transport::Ecam(base) => {
                if offset > 0xffc || offset & 3 != 0 {
                    return u32::MAX;
                }
                assert_boot_root();
                unsafe { ((base + u64::from(offset)) as *const u32).read_volatile() }
            }
        }
    }
    pub(crate) fn read16(self, offset: u16) -> Option<u16> {
        if offset & 1 != 0 || offset > 0xffe {
            return None;
        }
        if matches!(self.0, Transport::Ports(_)) && offset > 0xfe {
            return None;
        }
        Some((self.read(offset & !3) >> ((offset & 2) * 8)) as u16)
    }
    /// SAFETY: the stopped BSP owns this configuration byte. Do not
    /// overwrite adjacent firmware semaphores with a wider access.
    pub(crate) unsafe fn write8(self, offset: u16, value: u8) -> Option<()> {
        if offset > 0xfff { return None; }
        match self.0 {
            Transport::Ports(address) => unsafe {
                out32(0xcf8, address.mechanism1(offset & !3)?);
                out8(0xcfc + (offset & 3), value);
            },
            Transport::Ecam(base) => {
                assert_boot_root();
                unsafe { ((base + u64::from(offset)) as *mut u8).write_volatile(value) };
            }
        }
        Some(())
    }
    /// SAFETY: exclusive PCI configuration owner on the stopped BSP;
    /// caller understands this register's write and W1C semantics.
    pub(crate) unsafe fn write16(self, offset: u16, value: u16) -> Option<()> {
        if offset & 1 != 0 || offset > 0xffe {
            return None;
        }
        match self.0 {
            Transport::Ports(address) => unsafe {
                out32(0xcf8, address.mechanism1(offset & !3)?);
                out16(0xcfc + (offset & 2), value);
            },
            Transport::Ecam(base) => {
                assert_boot_root();
                unsafe { ((base + u64::from(offset)) as *mut u16).write_volatile(value) };
            }
        }
        Some(())
    }
    /// SAFETY: as for write16; the caller owns the entire register.
    pub(crate) unsafe fn write32(self, offset: u16, value: u32) -> Option<()> {
        if offset & 3 != 0 || offset > 0xffc {
            return None;
        }
        match self.0 {
            Transport::Ports(address) => unsafe {
                out32(0xcf8, address.mechanism1(offset)?);
                out32(0xcfc, value);
            },
            Transport::Ecam(base) => {
                assert_boot_root();
                unsafe { ((base + u64::from(offset)) as *mut u32).write_volatile(value) };
            }
        }
        Some(())
    }
    pub(crate) fn command(self) -> u16 {
        self.read(4) as u16
    }
    pub(crate) fn set_command(self, value: u16) {
        // A word write does not corrupt the adjacent W1C PCI status word.
        match self.0 {
            Transport::Ports(address) => unsafe {
                out32(0xcf8, address.mechanism1(4).expect("valid legacy function"));
                out16(0xcfc, value);
            },
            Transport::Ecam(base) => {
                assert_boot_root();
                unsafe { ((base + 4) as *mut u16).write_volatile(value) };
            }
        }
    }
}
/// Every RISC-V root has the kernel's device mappings.
#[cfg(target_arch = "riscv64")]
fn assert_boot_root() {}
#[cfg(target_arch = "x86_64")]
fn assert_boot_root() {
    assert_eq!(
        crate::arch::physical::current_root(),
        crate::arch::physical::boot_root()
    );
}

struct Window {
    allocation: Allocation,
    mapping: MmioMapping,
}
struct Config {
    windows: [Option<Window>; mcfg::CAPACITY],
}
impl Config {
    fn function(&self, address: Address) -> Option<Function> {
        if let Some(window) = self
            .windows
            .iter()
            .flatten()
            .find(|w| w.allocation.contains(address))
        {
            let offset = window.allocation.offset(address, 0, 4)?;
            // Prove the full function range before lending the base to a
            // stopped-lane driver. The boot aperture itself is permanent.
            window
                .mapping
                .register_address(offset.checked_add(0xffc)?, 4)?;
            return Some(Function(Transport::Ecam(
                window.mapping.register_address(offset, 4)?,
            )));
        }
        // Only a PC has these two ports.
        address
            .mechanism1(0)
            .filter(|_| cfg!(target_arch = "x86_64"))?;
        Some(Function(Transport::Ports(address)))
    }
}
impl Configuration for Config {
    fn read(&self, address: Address, offset: u16) -> u32 {
        self.function(address).map_or(u32::MAX, |f| f.read(offset))
    }
    fn extended(&self, address: Address) -> bool {
        self.function(address)
            .is_some_and(|f| matches!(f.0, Transport::Ecam(_)))
    }
}

pub(crate) const CAPACITY: usize = 252;
pub(crate) struct Inventory {
    entries: [Option<Record>; CAPACITY],
    pub(crate) dropped: usize,
    config: Config,
}
impl Inventory {
    pub(crate) fn records(&self) -> impl Iterator<Item = Record> + '_ {
        self.entries.iter().flatten().copied()
    }
    pub(crate) fn find(&self, vendor: u16, device: u16, class: u16) -> Option<Record> {
        self.records()
            .find(|found| found.matches(vendor, device, class))
    }
    pub(crate) fn function(&self, record: Record) -> Function {
        self.config
            .function(record.address)
            .expect("enumerated PCI function")
    }
}
