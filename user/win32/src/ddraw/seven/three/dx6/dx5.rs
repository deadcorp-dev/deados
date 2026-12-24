//! DirectX 5 immediate mode. IDirect3DDevice2 uses typed vertices, an
//! original DirectDraw surface and a DWORD texture handle.
use super::*;
use crate::d3d9::legacy::VertexLayout;
mod handles;
pub(in crate::ddraw) use handles::Handles;
pub(in crate::ddraw::seven) use handles::remove_texture;
pub(in crate::ddraw::seven::three) use handles::{bound_texture, remove_device};
pub(super) use handles::{
    create_material1, create_material3, get_light_state, material, set_light_state, texture_handle,
};
use handles::{create_material2, get_binding, set_binding};

pub(in crate::ddraw) const D3D2: [u8; 16] = guid(0x6aae1ec1_662a_11d0_889d_00aa00bbb76a);
pub(in crate::ddraw::seven::three) const DEVICE2: [u8; 16] =
    guid(0x93281501_8cf8_11d0_89ab_00a0c9054129);

unsafe extern "system" fn create_light2(
    this: *mut *const Method,
    out: *mut *mut light::Object,
    outer: Handle,
) -> i32 {
    unsafe { light::create(parent(this), out, outer) }
}

pub(in crate::ddraw) static TWO_TABLE: [Method; 9] = table!(
    query2,
    retain2,
    drop2,
    enumerate2,
    create_light2,
    create_material2,
    create_viewport2,
    no3,
    create_hal2
);

pub(in crate::ddraw::seven::three) static DEVICE_TABLE: [Method; 33] = table!(
    identify,
    add_device,
    drop_device,
    get_caps,
    no3,
    no2,
    add_viewport,
    delete_viewport,
    next_viewport,
    formats2,
    begin,
    end,
    get_parent,
    set_current,
    get_current,
    no3,
    get_target,
    begin2,
    begin_indexed2,
    vertex,
    index,
    end_primitive,
    get_state2,
    set_state2,
    get_light_state,
    set_light_state,
    set_transform,
    get_transform,
    multiply,
    draw2,
    indexed2,
    no2,
    no2
);

type Api = *mut *const Method;
unsafe fn parent(this: Api) -> *mut Device {
    unsafe { this.byte_sub(offset_of!(Device, d3d2)).cast() }
}
unsafe extern "system" fn query2(this: Api, id: *const [u8; 16], out: *mut *mut Device) -> i32 {
    unsafe { query(parent(this), id, out) }
}
unsafe extern "system" fn retain2(this: Api) -> u32 {
    unsafe {
        let p = parent(this);
        add_group(p, (*p).d3d2_group.load(Ordering::Relaxed))
    }
}
unsafe extern "system" fn drop2(this: Api) -> u32 {
    unsafe {
        let p = parent(this);
        drop_group(p, (*p).d3d2_group.load(Ordering::Relaxed))
    }
}
unsafe extern "system" fn enumerate2(_: Api, cb: Option<EnumDevice3>, ctx: Handle) -> i32 {
    unsafe { enumerate_caps(cb, ctx, offset_of!(DeviceDesc, max_repeat) as u32) }
}
unsafe extern "system" fn create_viewport2(
    this: Api,
    out: *mut *mut viewport::View,
    outer: Handle,
) -> i32 {
    unsafe { viewport::allocate(parent(this), out, outer, viewport::IID2) }
}
unsafe extern "system" fn create_hal2(
    this: Api,
    iid: *const [u8; 16],
    target: *mut Surface,
    out: *mut *mut HalDevice,
) -> i32 {
    unsafe { make_device(parent(this), iid, target, out, surface::Version::One) }
}

type EnumTexture = unsafe extern "system" fn(*mut SurfaceDesc, Handle) -> i32;
pub(super) unsafe extern "system" fn formats2(
    _: Handle,
    callback: Option<EnumTexture>,
    ctx: Handle,
) -> i32 {
    let Some(f) = callback else {
        return INVALID;
    };
    let mut desc = SurfaceDesc {
        size: size_of::<SurfaceDesc>() as u32,
        flags: 0x1001, // DDSD_CAPS | DDSD_PIXELFORMAT
        caps: surface::TEXTURE,
        format: rgb(32),
        ..Default::default()
    };
    unsafe {
        f(&mut desc, ctx);
    }
    0
}

