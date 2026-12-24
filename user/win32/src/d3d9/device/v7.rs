//! Fixed-function rendering for DirectDraw surfaces. The internal device and
//! its managed textures never cross the DirectDraw interface boundary.
use super::*;
pub(crate) use lighting::Slot as ViewportLight;
pub(crate) use raster::vertex7::{VertexLayout, VertexSource};

pub(crate) const TEXTURE_STAGES: usize = 2;

pub(crate) fn multiply_matrices(left: &Matrix, right: &Matrix) -> Matrix {
    raster::multiply(left, right)
}

// Owns one internal COM reference. The target's DirectDraw guard is
// held for the lifetime of every mutable borrow, including CPU readback.
pub(crate) struct Renderer {
    raw: *mut Device,
    uploaded: [Option<u64>; TEXTURE_STAGES],
}

// The DirectDraw surface holds a level reference for the device lifetime.
// Both aliases use the parent DirectDraw guard, including during teardown.
pub(crate) struct DepthBuffer(*mut Level);

impl Drop for DepthBuffer {
    fn drop(&mut self) {
        unsafe {
            resource::surface_release(self.0);
        }
    }
}

impl DepthBuffer {
    pub(crate) fn detach(self, storage: &mut Vec<u32>) -> bool {
        let image = unsafe { &mut *Level::image(self.0) };
        let current = image.sync();
        *storage = core::mem::take(&mut image.pixels);
        current
    }
    pub(crate) fn pixels(&mut self, write: bool) -> Option<&mut [u32]> {
        let image = unsafe { &mut *Level::image(self.0) };
        let current = if write {
            image.sync()
        } else {
            image.snapshot()
        };
        current.then_some(image.pixels.as_mut_slice())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            release(self.raw);
        }
    }
}

fn result(hr: i32) -> i32 {
    if hr == INVALID {
        0x80070057u32 as i32
    } else {
        hr
    }
}

macro_rules! forward {
    ($name:ident($($arg:ident:$ty:ty),*) => $func:path) => {
        pub(crate) unsafe fn $name(&mut self, $($arg: $ty),*) -> i32 {
            result(unsafe { $func(self.raw, $($arg),*) })
        }
    };
}

impl Renderer {
    pub(crate) fn viewport_lights(
        &mut self,
        slots: impl ExactSizeIterator<Item = Option<ViewportLight>>,
    ) -> i32 {
        unsafe {
            let _guard = lock(self.raw);
            result((*self.raw).state.lights.replace(slots))
        }
    }

    pub(crate) fn new(
        version: u32,
        window: Handle,
        width: u32,
        height: u32,
        storage: &mut Vec<u32>,
        depth: Option<(u32, &mut Vec<u32>)>,
    ) -> Result<(Self, Option<DepthBuffer>), i32> {
        let format = match depth.as_ref().map(|(bits, _)| *bits) {
            None => FMT_UNKNOWN,
            Some(16) => FMT_D16,
            Some(32) => FMT_D24S8,
            _ => return Err(result(INVALID)),
        };
        let count = (width as usize).checked_mul(height as usize);
        if count != Some(storage.len())
            || depth
                .as_ref()
                .is_some_and(|(_, z)| z.len() != storage.len())
        {
            return Err(result(INVALID));
        }
        let mut params = PresentParameters {
            back_buffer_width: width,
            back_buffer_height: height,
            back_buffer_format: FMT_X8R8G8B8,
            back_buffer_count: 1,
            device_window: window as *mut c_void,
            windowed: 1,
            swap_effect: 1,
            presentation_interval: IMMEDIATE,
            multi_sample_type: 0,
            multi_sample_quality: 0,
            enable_auto_depth_stencil: i32::from(depth.is_some()),
            auto_depth_stencil_format: format,
            flags: 0,
            full_screen_refresh_rate: 0,
        };
        let factory = new_factory(Api::Nine)?;
        let mut raw = ptr::null_mut();
        let plane = unsafe {
            let hr = create(factory, window, 0x20, &mut params, &mut raw);
            d3d_release(factory);
            if hr != OK {
                return Err(result(hr));
            }
            (*raw).report_version = version;
            // Both Device3 and Device7 initially select coordinate set zero
            // on the second stage, observed on Windows 10.0.26300.10251.
            (*raw).state.stage[1][11] = 0;
            let image = &mut *Level::image((*raw).back);
            image.pixels = core::mem::take(storage);
            depth.map(|(_, z)| {
                let level = (*raw).depth;
                let _guard = lock(raw);
                resource::surface_add(level);
                (*Level::image(level)).pixels = core::mem::take(z);
                DepthBuffer(level)
            })
        };
        Ok((
            Self {
                raw,
                uploaded: [None; TEXTURE_STAGES],
            },
            plane,
        ))
    }
    pub(crate) fn has_stencil(&self) -> bool {
        unsafe { (*self.raw).params.auto_depth_stencil_format == FMT_D24S8 }
    }
    pub(crate) fn has_depth(&self) -> bool {
        unsafe { !(*self.raw).depth.is_null() }
    }
    pub(crate) fn detach(self, storage: &mut Vec<u32>) -> bool {
        let image = unsafe { &mut *Level::image((*self.raw).back) };
        let current = image.sync();
        core::mem::swap(&mut image.pixels, storage);
        current
    }
    pub(crate) fn pixels(&mut self, write: bool) -> Option<&mut [u32]> {
        let image = unsafe { &mut *Level::image((*self.raw).back) };
        let current = if write {
            image.sync()
        } else {
            image.snapshot()
        };
        current.then_some(image.pixels.as_mut_slice())
    }
    pub(crate) fn present(&mut self, window: Handle) -> i32 {
        result(unsafe { present_to(self.raw, ptr::null(), ptr::null(), window) })
    }
    pub(crate) fn stage_enabled(&self, stage: usize) -> bool {
        unsafe { (*self.raw).state.stage[stage][1] != 1 } // COLOROP != DISABLE
    }
    pub(crate) fn unbind(&mut self, stage: usize) -> i32 {
        let hr = unsafe { set_texture(self.raw, stage as u32, ptr::null_mut()) };
        if hr == OK {
            self.uploaded[stage] = None;
        }
        result(hr)
    }
    // When the same DirectDraw surface occupies both slots, keep two
    // device bindings to one managed image. Each sampler stays independent.
    pub(crate) fn share_base(&mut self) -> i32 {
        unsafe {
            let base = (*self.raw).textures[0];
            if (*self.raw).textures[1] != base {
                let hr = set_texture(self.raw, 1, base);
                if hr != OK {
                    return result(hr);
                }
                self.uploaded[1] = self.uploaded[0];
            }
        }
        OK
    }
    pub(crate) fn upload(
        &mut self,
        stage: usize,
        width: u32,
        height: u32,
        revision: u64,
        pixels: &[u32],
    ) -> i32 {
        if self.uploaded[stage] == Some(revision) {
            return OK;
        }
        unsafe {
            let mut texture = ptr::null_mut();
            let hr = resource::create_texture(
                self.raw,
                width,
                height,
                1,
                0,
                FMT_X8R8G8B8,
                POOL_MANAGED,
                &mut texture,
                ptr::null_mut(),
            );
            if hr != OK {
                return result(hr);
            }
            for (dst, src) in (*texture).image.pixels.iter_mut().zip(pixels) {
                *dst = src | 0xff000000;
            }
            let hr = set_texture(self.raw, stage as u32, texture);
            resource::release(texture);
            if hr == OK {
                self.uploaded[stage] = Some(revision);
            }
            result(hr)
        }
    }

