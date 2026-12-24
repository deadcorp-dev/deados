//! Copy an active window rectangle without transferring the window to the
//! CPU. Device rows start at the top. Texture row zero is the bottom row,
//! so one nearest-filtered pass reverses the order on a private surface.
use super::{Image, Textures};
use crate::{
    INVALID_OPERATION, OUT_OF_MEMORY,
    frame::{self, DeviceTexture, FrameApi},
};
use alloc::vec::Vec;
use core::cell::{Cell, OnceCell};
use deados_abi::graphics::frame as f;

pub(super) struct Capture {
    api: &'static FrameApi,
    handle: Cell<u32>,
    host: OnceCell<Result<Vec<[u8; 4]>, u32>>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.release();
    }
}

impl Capture {
    fn release(&self) {
        let handle = self.handle.replace(0);
        if handle != 0 {
            frame::discard(handle);
            (self.api.release_surface)(handle);
        }
    }

    pub(super) fn new(
        api: &'static FrameApi,
        source: DeviceTexture,
        size: [usize; 2],
    ) -> Option<Self> {
        let [w, h] = size.map(|n| n as u32);
        let handle = (api.create_surface)(w, h, f::DepthFormat::Float32).filter(|&v| v != 0)?;
        let image = Self {
            api,
            handle: Cell::new(handle),
            host: OnceCell::new(),
        };
        image.draw(source, size, [0; 2], size).then_some(image)
    }

    pub(super) fn writable(&self) -> bool {
        self.handle.get() != 0 && self.host.get().is_none()
    }

    /// The private surface's top-down row indices already match texture
    /// offsets. Clip the oversized triangle to the requested subimage.
    pub(super) fn draw(
        &self,
        source: DeviceTexture,
        extent: [usize; 2],
        offset: [usize; 2],
        size: [usize; 2],
    ) -> bool {
        debug_assert!(self.writable());
        let mut state = frame::StateWords::default();
        state[0] = 15 << f::COLOR_MASK_SHIFT | f::COMBINE_REPLACE << f::COMBINE_SHIFT;
        let [left, top] = offset.map(|n| n as u32);
        let [width, height] = size.map(|n| n as u32);
        if extent != size {
            state[0] |= f::SCISSOR;
            state[3] = left | top << 16;
            state[4] = (left + width) | (top + height) << 16;
        }
        state[7] = source.handle;
        state[8] = f::WRAP_EDGE | f::WRAP_EDGE << 2;
        let [sx, sy] = extent.map(|n| 2. / n as f32);
        let x0 = left as f32 * sx - 1.;
        let y0 = top as f32 * sy - 1.;
        let x1 = x0 + 2. * width as f32 * sx;
        let y1 = y0 + 2. * height as f32 * sy;
        let mut tri = [0; frame::TRIANGLE];
        for (v, [x, y, u, t]) in tri.chunks_exact_mut(f::VERTEX_WORDS).zip([
            [x0, y0, 0., 1.],
            [x1, y0, 2., 1.],
            [x0, y1, 0., -1.],
        ]) {
            v[..4].copy_from_slice(&[x, y, 0., 1.].map(f32::to_bits));
            v[4] = u32::MAX;
            v[5..9].copy_from_slice(&[u, t, 0., 1.].map(f32::to_bits));
        }
        frame::record(self.handle.get(), &state, &[tri])
    }

    /// The sampling view and CPU bytes are independent of this allocation
    /// once produced. Keep the surface only until read or replacement.
    pub(super) fn view(&self, [w, h]: [usize; 2]) -> Result<Option<DeviceTexture>, ()> {
        let handle = self.handle.get();
        if handle == 0 {
            return Ok(None);
        }
        frame::snapshot(self.api, handle, [0, 0, w as u32, h as u32])
    }

    fn read(&self, len: usize) -> Result<Vec<[u8; 4]>, u32> {
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(len).map_err(|_| OUT_OF_MEMORY)?;
        pixels.resize(len, [0; 4]);
        if !frame::flush_device()
            || !(self.api.read)(self.handle.get(), f::COLOR, pixels.as_flattened_mut())
        {
            frame::count(|s| s.failed = true);
            return Err(INVALID_OPERATION);
        }
        frame::count(|s| s.reads += 1);
        for p in &mut pixels {
            p.swap(0, 2);
        }
        self.release();
        Ok(pixels)
    }
}

impl Image {
    /// Called once per level before exposing an immutable CPU view.
    fn ready(&self) -> Result<(), u32> {
        if let Some(copy) = &self.capture {
            let result = copy
                .host
                .get_or_init(|| copy.read(self.size[0] * self.size[1]));
            if let Err(code) = result {
                return Err(*code);
            }
        }
        Ok(())
    }

    /// Used only after a successful read or on ordinary CPU storage.
    pub(super) fn colors(&self) -> &[[u8; 4]] {
        if let Some(copy) = &self.capture
            && let Some(Ok(pixels)) = copy.host.get()
        {
            return pixels;
        }
        &self.pixels
    }

    /// Take ownership before an edit or a framebuffer attachment swap.
    pub(crate) fn resolve_copy(&mut self) -> Result<(), u32> {
        self.ready()?;
        if let Some(mut copy) = self.capture.take() {
            self.pixels = copy.host.take().ok_or(INVALID_OPERATION)??;
        }
        Ok(())
    }
}

impl Textures {
    // Sampling uses shared references, including from the fragment VM.
    // Report failed lazy transfers to the context that requested the read.
    pub(super) fn readable<'a>(&self, image: &'a Image) -> Option<&'a Image> {
        if let Err(code) = image.ready() {
            self.copy_error.set(code);
            return None;
        }
        Some(image)
    }
}
