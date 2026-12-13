//! QEMU Standard VGA's documented Bochs VBE DISPI mode registers.
//! Only the known PCI adapter and immutable firmware-assigned LFB are used.
//! No display BAR relocation or firmware calls are performed at runtime.
use crate::arch::{in16, out16};
use deados_bootinfo::Framebuffer;

use deados_kernel::graphics::{
    adapter::{Adapter, Kind, Miniport},
    surface::{Format, Layout},
};

const MODES: [(u32, u32); 9] = [
    (800, 600),
    (1024, 768),
    (1280, 720),
    (1280, 800),
    (1280, 1024),
    (1360, 768),
    (1440, 900),
    (1600, 900),
    (1920, 1080),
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
            || inventory.function(pci).command() & 2 == 0
        {
            return None;
        }
        let revision = read(0);
        if !matches!(revision, 0xb0c4 | 0xb0c5)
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
        // VIDEO_MEMORY_64K is defined from DISPI ID5. On ID4 use
        // only complete virtual rows at the verified boot stride.
        let vram = if revision == 0xb0c5 {
            u64::from(read(10)) * 65536
        } else {
            u64::from(read(7)) * u64::from(mode.pitch)
        };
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

    pub(crate) fn pci(self) -> super::pci::Record {
        self.pci
    }

    pub(crate) fn bytes(self) -> u64 {
        self.bytes
    }
    fn supports(self, width: u32, height: u32) -> bool {
        MODES.contains(&(width, height)) && u64::from(width) * u64::from(height) * 4 <= self.bytes
    }
}

impl Miniport for Bochs {
    fn adapter(&self) -> Adapter {
        Adapter {
            kind: Kind::StandardVga,
            framebuffer_bytes: self.bytes,
        }
    }
    fn mode(&self, index: usize) -> Option<Layout> {
        let (width, height) = MODES
            .iter()
            .copied()
            .filter(|&(w, h)| u64::from(w) * u64::from(h) * 4 <= self.bytes)
            .nth(index)?;
        Layout::new(width, height, width as usize * 4, Format::Bgrx).ok()
    }
    fn program(&mut self, mode: Layout) -> bool {
        let (width, height) = mode.dimensions();
        if !self.supports(width, height)
            || mode.pitch() != width as usize * 4
            || mode.format() != Format::Bgrx
        {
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
