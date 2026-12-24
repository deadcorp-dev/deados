//! DirectX 6 immediate mode uses the DirectDraw 4 surface ABI. Device
//! methods with the same signatures as version 7 share their implementations.
use super::*;
use buffer::{Buffer, indexed_vb6};
use deados_bindings::ddraw::{DeviceDesc, VertexBufferDesc7};
pub(in crate::ddraw::seven) mod dx5;
use dx5::{create_material3, get_light_state, set_light_state, texture_handle};
pub(in crate::ddraw::seven) mod execute;
mod immediate;
mod light;
pub(super) use immediate::Batch;
use immediate::{begin_indexed, begin_primitive, end_primitive, index, vertex};
mod viewport;
pub(super) use viewport::Viewports;
use viewport::{
    add_viewport, create_viewport, delete_viewport, get_current, next_viewport, set_current,
};

pub(in crate::ddraw) const D3D3: [u8; 16] = guid(0xbb223240_e72b_11d0_a9b4_00aa00c0993e);
pub(super) const DEVICE3: [u8; 16] = guid(0xb0ab3b60_33d7_11d1_a981_00c04fd7b174);
pub(in crate::ddraw::seven) const TEXTURE2: [u8; 16] = guid(0x93281502_8cf8_11d0_89ab_00a0c9054129);

interface!(d3d3, true);
unsafe extern "system" fn create_light3(
    this: *mut *const Method,
    out: *mut *mut light::Object,
    outer: Handle,
) -> i32 {
    unsafe { light::create(owner(this), out, outer) }
}

pub(in crate::ddraw) static THREE_TABLE: [Method; 12] = table!(
    query_interface,
    retain,
    drop_interface,
    enumerate,
    create_light3,
    create_material3,
    create_viewport,
    no3,
    create_hal,
    create_vb,
    depth_formats,
    no1
);

pub(super) static DEVICE_TABLE: [Method; 42] = table!(
    identify,
    add_device,
    drop_device,
    get_caps,
    no2,
    add_viewport,
    delete_viewport,
    next_viewport,
    formats,
    begin,
    end,
    get_parent,
    set_current,
    get_current,
    no3,
    get_target,
    begin_primitive,
    begin_indexed,
    vertex,
    index,
    end_primitive,
    get_state,
    set_state,
    get_light_state,
    set_light_state,
    set_transform,
    get_transform,
    multiply,
    draw,
    indexed,
    no2,
    no2,
    draw_strided,
    indexed_strided,
    draw_vb,
    indexed_vb6,
    no6,
    get_texture2,
    set_texture2,
    get_stage,
    set_stage,
    validate
);

fn descriptions() -> (DeviceDesc, DeviceDesc) {
    let d = description();
    let empty = DeviceDesc {
        size: size_of::<DeviceDesc>() as u32,
        transform: [8, 0],
        lighting: [16, 0, 0, 0],
        ..Default::default()
    };
    (
        DeviceDesc {
            // Color model, device, lines, triangles and render/depth bit depths.
            flags: 0x1e3,
            color_model: 2, // D3DCOLOR_RGB
            caps: d.caps,
            lines: d.lines,
            triangles: d.triangles,
            render_bits: d.render_bits,
            depth_bits: d.depth_bits,
            min_width: d.min_width,
            min_height: d.min_height,
            max_width: d.max_width,
            max_height: d.max_height,
            max_aspect: d.max_aspect,
            max_anisotropy: d.max_anisotropy,
            stencil: d.stencil,
            fvf: d.fvf,
            texture_ops: d.texture_ops,
            stages: d.stages,
            textures: d.textures,
            ..empty
        },
        empty,
    )
}

type EnumDevice3 = unsafe extern "system" fn(
    *mut [u8; 16],
    *mut u8,
    *mut u8,
    *mut DeviceDesc,
    *mut DeviceDesc,
    Handle,
) -> i32;

unsafe extern "system" fn enumerate(_: Handle, callback: Option<EnumDevice3>, ctx: Handle) -> i32 {
    unsafe { enumerate_caps(callback, ctx, size_of::<DeviceDesc>() as u32) }
}

