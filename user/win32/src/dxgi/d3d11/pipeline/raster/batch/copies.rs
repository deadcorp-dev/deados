//! Retain the output of an ordered draw through a chain of color copies.
//! A batch owns either its replayable draws or these completed images.
//! Every borrow of resource pixels after the chain goes through resolve.
use super::*;
use deados_abi::graphics::frame as f;

pub(super) struct Color {
    pub(super) resource: Slot<Resource>,
    pub(super) surface: frame::Surface,
    count: usize,
}

impl Color {
    // SAFETY: the caller holds a reference to this unmapped resource.
    unsafe fn new(resource: *mut Resource, surface: frame::Surface, count: usize) -> Self {
        let mut slot = Slot::default();
        unsafe { slot.set(resource) };
        Self {
            resource: slot,
            surface,
            count,
        }
    }

    fn resolve(self, planes: &mut [u32], stats: &mut frame::Stats) -> bool {
        // The context pin keeps the allocation alive even when the last
        // COM reference is gone. No other owner can observe an orphan.
        let resource = unsafe { &*self.resource.0 };
        if resource.only_copy_pin() {
            return true;
        }
        let color = &mut planes[..self.count];
        if !self.surface.read(color, stats) {
            return false;
        }
        // The context resolves copies before exposing or borrowing storage.
        unsafe { resource.store_color(color) };
        true
    }
}

impl Batch {
    pub(super) fn resolve_copies(&mut self) -> Option<()> {
        for color in self.colors.drain(..) {
            if !color.resolve(&mut self.planes, &mut self.stats) {
                return None;
            }
        }
        Some(())
    }

    pub(in crate::dxgi::d3d11) fn resolve_copy(&mut self, resource: *mut Resource) -> bool {
        let Some(i) = self.colors.iter().position(|c| c.resource.0 == resource) else {
            return true;
        };
        self.colors
            .swap_remove(i)
            .resolve(&mut self.planes, &mut self.stats)
    }

    // SAFETY: the pipeline pins the current view and depth. Move the
    // surface only after committing Z and stencil to their own resource.
    unsafe fn retain_source(
        &mut self,
        s: &Pipeline,
        src: *mut Resource,
        count: usize,
    ) -> Option<usize> {
        if let Some(i) = self.colors.iter().position(|c| c.resource.0 == src) {
            return Some(i);
        }
        let frame = self.ordered.as_mut()?;
        if self.saved.is_empty() || unsafe { s.targets[0].0.as_ref()? }.resource != src {
            return None;
        }
        if !frame.stage(&mut self.stats) {
            return None;
        }
        let depth = match unsafe { s.depth.0.as_ref() } {
            Some(view) => Some(unsafe { view.target(0)? }.1),
            None => None,
        };
        if !frame.resolve_depth(depth, &mut self.planes[count..]) {
            return None;
        }
        let surface = self.ordered.take()?.color;
        self.reset();
        debug_assert!(self.colors.is_empty());
        self.colors.push(unsafe { Color::new(src, surface, count) });
        Some(0)
    }

    /// The caller checked the boxes, subresources, device ownership and
    /// mapping state. None selects the normal synchronized memory copy.
    /// After a device copy is issued a failure must latch the device error.
    pub(in crate::dxgi::d3d11) unsafe fn copy_color(
        &mut self,
        s: &Pipeline,
        src: *mut Resource,
        dst: *mut Resource,
        rect: [u32; 4],
        at: [u32; 2],
    ) -> Option<bool> {
        if src == dst || (self.ordered.is_none() && self.colors.is_empty()) {
            return None;
        }
        let from = unsafe { (*src).copy_target()? };
        let to = unsafe { (*dst).copy_target()? };
        if from.format != to.format
            || to.width > f::MAX_SIDE
            || to.height > f::MAX_SIDE
            || !crate::graphics_api::frame::color_copy()
        {
            return None;
        }
        let count = to.width as usize * to.height as usize;
        let size = self.planes.len().max(count);
        self.planes
            .try_reserve_exact(size - self.planes.len())
            .ok()?;
        self.planes.resize(size, 0);
        self.colors.try_reserve(2).ok()?;
        let i = unsafe { self.retain_source(s, src, from.width as usize * from.height as usize)? };
        let source = &self.colors[i].surface;

        if let Some(old) = self.colors.iter().find(|c| c.resource.0 == dst) {
            if !old.surface.copy(source, rect, at)? {
                return Some(false);
            }
        } else {
            let surface = frame::Surface::new(to.width, to.height, f::DepthFormat::Float32)?;
            // A partial first write needs the original border. A full
            // overwrite and subsequent boxes need no upload.
            if rect[2..] != [to.width, to.height] {
                let pixels = &unsafe { (*dst).pixels() }[..to.words()];
                if !surface.upload(Color8::view(to.format)?, pixels, &mut self.planes[..count]) {
                    return Some(false);
                }
            }
            if !surface.copy(source, rect, at)? {
                return Some(false);
            }
            self.colors.push(unsafe { Color::new(dst, surface, count) });
        }
        self.stats.copies += 1;
        Some(true)
    }
}