unsafe extern "system" fn get_state2(p: *mut HalDevice, kind: u32, out: *mut u32) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        match kind {
            1 => get_binding(p, out),
            3 | 44 => get_stage(p, 0, 13, out),
            45 => get_stage(p, 0, 14, out),
            17 | 18 => get_stage(p, 0, kind - 1, out),
            21 => with_target(p, |_, _| {
                out.write_unaligned((*p).texture_blend);
                0
            }),
            _ => get_state(p, kind, out),
        }
    }
}

unsafe extern "system" fn set_state2(p: *mut HalDevice, kind: u32, value: u32) -> i32 {
    unsafe {
        match kind {
            1 => set_binding(p, value),
            3 | 44 | 45 if !(1..=4).contains(&value) => UNSUPPORTED,
            3 => with_target(p, |r, _| {
                let hr = r.set_stage(0, 13, value);
                if hr != 0 {
                    return hr;
                }
                r.set_stage(0, 14, value)
            }),
            44 | 45 => set_stage(p, 0, kind - 31, value),
            17 | 18 => set_stage(p, 0, kind - 1, value),
            21 => {
                // With opaque RGB textures DECAL and COPY select the
                // texture color. MODULATE multiplies by diffuse color.
                let op = match value {
                    1 | 7 => 2,
                    2 => 4,
                    _ => return UNSUPPORTED,
                };
                with_target(p, |r, _| {
                    let hr = r.set_stage(0, 1, op);
                    if hr == 0 {
                        (*p).texture_blend = value;
                    }
                    hr
                })
            }
            _ => set_state(p, kind, value),
        }
    }
}

// D3DVERTEX, D3DLVERTEX (including its reserved DWORD) and D3DTLVERTEX
// have distinct 32-byte layouts. Only D3DVERTEX needs vertex lighting.
fn typed(kind: u32) -> Option<(u32, u32)> {
    match kind {
        1 => Some((0x112, 0)),
        2 => Some((0x1e2, 0x10)),
        3 => Some((0x1c4, 0x10)),
        _ => None,
    }
}
unsafe extern "system" fn begin2(p: *mut HalDevice, primitive: u32, kind: u32, flags: u32) -> i32 {
    let Some((fvf, extra)) = typed(kind) else {
        return dd(737);
    };
    unsafe { begin_primitive(p, primitive, fvf, flags | extra) }
}
unsafe extern "system" fn begin_indexed2(
    p: *mut HalDevice,
    primitive: u32,
    kind: u32,
    data: *const u8,
    n: u32,
    flags: u32,
) -> i32 {
    let Some((fvf, extra)) = typed(kind) else {
        return dd(737);
    };
    unsafe { begin_indexed(p, primitive, fvf, data, n, flags | extra) }
}
unsafe extern "system" fn draw2(
    p: *mut HalDevice,
    primitive: u32,
    kind: u32,
    data: *const u8,
    n: u32,
    flags: u32,
) -> i32 {
    unsafe { draw_typed(p, primitive, kind, data, n, ptr::null(), n, flags) }
}
unsafe extern "system" fn indexed2(
    p: *mut HalDevice,
    primitive: u32,
    kind: u32,
    data: *const u8,
    count: u32,
    indices: *const u16,
    n: u32,
    flags: u32,
) -> i32 {
    if indices.is_null() {
        return INVALID;
    }
    unsafe { draw_typed(p, primitive, kind, data, count, indices, n, flags) }
}
unsafe fn draw_typed(
    p: *mut HalDevice,
    primitive: u32,
    kind: u32,
    data: *const u8,
    count: u32,
    indices: *const u16,
    n: u32,
    flags: u32,
) -> i32 {
    if flags & !0xd != 0 {
        return UNSUPPORTED;
    }
    if data.is_null() || count == 0 {
        return INVALID;
    }
    if count > 65535 {
        return dd(2085);
    }
    let Some((fvf, extra)) = typed(kind) else {
        return dd(737);
    };
    let Some(layout) = VertexLayout::new(fvf) else {
        return UNSUPPORTED;
    };
    unsafe {
        buffer::submit(p, ptr::null_mut(), |r| {
            r.draw_input(
                primitive,
                layout.packed(data, count),
                indices,
                n,
                flags | extra,
            )
        })
    }
}
