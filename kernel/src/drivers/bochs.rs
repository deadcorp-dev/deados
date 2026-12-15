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
    scaled_output: (u32, u32),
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
    // Match the exact device and aperture before accessing DISPI registers.
    fn active(
        mode: Framebuffer,
        inventory: &super::pci::Inventory,
    ) -> Option<(super::pci::Record, u16)> {
        let pci = inventory.find(0x1234, 0x1111, 0x0300)?;
        if mode.rgb
            || !matches!(pci.bars[0], Some(super::pci::Bar::Memory { base, wide: false, .. }) if base == mode.address)
            || inventory.function(pci).command() & 2 == 0
        {
            return None;
        }
        let revision = read(0);
        if !matches!(revision, 0xb0c4 | 0xb0c5)
            || read(4) & 0x41 != 0x41
            || u32::from(read(2)) != mode.height
            || read(3) != 32
            || read(8) != 0
            || read(9) != 0
        {
            return None;
        }
        Some((pci, revision))
    }

    /// Some GOP modes describe the requested width even when DISPI rounded
    /// both visible and virtual width down to an eight-pixel boundary. Use
    /// the smaller verified extent even for fixed, firmware-only scanout.
    pub(crate) fn scanout(mut mode: Framebuffer, inventory: &super::pci::Inventory) -> Framebuffer {
        if mode.width % 8 != 0
            && mode.pitch == mode.width * 4
            && Self::active(mode, inventory).is_some()
        {
            let width = u32::from(read(1));
            if width >= 640 && width == mode.width & !7 && u32::from(read(6)) == width {
                mode.width = width;
                mode.pitch = width * 4;
            }
        }
        mode
    }

    pub(crate) fn probe(
        mode: Framebuffer,
        inventory: &super::pci::Inventory,
        desktop: Option<(u32, u32)>,
    ) -> Option<Self> {
        let (pci, revision) = Self::active(mode, inventory)?;
        if u32::from(read(1)) != mode.width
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
        // A scaled boot must retain the active timing while the boot
        // console owns scanout. Otherwise use the nearest DISPI mode.
        let scaled_output = if desktop == Some((1366, 768)) || bytes < 1360 * 768 * 4 {
            (mode.width, mode.height)
        } else {
            (1360, 768)
        };
        Some(Self {
            bytes,
            pci,
            scaled_output,
        })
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
            .chain(core::iter::once((1366, 768)))
            .nth(index)?;
        Layout::new(width, height, width as usize * 4, Format::Bgrx).ok()
    }
    fn target(&self, source: Layout) -> Layout {
        if source.dimensions() == (1366, 768) {
            let (w, h) = self.scaled_output;
            Layout::new(w, h, w as usize * 4, Format::Bgrx).unwrap()
        } else {
            source
        }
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
