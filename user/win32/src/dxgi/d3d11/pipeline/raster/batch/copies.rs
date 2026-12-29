//! Retain the output of an ordered draw through a chain of color copies.
//! A detached streamed target may feed a subsequent texture sample.
//! Every borrow of resource pixels after the chain goes through resolve.
use super::*;
use alloc::sync::Arc;
use deados_abi::graphics::frame as f;

pub(super) struct Color {
    pub(super) resource: Slot<Resource>,
    pub(super) surface: Arc<frame::Surface>,
    level: u32,
    count: usize,
}

pub(super) struct SampleSource {
    color: Color,
    desc: TextureDesc,
}

impl SampleSource {
    // Context pins the view. A single streamed sample can use the
    // original surface only when its typed interpretation is unchanged.
    pub(super) unsafe fn binding(&self, s: &Pipeline, ps: &Program) -> Option<Option<u32>> {
        if ps.textures == 0 {
            return Some(None);
        }
        if ps.textures.count_ones() != 1 {
            return None;
        }
        let slot = ps.textures.trailing_zeros() as usize;
        let view = unsafe { s.ps_srv.slots[slot].0.as_ref()? };
        if view.resource != self.color.resource.0 {
            return Some(None);
        }
        if view.texture()?.format != self.desc.format {
            return None;
        }
        Some(Some(self.color.surface.view()))
    }
}

impl Color {
    // SAFETY: the caller holds a reference to this unmapped resource.
    unsafe fn new(
        resource: *mut Resource,
        level: u32,
        surface: Arc<frame::Surface>,
        count: usize,
    ) -> Self {
        let mut slot = Slot::default();
        unsafe { slot.set(resource) };
        Self {
            resource: slot,
            level,
            surface,
            count,
        }
    }

    fn resolve(&self, planes: &mut [u32], stats: &mut frame::Stats) -> bool {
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
        unsafe { resource.store_color(self.level, color) };
        true
    }
}

impl Batch {
    // SAFETY: the immediate context owns the old attachments and has
    // validated the replacements. The source must not remain writable.
    pub(in crate::dxgi::d3d11) unsafe fn detach_target(
        &mut self,
        s: &Pipeline,
        next: &[*mut View],
        depth: *mut View,
    ) -> Option<()> {
        if !self.streamed
            || self.previous.is_some()
            || !depth.is_null()
            || !crate::graphics_api::frame::surface_sampling()
        {
            return None;
        }
        let old = unsafe { s.targets[0].0.as_ref()? };
        let src = old.resource;
        let desc = unsafe { (*src).copy_target()? };
        if desc.bind & 8 == 0
            || !matches!(desc.format, 28 | BGRA)
            || old.texture()?.format != desc.format
            || next
                .iter()
                .any(|&v| unsafe { v.as_ref().is_some_and(|view| view.resource == src) })
        {
            return None;
        }
        // Streamed draws have already been submitted and have no depth
        // plane or CPU replay. Transfer ownership before dropping the RTV.
        let surface = self.ordered.take()?.color;
        self.reset();
        let count = desc.width as usize * desc.height as usize;
        self.previous = Some(SampleSource {
            color: unsafe { Color::new(src, 0, Arc::new(surface), count) },
            desc,
        });
        Some(())
    }

    pub(in crate::dxgi::d3d11) fn detached_only(&self) -> bool {
        self.previous.is_some() && self.ordered.is_none()
    }

    pub(in crate::dxgi::d3d11::pipeline::raster) fn needs_stage_pixels(
        &self,
        s: &Pipeline,
    ) -> bool {
        self.previous.is_some()
            && s.vs_srv
                .slots
                .iter()
                .chain(&s.gs_srv.slots)
                .any(|v| !v.0.is_null())
    }

    pub(in crate::dxgi::d3d11) fn clear_detached(&mut self, resource: *mut Resource) -> bool {
        if !self.detached_only() {
            return false;
        }
        // A whole RTV clear supersedes the only mip and slice.
        if self
            .previous
            .as_ref()
            .is_some_and(|p| p.color.resource.0 == resource)
        {
            self.previous = None;
        }
        true
    }

    pub(in crate::dxgi::d3d11::pipeline::raster) fn resolve_previous(&mut self) -> Option<()> {
        if let Some(source) = self.previous.take() {
            // The new target can be smaller than its predecessor.
            let count = source.color.count;
            if self.planes.len() < count {
                self.planes
                    .try_reserve_exact(count - self.planes.len())
                    .ok()?;
                self.planes.resize(count, 0);
            }
            source
                .color
                .resolve(&mut self.planes, &mut self.stats)
                .then_some(())?;
        }
        Some(())
    }

    pub(super) fn resolve_copies(&mut self) -> Option<()> {
        // Whole-resource copies can pin the same immutable surface in
        // several resources. A CPU boundary needs one read per generation.
        self.colors
            .sort_unstable_by_key(|c| Arc::as_ptr(&c.surface));
        let mut previous = None;
        for color in self.colors.drain(..) {
            // SAFETY: the pin remains live through this iteration.
            let resource = unsafe { &*color.resource.0 };
            if resource.only_copy_pin() {
                continue;
            }
            let key = Arc::as_ptr(&color.surface);
            let pixels = &mut self.planes[..color.count];
            if previous != Some(key) {
                if !color.surface.read(pixels, &mut self.stats) {
                    return None;
                }
                previous = Some(key);
            }
            // SAFETY: no pending level can be mapped before resolution.
            unsafe { resource.store_color(color.level, pixels) };
        }
        Some(())
    }