unsafe fn enumerate_caps(callback: Option<EnumDevice3>, ctx: Handle, size: u32) -> i32 {
    let Some(f) = callback else {
        return INVALID;
    };
    let (mut hal, mut sw) = descriptions();
    hal.size = size;
    sw.size = size;
    let mut id = HAL;
    let mut desc = *b"DeadOS Direct3D HAL\0";
    let mut name = *b"Direct3D HAL\0";
    unsafe {
        f(
            &mut id,
            desc.as_mut_ptr(),
            name.as_mut_ptr(),
            &mut hal,
            &mut sw,
            ctx,
        )
    };
    0
}

unsafe extern "system" fn get_caps(_: Handle, hal: *mut DeviceDesc, sw: *mut DeviceDesc) -> i32 {
    if hal.is_null() || sw.is_null() {
        return INVALID;
    }
    let (hw, software) = descriptions();
    unsafe {
        // The DX3, DX5 and DX6 headers published three different prefixes.
        // On Windows GetCaps reports the full size even for a shorter copy.
        let a = hal.cast::<u32>().read_unaligned() as usize;
        let b = sw.cast::<u32>().read_unaligned() as usize;
        if !matches!(a, 172 | 204 | 252) || !matches!(b, 172 | 204 | 252) {
            return INVALID;
        }
        ptr::copy_nonoverlapping((&raw const hw).cast::<u8>(), hal.cast(), a);
        ptr::copy_nonoverlapping((&raw const software).cast::<u8>(), sw.cast(), b);
    }
    0
}

unsafe extern "system" fn create_hal(
    this: *mut *const Method,
    iid: *const [u8; 16],
    target: *mut Surface,
    out: *mut *mut HalDevice,
    outer: Handle,
) -> i32 {
    if outer != 0 {
        return UNSUPPORTED;
    }
    unsafe { make_device(owner(this), iid, target, out, surface::Version::Four) }
}

unsafe extern "system" fn create_vb(
    this: *mut *const Method,
    desc: *const VertexBufferDesc7,
    out: *mut *mut Buffer,
    flags: u32,
    outer: Handle,
) -> i32 {
    if outer != 0 {
        return UNSUPPORTED;
    }
    unsafe { buffer::allocate(owner(this), desc, out, flags, true) }
}

// IDirect3DTexture2 is an embedded interface. It shares the surface's
// reference count, lock state and content revision.
pub(in crate::ddraw::seven) static TEXTURE_TABLE: [Method; 6] = table!(
    texture_query,
    texture_add,
    texture_release,
    texture_handle,
    no3,
    load
);
type Texture = *mut *const Method;
unsafe fn surface_of(this: Texture) -> *mut Surface {
    unsafe { this.byte_sub(offset_of!(Surface, texture2)).cast() }
}
unsafe extern "system" fn texture_query(
    this: Texture,
    iid: *const [u8; 16],
    out: *mut *mut Surface,
) -> i32 {
    unsafe { surface::identify(surface_of(this), iid, out) }
}
unsafe extern "system" fn texture_add(this: Texture) -> u32 {
    unsafe { surface::retain(surface_of(this)) }
}
unsafe extern "system" fn texture_release(this: Texture) -> u32 {
    unsafe { drop_surface(surface_of(this)) }
}
unsafe extern "system" fn load(this: Texture, source: Texture) -> i32 {
    if source.is_null() || unsafe { *source != TEXTURE_TABLE.as_ptr() } {
        return INVALID;
    }
    unsafe {
        let dst = surface_of(this);
        let src = surface_of(source);
        if (*dst).desc.caps[0] & (*src).desc.caps[0] & surface::TEXTURE == 0 {
            return INVALID;
        }
        surface::blt(dst, ptr::null(), src, ptr::null(), 0, 0)
    }
}
unsafe extern "system" fn get_texture2(p: *mut HalDevice, stage: u32, out: *mut Texture) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    let mut tex = ptr::null_mut();
    unsafe {
        let hr = get_texture(p, stage, &mut tex);
        if hr == 0 {
            out.write(if tex.is_null() {
                ptr::null_mut()
            } else {
                &raw mut (*tex).texture2
            });
        }
        hr
    }
}
unsafe extern "system" fn set_texture2(p: *mut HalDevice, stage: u32, tex: Texture) -> i32 {
    unsafe {
        let s = if tex.is_null() {
            ptr::null_mut()
        } else if *tex == TEXTURE_TABLE.as_ptr() {
            surface_of(tex)
        } else {
            return INVALID;
        };
        set_texture(p, stage, s)
    }
}
