//! Windowed IDirect3DDevice9. Method indexes include inherited methods
//! in the C interfaces in the Windows SDK's d3d9.h.
use super::{TestResult, scene};
use alloc::string::String;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use win32::{
    Handle, Rect,
    d3d9::{AdapterIdentifier, LockedRect, PresentParameters},
};

#[link(name = "d3d9", kind = "raw-dylib")]
unsafe extern "system" {
    fn Direct3DCreate9(sdk_version: u32) -> Handle;
}

use super::com::{Com, check};

#[repr(C)]
#[derive(Clone, Copy)]
struct Vertex {
    position: [f32; 4],
    diffuse: u32,
}
const _: () = {
    assert!(size_of::<Vertex>() == 20);
    assert!(core::mem::offset_of!(Vertex, diffuse) == 16);
};

pub struct Device(Com);
impl Device {
    pub fn new(window: Handle, renderer: &mut String) -> TestResult<Self> {
        unsafe {
            let api = Com::new(Direct3DCreate9(32))?;
            let mut id: AdapterIdentifier = core::mem::zeroed();
            let identify = method!(api,5,(u32,u32,*mut AdapterIdentifier)->i32);
            check("GetAdapterIdentifier", identify(api.0, 0, 0, &mut id))?;
            let name = id.description.split(|&v| v == 0).next().unwrap_or_default();
            *renderer = String::from_utf8_lossy(name).into_owned();

            let mut params = PresentParameters {
                back_buffer_format: 22, // X8R8G8B8
                back_buffer_count: 1,
                swap_effect: 1, // DISCARD
                device_window: window,
                windowed: 1,
                enable_auto_depth_stencil: 1,
                auto_depth_stencil_format: 80,     // D16
                flags: 1,                          // LOCKABLE_BACKBUFFER for the two pixel checks
                presentation_interval: 0x80000000, // IMMEDIATE
                ..core::mem::zeroed()
            };
            let mut raw = null_mut();
            let create =
                method!(api,16,(u32,u32,Handle,u32,*mut PresentParameters,*mut Handle)->i32);
            // HAL with software vertex processing. The app supplies XYZRHW.
            check(
                "CreateDevice",
                create(api.0, 0, 1, window, 0x20, &mut params, &mut raw),
            )?;
            let dev = Com::new(raw)?;
            let state = method!(dev,57,(u32,u32)->i32);
            check("Disable lighting", state(dev.0, 137, 0))?;
            check("Disable culling", state(dev.0, 22, 1))?;
            check("SetFVF", method!(dev,89,(u32)->i32)(dev.0, 0x44))?;
            Ok(Self(dev))
        }
    }

    fn pixels(&self, size: [i32; 2], back: bool) -> TestResult<()> {
        let d = &self.0;
        unsafe {
            let mut raw = null_mut();
            let get = method!(d,18,(u32,u32,u32,*mut Handle)->i32);
            check("GetBackBuffer", get(d.0, 0, 0, 0, &mut raw))?;
            let surface = Com::new(raw)?;
            let lock = method!(surface,13,(*mut LockedRect,*const Rect,u32)->i32);
            let mut area = LockedRect {
                pitch: 0,
                bits: null_mut(),
            };
            check("LockRect", lock(surface.0, &mut area, null(), 0x10))?;
            let [w, h] = size;
            let good = !area.bits.is_null()
                && area.pitch >= w * 4
                && scene::matches(scene::samples(w, h, back).map(|(x, y)| {
                    // X8R8G8B8 is little-endian BGRX. Only access the locked rectangle.
                    let p = area
                        .bits
                        .add(y as usize * area.pitch as usize + x as usize * 4);
                    [*p.add(2), *p.add(1), *p]
                }));
            check("UnlockRect", method!(surface,14,()->i32)(surface.0))?;
            if !good {
                return Err("Direct3D pixel mismatch".into());
            }
        }
        Ok(())
    }

    pub fn draw(
        &self,
        mesh: &scene::Mesh,
        size: [i32; 2],
        check_back: Option<bool>,
        indexed: bool,
    ) -> TestResult<()> {
        let d = &self.0;
        let [x, y, side] = scene::viewport(size);
        let half = side as f32 * 0.5;
        let vertices = mesh.map(|v| {
            let [r, g, b] = v.rgb;
            Vertex {
                // D3D9 uses integer sample centers and a top-left origin.
                position: [
                    x as f32 + (1. + v.x) * half - 0.5,
                    (size[1] - y) as f32 - (1. + v.y) * half - 0.5,
                    v.depth,
                    1.,
                ],
                diffuse: u32::from_be_bytes([255, r, g, b]),
            }
        });
        unsafe {
            let [r, g, b] = scene::BACKGROUND;
            let clear = method!(d,43,(u32,*const Rect,u32,u32,f32,u32)->i32);
            check(
                "Clear",
                clear(d.0, 0, null(), 3, u32::from_be_bytes([255, r, g, b]), 1., 0),
            )?;
            check("BeginScene", method!(d,41,()->i32)(d.0))?;
            let stride = size_of::<Vertex>() as u32;
            let count = scene::TRIANGLES as u32;
            let (stage, hr) = if indexed {
                let compact = scene::indexed(&vertices);
                let draw = method!(d,84,(u32,u32,u32,u32,*const u16,u32,*const Vertex,u32)->i32);
                // D3DPT_TRIANGLELIST, D3DFMT_INDEX16. Both slices live through the UP call.
                (
                    "DrawIndexedPrimitiveUP",
                    draw(
                        d.0,
                        4,
                        0,
                        compact.len() as u32,
                        count,
                        scene::INDICES.as_ptr(),
                        101,
                        compact.as_ptr(),
                        stride,
                    ),
                )
            } else {
                let draw = method!(d,83,(u32,u32,*const Vertex,u32)->i32);
                (
                    "DrawPrimitiveUP",
                    draw(d.0, 4, count, vertices.as_ptr(), stride),
                )
            };
            let end = method!(d,42,()->i32)(d.0);
            check(stage, hr)?;
            check("EndScene", end)?;
            if let Some(back) = check_back {
                self.pixels(size, back)?;
            }
            let present = method!(d,17,(*const Rect,*const Rect,Handle,*const c_void)->i32);
            check("Present", present(d.0, null(), null(), null_mut(), null()))
        }
    }
}
