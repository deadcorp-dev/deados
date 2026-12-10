//! QEMU Standard VGA's documented Bochs VBE DISPI mode registers.
//! Only the known PCI adapter and immutable firmware-assigned LFB are used.
//! No display BAR relocation or firmware calls are performed at runtime.
use crate::arch::{in16, out16};
use deados_bootinfo::Framebuffer;

const MODES: [(u32, u32); 5] = [
    (800, 600),
    (1024, 768),
    (1280, 720),
    (1280, 800),
    (1280, 1024),
];

#[derive(Clone, Copy)]
pub(crate) struct Bochs {
    bytes: u64,
    pci: super::pci::Record,
}
fn read(index: u16) -> u16 {
    unsafe {
        out16(0x1ce, index);
        in16(0x1cf)
    }
}
fn write(index: u16, value: u16) {
    unsafe {
        out16(0x1ce, index);
        out16(0x1cf, value);
    }
}
impl Bochs {
    // Firmware boot has already selected a 32-bpp, linear framebuffer.
    // Accept only its matching standard VGA function on the owned PC bus.
    pub(crate) fn probe(mode: Framebuffer, inventory: &super::pci::Inventory) -> Option<Self> {
        let pci = inventory.find(0x1234, 0x1111, 0x0300)?;
        if !matches!(pci.bars[0], Some(super::pci::Bar::Memory { base, wide: false, .. }) if base == mode.address)
            || inventory.function(pci).command() & 2 == 0 {
            return None;
        }
        if !matches!(read(0), 0xb0c4 | 0xb0c5)
            || read(4) & 0x41 != 0x41
            || u32::from(read(1)) != mode.width
            || u32::from(read(2)) != mode.height
            || read(3) != 32
            || read(8) != 0
            || read(9) != 0
            || u32::from(read(6)) * 4 != mode.pitch
            || mode.pitch != mode.width * 4
            || !MODES.contains(&(mode.width, mode.height))
        {
            return None;
        }
        let vram = u64::from(read(10)) * 65536;
        if vram < mode.bytes() {
            return None;
        }
        // Bound our mapping to known modes, not all VRAM.
        let bytes = MODES
            .iter()
            .map(|&(w, h)| u64::from(w) * u64::from(h) * 4)
            .filter(|&n| n <= vram)
            .max()?;
        if mode.address.checked_add(bytes)? > 1 << 32 {
            return None;
        }
        Some(Self { bytes, pci })
    }

    pub(crate) fn pci(self) -> super::pci::Record { self.pci }

    pub(crate) fn bytes(self) -> u64 {
        self.bytes
    }
    pub(crate) fn mode(self, index: usize) -> Option<(u32, u32)> {
        MODES
            .iter()
            .copied()
            .filter(|&(w, h)| u64::from(w) * u64::from(h) * 4 <= self.bytes)
            .nth(index)
    }
    pub(crate) fn supports(self, width: u32, height: u32) -> bool {
        MODES.contains(&(width, height)) && u64::from(width) * u64::from(height) * 4 <= self.bytes
    }
    pub(crate) fn program(self, width: u32, height: u32) -> bool {
        if !self.supports(width, height) {
            return false;
        }
        write(4, 0); // disable extensions before changing geometry
        write(1, width as u16);
        write(2, height as u16);
        write(3, 32);
        write(5, 0); // bank
        write(6, width as u16);
        write(8, 0);
        write(9, 0);
        write(4, 0x41); // enable linear framebuffer; clear the new mode
        read(4) & 0x41 == 0x41
            && u32::from(read(1)) == width
            && u32::from(read(2)) == height
            && read(3) == 32
            && u32::from(read(6)) == width
            && read(8) == 0
            && read(9) == 0
    }
}
