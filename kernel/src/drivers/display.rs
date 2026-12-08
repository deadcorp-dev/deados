//! Exclusive boot-framebuffer mapping and scanout. Drawing policy stays in GDI.
use super::bochs::Bochs;
use deados_bootinfo::Framebuffer;
// Maximum supported QEMU mode. Firmware-only larger modes retain correct
// single-layer scanout without this change-detection cache.
const CACHE_PIXELS: usize = 1280 * 1024;
static mut SCANOUT_CACHE: [u32; CACHE_PIXELS] = [0; CACHE_PIXELS];

pub(crate) struct Display {
    mode: Framebuffer,
    bochs: Option<Bochs>,
    cache: &'static mut [u32],
    cache_valid: bool,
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
        // SAFETY: boot transfers this disjoint RAM backing once alongside
        // the sole device owner. The cache is never exposed to processes.
        let cache = unsafe { &mut *(&raw mut SCANOUT_CACHE) };
        Self {
            mode,
            bochs,
            cache,
            cache_valid: false,
        }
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
        // Programming (or rolling back) the device may clear its VRAM.
        // Do not trust retained pixels until the next complete frame.
        self.cache_valid = false;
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
    fn cache_fits(&self) -> bool {
        self.mode.width as usize * self.mode.height as usize <= self.cache.len()
    }
    pub(crate) fn pixel(&mut self, x: u32, y: u32, bgrx: u32) {
        self.write_pixels(x, y, core::slice::from_ref(&bgrx));
    }
    fn write_pixels(&mut self, x: u32, y: u32, pixels: &[u32]) {
        if x >= self.mode.width || y >= self.mode.height {
            return;
        }
        let count = pixels.len().min((self.mode.width - x) as usize);
        let row = y as usize * self.mode.width as usize + x as usize;
        let address = (self.mode.address
            + u64::from(y) * u64::from(self.mode.pitch)
            + u64::from(x) * 4) as *mut u32;
        if self.cache_fits() {
            let old = &mut self.cache[row..row + count];
            for (i, (&new, previous)) in pixels[..count].iter().zip(old.iter_mut()).enumerate() {
                let new = new & 0x00ff_ffff;
                if !self.cache_valid || *previous != new {
                    // SAFETY: the bounded mode and span keep all writes
                    // aligned inside the owned framebuffer aperture.
                    unsafe {
                        address.add(i).write_volatile(new);
                    }
                    *previous = new;
                }
            }
        } else {
            for (i, &pixel) in pixels[..count].iter().enumerate() {
                unsafe {
                    address.add(i).write_volatile(pixel & 0x00ff_ffff);
                }
            }
        }
    }
    pub(crate) fn clear(&mut self, bgrx: u32) {
        let row = [bgrx; 8192];
        let width = self.mode.width as usize;
        for y in 0..self.mode.height {
            self.write_pixels(0, y, &row[..width]);
        }
        self.cache_valid = self.cache_fits();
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
        if self.cache_valid {
            return Some(self.cache[y as usize * self.mode.width as usize + x as usize]);
        }
        let offset = u64::from(y) * u64::from(self.mode.pitch) + u64::from(x) * 4;
        // SAFETY: the display owner retains this bounded, aligned MMIO mapping.
        Some(unsafe { ((self.mode.address + offset) as *const u32).read_volatile() } & 0x00ff_ffff)
    }
    fn write(&mut self, x: u32, y: u32, bgrx: u32) {
        self.pixel(x, y, bgrx);
    }
    fn write_row(&mut self, x: u32, y: u32, pixels: &[u32]) {
        self.write_pixels(x, y, pixels);
    }
    fn finish_frame(&mut self) {
        self.cache_valid = self.cache_fits();
    }
}
