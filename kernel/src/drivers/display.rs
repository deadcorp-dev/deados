//! Exclusive boot-framebuffer mapping and scanout. Drawing policy stays in GDI.
use deados_bootinfo::Framebuffer;
pub(crate) struct Display {
    mode: Framebuffer,
}
impl Display {
    /// Init retains sole ownership of the bootloader's actual device aperture,
    /// disjoint from all RAM owners, and permits changing its bootstrap PTEs.
    pub(crate) unsafe fn claim(mode: Framebuffer) -> Self {
        unsafe {
            crate::arch::map_mmio(mode.address, mode.end());
        }
        Self { mode }
    }
    pub(crate) fn dimensions(&self) -> (u32, u32) {
        (self.mode.width, self.mode.height)
    }
    pub(crate) fn pixel(&mut self, x: u32, y: u32, bgrx: u32) {
        if x >= self.mode.width || y >= self.mode.height {
            return;
        }
        let offset = u64::from(y) * u64::from(self.mode.pitch) + u64::from(x) * 4;
        // SAFETY: the validated geometry bounds this aligned write within the
        // permanently mapped aperture. This driver has its only mutable owner.
        unsafe {
            ((self.mode.address + offset) as *mut u32).write_volatile(bgrx & 0x00ff_ffff);
        }
    }
    pub(crate) fn clear(&mut self, bgrx: u32) {
        for y in 0..self.mode.height {
            for x in 0..self.mode.width {
                self.pixel(x, y, bgrx);
            }
        }
    }
}
impl deados_kernel::win32k::gdi::Pixels for Display {
    fn dimensions(&self) -> (u32, u32) {
        self.dimensions()
    }
    fn read(&self, x: u32, y: u32) -> Option<u32> {
        if x >= self.mode.width || y >= self.mode.height {
            return None;
        }
        let offset = u64::from(y) * u64::from(self.mode.pitch) + u64::from(x) * 4;
        // SAFETY: the display owner retains this bounded, aligned MMIO mapping.
        Some(unsafe { ((self.mode.address + offset) as *const u32).read_volatile() } & 0x00ff_ffff)
    }
    fn write(&mut self, x: u32, y: u32, bgrx: u32) {
        self.pixel(x, y, bgrx);
    }
}