    pub(in crate::dxgi::d3d11) fn resolve_copy(&mut self, resource: *mut Resource) -> bool {
        if self
            .previous
            .as_ref()
            .is_some_and(|p| p.color.resource.0 == resource)
            && self.resolve_previous().is_none()
        {
            return false;
        }
        while let Some(i) = self.colors.iter().position(|c| c.resource.0 == resource) {
            if !self
                .colors
                .swap_remove(i)
                .resolve(&mut self.planes, &mut self.stats)
            {
                return false;
            }
        }
        true
    }

    // SAFETY: the pipeline pins the current view and depth. Move the
    // surface only after committing Z and stencil to their own resource.
    unsafe fn retain_source(
        &mut self,
        s: &Pipeline,
        src: *mut Resource,
        level: u32,
        count: usize,
    ) -> Option<usize> {
        if let Some(i) = self
            .colors
            .iter()
            .position(|c| c.resource.0 == src && c.level == level)
        {
            return Some(i);
        }
        // A live attachment may only donate its whole, single level.
        // Array or mip sources must already have an exact retained entry.
        unsafe { (*src).copy_target()? };
        let frame = self.ordered.as_mut()?;
        if (!self.streamed && self.saved.is_empty())
            || unsafe { s.targets[0].0.as_ref()? }.resource != src
        {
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
        self.colors
            .push(unsafe { Color::new(src, level, Arc::new(surface), count) });
        Some(0)
    }

    /// SAFETY: the context owns distinct, layout-compatible, unmapped
    /// textures. Resident levels share backing until a box changes one.
    /// The caller copies only the levels already in host storage.
    pub(in crate::dxgi::d3d11) unsafe fn share_levels(
        &mut self,
        src: *mut Resource,
        dst: *mut Resource,
        levels: u32,
        mut host_copy: impl FnMut(u32),
    ) -> Option<()> {
        if self.colors.is_empty()
            || self.previous.is_some()
            || self.ordered.is_some()
            || self.solid.is_some()
            || self.pending_color.is_some()
        {
            return None;
        }
        let (from, _) = unsafe { (*src).color_level(0)? };
        let (to, _) = unsafe { (*dst).color_level(0)? };
        if from.format != to.format || !matches!(from.format, 28 | BGRA) {
            return None;
        }
        let n = self.colors.iter().filter(|c| c.resource.0 == src).count();
        if n == 0 {
            return None;
        }
        self.colors.try_reserve(n).ok()?;
        // Everything after this point is infallible. A full overwrite
        // drops old destination pins without resolving their contents.
        self.colors.retain(|c| c.resource.0 != dst);
        let end = self.colors.len();
        for level in 0..levels {
            if let Some(c) = self.colors[..end]
                .iter()
                .find(|c| c.resource.0 == src && c.level == level)
            {
                let shared = unsafe { Color::new(dst, level, c.surface.clone(), c.count) };
                self.colors.push(shared);
            } else {
                host_copy(level);
            }
        }
        Some(())
    }

    /// The caller checked the boxes, subresources, device ownership and
    /// mapping state. None selects the normal synchronized memory copy.
    /// After a device copy is issued a failure must latch the device error.
    pub(in crate::dxgi::d3d11) unsafe fn copy_color(
        &mut self,
        s: &Pipeline,
        src: *mut Resource,
        dst: *mut Resource,
        [si, di]: [u32; 2],
        rect: [u32; 4],
        at: [u32; 2],
    ) -> Option<bool> {
        if self.previous.is_some()
            || src == dst && si == di
            || (self.ordered.is_none() && self.colors.is_empty())
        {
            return None;
        }
        let (from, _) = unsafe { (*src).color_level(si)? };
        let (to, _) = unsafe { (*dst).color_level(di)? };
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
        let i =
            unsafe { self.retain_source(s, src, si, from.width as usize * from.height as usize)? };
        let source = &self.colors[i].surface;

        if let Some(j) = self
            .colors
            .iter()
            .position(|c| c.resource.0 == dst && c.level == di)
        {
            let old = &self.colors[j].surface;
            if Arc::strong_count(old) == 1 {
                if !old.copy(source, rect, at)? {
                    return Some(false);
                }
            } else {
                let next = frame::Surface::new(to.width, to.height, f::DepthFormat::Float32)?;
                if rect[2..] != [to.width, to.height] {
                    if !next.copy(old, [0, 0, to.width, to.height], [0, 0])? {
                        return Some(false);
                    }
                    self.stats.copies += 1;
                }
                if !next.copy(source, rect, at)? {
                    return Some(false);
                }
                self.colors[j].surface = Arc::new(next);
            }
        } else {
            let surface = frame::Surface::new(to.width, to.height, f::DepthFormat::Float32)?;
            // A partial first write needs the original border. A full
            // overwrite and subsequent boxes need no upload.
            if rect[2..] != [to.width, to.height] {
                let pixels = unsafe { (*dst).level_pixels(di) };
                if !surface.upload(Color8::view(to.format)?, pixels, &mut self.planes[..count]) {
                    return Some(false);
                }
            }
            if !surface.copy(source, rect, at)? {
                return Some(false);
            }
            self.colors
                .push(unsafe { Color::new(dst, di, Arc::new(surface), count) });
        }
        self.stats.copies += 1;
        Some(true)
    }
}
