//! One immutable texture binding per block, scoped to a single dispatch.
//! No cache survives a resource update or a change of view.
use super::TextureSource;
use alloc::vec::Vec;
use deados_softgl::CoverageSource;

#[derive(Default)]
pub(super) struct Block {
    key: Option<[u32; 4]>,
    pixels: Vec<u32>,
    reported_fallback: bool,
}

impl Block {
    pub(super) fn read(
        &mut self,
        device: &mut CoverageSource,
        remaining: &mut usize,
        source: TextureSource<'_>,
        [x, y, slice, mip]: [u32; 4],
    ) -> Option<u32> {
        let desc = source.desc;
        if slice >= desc.slices || mip >= desc.mips {
            return Some(0);
        }
        let level = desc.level(mip);
        if x >= level.width || y >= level.height {
            return Some(0);
        }
        if !device.accepts_fetch() {
            if !self.reported_fallback && desc.compressed() {
                crate::graphics_api::coverage::report_block_fetch(false);
                self.reported_fallback = true;
            }
            return None;
        }
        let key = [x & !15, y & !15, slice, mip];
        if self.key != Some(key) {
            *remaining = remaining.checked_sub(1)?;
            self.key = None;
            if self.pixels.is_empty() {
                self.pixels.try_reserve_exact(4096).ok()?;
                self.pixels.resize(4096, 0);
            }
            let pixels = &source.pixels(slice as usize)[desc.offset_pixels(mip)..];
            let mut texels = [0; 256];
            let count = (level.width - key[0]).min(16) as usize;
            for row in 0..(level.height - key[1]).min(16) {
                let start = ((key[1] + row) * level.width + key[0]) as usize;
                let dst = row as usize * 16;
                texels[dst..dst + count].copy_from_slice(&pixels[start..start + count]);
            }
            let completed = device.fetch(&texels, &mut self.pixels);
            if desc.compressed() {
                crate::graphics_api::coverage::report_block_fetch(completed.is_some());
                self.reported_fallback = completed.is_none();
            }
            completed?;
            self.key = Some(key);
        }
        Some(self.pixels[((y & 15) * 64 + (x & 15)) as usize])
    }
}