    pub(crate) fn begin(&mut self) -> bool {
        unsafe { begin_scene(self.raw) == OK }
    }
    pub(crate) fn end(&mut self) -> bool {
        unsafe { end_scene(self.raw) == OK }
    }
    forward!(clear(count: u32, rects: *const Rect, flags: u32, color: u32, z: f32, stencil: u32) => clear);
    forward!(set_viewport(v: *const Viewport) => set_viewport);
    forward!(get_viewport(v: *mut Viewport) => get_viewport);
    forward!(set_transform(kind: u32, v: *const Matrix) => set_transform);
    forward!(get_transform(kind: u32, v: *mut Matrix) => get_transform);
    forward!(multiply(kind: u32, v: *const Matrix) => multiply_transform);
    forward!(set_material(v: *const Material) => set_material);
    forward!(get_material(v: *mut Material) => get_material);
    forward!(set_light(index: u32, v: *const Light) => lighting::set);
    forward!(get_light(index: u32, v: *mut Light) => lighting::get);
    forward!(enable(index: u32, v: i32) => lighting::enable);
    forward!(enabled(index: u32, v: *mut i32) => lighting::enabled);
    forward!(set_state(kind: u32, value: u32) => set_render_state);
    forward!(get_state(kind: u32, value: *mut u32) => get_render_state);
    forward!(set_stage(stage: u32, kind: u32, value: u32) => v8::set_stage);
    forward!(get_stage(stage: u32, kind: u32, value: *mut u32) => v8::get_stage);
    forward!(validate(passes: *mut u32) => validate_device);

    pub(crate) unsafe fn draw_input(
        &mut self,
        kind: u32,
        source: VertexSource<'_>,
        indices: *const u16,
        n: u32,
        flags: u32,
    ) -> i32 {
        let Some(count) = primitive_count(kind, n) else {
            return result(INVALID);
        };
        unsafe {
            let _guard = lock(self.raw);
            result(source.draw(self.raw, kind, count, indices, flags & 0x10 == 0))
        }
    }

    pub(crate) unsafe fn process(
        &mut self,
        source: VertexSource<'_>,
        output: &VertexLayout,
        dest: *mut u8,
        light: bool,
        copy: bool,
    ) -> i32 {
        unsafe {
            let _guard = lock(self.raw);
            result(source.process(&(*self.raw).state, output, dest, light, copy))
        }
    }

    pub(crate) unsafe fn draw(
        &mut self,
        kind: u32,
        fvf: u32,
        data: *const u8,
        vertices: u32,
        indices: *const u16,
        n: u32,
    ) -> i32 {
        // D3D7 supplies counts of vertices or WORD indices. Only pass whole
        // primitives and unambiguously shared FVF encodings to the UP paths.
        let Some(count) = primitive_count(kind, n) else {
            return result(INVALID);
        };
        if !matches!(fvf & 0xf00f, 2 | 4) || vertices == 0 || data.is_null() {
            return result(INVALID);
        }
        unsafe {
            let hr = declaration::set_fvf(self.raw, fvf);
            if hr != OK {
                return result(hr);
            }
            let stride = (*(*self.raw).declaration).value.format.sizes[0] as u32;
            result(if indices.is_null() {
                draw_primitive_up(self.raw, kind, count, data, stride)
            } else {
                draw_indexed_up(
                    self.raw,
                    kind,
                    0,
                    vertices,
                    count,
                    indices.cast(),
                    FMT_INDEX16,
                    data,
                    stride,
                )
            })
        }
    }
}

fn primitive_count(kind: u32, n: u32) -> Option<u32> {
    match kind {
        1 if n != 0 => Some(n),
        2 if n != 0 && n % 2 == 0 => Some(n / 2),
        3 if n >= 2 => Some(n - 1),
        4 if n != 0 && n % 3 == 0 => Some(n / 3),
        5 | 6 if n >= 3 => Some(n - 2),
        _ => None,
    }
}
