//! A draw with color views beyond slot zero holds the borrowed target
//! slices only until it returns. Each pass gets the same original depth
//! and stencil. Keep earlier colors private until the last pass succeeds.
use super::*;
use alloc::vec::Vec;

pub(super) struct Multiple<'a> {
    stats: &'a mut frame::Stats,
    planes: &'a mut Vec<u32>,
    slots: u32,
    triangles: Vec<([Registers; 3], [Screen; 3])>,
}

impl<'a> Multiple<'a> {
    pub(super) fn new(
        r: &Raster<'_>,
        stats: &'a mut frame::Stats,
        planes: &'a mut Vec<u32>,
    ) -> Option<Self> {
        let ps = r.ps?;
        if ps.textures != 0 || !crate::graphics_api::frame::available() {
            return None;
        }
        let mut slots = r.active_targets;
        for i in active_registers(r.active_targets) {
            let (desc, _) = r.targets[i].as_ref()?;
            let format = Color8::view(desc.format)?;
            if r.output
                .blend(i)
                .is_some_and(|b| b.mask & format.mask() == 0)
            {
                slots &= !(1 << i);
                continue;
            }
            let (_, factor) = ps.frame_colors(Some(i), &[ZERO; 3], &r.pc)?;
            if factor.is_some() && !crate::graphics_api::frame::color_product() {
                return None;
            }
        }
        (slots != 0).then_some(Self {
            stats,
            planes,
            slots,
            triangles: Vec::new(),
        })
    }

    pub(super) fn push(&mut self, v: [Registers; 3], screen: [Screen; 3]) -> bool {
        if self.triangles.len() >= batch::REPLAY_VERTICES / 3
            || self.triangles.try_reserve(1).is_err()
        {
            return false;
        }
        self.triangles.push((v, screen));
        true
    }

    pub(super) fn replay(self, r: &mut Raster<'_>) {
        if !self.triangles.is_empty() {
            self.stats.replays += 1;
        }
        for (tri, _) in self.triangles {
            r.fill(tri, [true; 3]);
        }
    }

    pub(super) fn finish(mut self, r: &mut Raster<'_>) {
        if !self.triangles.is_empty() && self.render(r).is_none() {
            self.replay(r);
        }
    }

    fn render(&mut self, r: &mut Raster<'_>) -> Option<()> {
        let mut colors = Vec::new();
        let mut slots = active_registers(self.slots).peekable();
        while let Some(i) = slots.next() {
            let mut surface = frame::Frame::new(
                r,
                Some(i),
                self.planes,
                &mut [None, None],
                self.stats,
                None,
                None,
            )?;
            for (v, screen) in &self.triangles {
                if !surface.push(r, v, *screen) {
                    return None;
                }
            }
            let (desc, pixels) = r.targets[i].as_mut()?;
            if slots.peek().is_none() {
                let depth = r.depth.as_mut().map(|(_, z)| &mut z[..]);
                if !surface.resolve(*desc, pixels, depth, self.planes, self.stats) {
                    return None;
                }
            } else {
                let count = desc.width as usize * desc.height as usize;
                let mut color = Vec::new();
                color.try_reserve_exact(count).ok()?;
                color.resize(count, 0);
                if !surface.read_color(&mut color, self.stats) {
                    return None;
                }
                colors.try_reserve(1).ok()?;
                colors.push((i, Color8::view(desc.format)?, color));
            }
        }
        // The views are pinned for this draw. Commit cannot allocate or fail.
        for (i, format, color) in colors {
            let (_, pixels) = r.targets[i].as_mut().unwrap();
            format.store_bgra(pixels, &color);
        }
        Some(())
    }
}
