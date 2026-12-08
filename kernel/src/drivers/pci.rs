//! PCI configuration mechanism 1 for the boot CPU's i440fx bus 0.
//! Enumerate only firmware-assigned resources; do not relocate or size BARs.
use crate::arch::{in32, out16, out32};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Function {
    pub(crate) device: u8,
    pub(crate) function: u8,
}
impl Function {
    fn select(self, offset: u8) {
        let address = 0x8000_0000
            | (u32::from(self.device) << 11)
            | (u32::from(self.function) << 8)
            | u32::from(offset & 0xfc);
        // Sole CPU, no interrupts or other configuration owner.
        unsafe { out32(0xcf8, address) };
    }
    pub(crate) fn read(self, offset: u8) -> u32 {
        self.select(offset);
        unsafe { in32(0xcfc) }
    }
    pub(crate) fn command(self) -> u16 {
        self.read(4) as u16
    }
    pub(crate) fn set_command(self, value: u16) {
        self.select(4);
        // The upper word is PCI status, containing write-one-to-clear bits.
        unsafe { out16(0xcfc, value) };
    }
}

pub(crate) fn functions() -> impl Iterator<Item = Function> {
    (0..32)
        .flat_map(|dev| {
            let first = Function {
                device: dev,
                function: 0,
            };
            let count = if first.read(0) as u16 == 0xffff {
                0
            } else if first.read(0x0c) & (1 << 23) != 0 {
                8
            } else {
                1
            };
            (0..count).map(move |function| Function {
                device: dev,
                function,
            })
        })
        .filter(|function| function.read(0) as u16 != 0xffff)
}

pub(crate) fn find(vendor: u16, device: u16, class: u16) -> Option<Function> {
    let id = u32::from(vendor) | (u32::from(device) << 16);
    functions().find(|found| found.read(0) == id && found.read(8) >> 16 == u32::from(class))
}
