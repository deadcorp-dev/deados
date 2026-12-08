//! Exclusive boot-framebuffer mapping and scanout. Drawing policy stays in GDI.
use super::bochs::Bochs;
use deados_bootinfo::Framebuffer;
pub(crate) struct Display {
    mode: Framebuffer,
    bochs: Option<Bochs>,
}
impl Display {
    /// Init retains sole ownership of the bootloader's actual device aperture,
    /// disjoint from all RAM owners, and permits changing its bootstrap PTEs.
    pub(crate) unsafe fn claim(mode: Framebuffer, bochs: Option<Bochs>) -> Self {
        unsafe {
            crate::arch::map_mmio(
                mode.address,
                mode.address + bochs.map_or(mode.bytes(), Bochs::bytes),
            );
        }
        Self { mode, bochs }
    }
    pub(crate) fn dimensions(&self) -> (u32, u32) {
        (self.mode.width, self.mode.height)
    }
    pub(crate) fn enum_mode(&self, index: usize) -> Option<(u32, u32)> {
        match self.bochs {
            Some(adapter) => adapter.mode(index),
            None => (index == 0).then(|| self.dimensions()),
        }
    }
    pub(crate) fn supports(&self, width: u32, height: u32) -> bool {
        self.dimensions() == (width, height)
            || self.bochs.is_some_and(|a| a.supports(width, height))
    }
    pub(crate) fn change_mode(&mut self, width: u32, height: u32) -> bool {
        if self.dimensions() == (width, height) {
            return true;
        }
        let Some(adapter) = self.bochs else {
            return false;
        };
        if !adapter.supports(width, height) {
            return false;
        }
        if !adapter.program(width, height) {
            // Keep the old geometry unless the hardware confirms the new one.
            assert!(
                adapter.program(self.mode.width, self.mode.height),
                "restore display mode"
            );
            return false;
        }
        self.mode.width = width;
        self.mode.height = height;
        self.mode.pitch = width * 4;
        true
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
