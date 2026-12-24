//! Legacy Direct3D HAL for execute buffers and immediate mode on x86.
use super::*;
use crate::{
    Rect,
    d3d9::legacy::{Renderer, TEXTURE_STAGES},
};
use deados_bindings::{
    d3d9::{Light, Material, Matrix, Viewport},
    ddraw::{DeviceDesc7, PrimitiveCaps},
};
use surface::{Surface, drop_surface};
mod buffer;
pub(super) mod dx6;
use buffer::{create as create_buffer, draw_strided, draw_vb, indexed_strided, indexed_vb};
use dx6::dx5;

pub(super) const HAL: [u8; 16] = guid(0x84e63de0_46aa_11cf_816f_0000c020156e);
const DEVICE7: [u8; 16] = guid(0xf5049e79_4861_11d2_a407_00a0c90629a8);

// These four fixed-function records retained their SDK layout in D3D9.
const _: () = {
    assert!(size_of::<Material>() == 68 && size_of::<Light>() == 104);
    assert!(size_of::<Matrix>() == 64 && size_of::<Viewport>() == 24);
    assert!(offset_of!(Viewport, min_z) == 16);
};

interface!(d3d7, false);
pub(in crate::ddraw) static D3D_TABLE: [Method; 8] = table!(
    query_interface,
    retain,
    drop_interface,
    enumerate_devices,
    create_device,
    create_buffer,
    depth_formats,
    no1
);

static METHODS: [Method; 49] = table!(
    identify,
    add_device,
    drop_device,
    caps,
    formats,
    begin,
    end,
    get_parent,
    no3,
    get_target,
    clear,
    set_transform,
    get_transform,
    set_viewport,
    multiply,
    get_viewport,
    set_material,
    get_material,
    set_light,
    get_light,
    set_state,
    get_state,
    no1,
    no2,
    no2,
    draw,
    indexed,
    no2,
    no2,
    draw_strided,
    indexed_strided,
    draw_vb,
    indexed_vb,
    no6,
    get_texture,
    set_texture,
    get_stage,
    set_stage,
    validate,
    no2,
    no2,
    no2,
    no3,
    no6,
    enable,
    enabled,
    no3,
    no3,
    no4
);

fn description() -> DeviceDesc7 {
    let primitive = PrimitiveCaps {
        size: size_of::<PrimitiveCaps>() as u32,
        z_cmp: 0xff,        // all eight D3DCMP functions
        misc: 0x70,         // cull none, CW, CCW
        filter: 0x03000300, // point and linear minification and magnification
        address: 0x1f,      // wrap, mirror, clamp, border, independent UV
        ..Default::default()
    };
    DeviceDesc7 {
        caps: 0x641, // FLOATTLVERTEX, TLVERTEXSYSTEMMEMORY, TEXTUREVIDEOMEMORY, DRAWPRIMTLVERTEX
        lines: primitive,
        triangles: primitive,
        render_bits: 0x100,
        depth_bits: 0x500, // DDBD_16 | DDBD_32
        stencil: 0xff,     // KEEP through DECR
        min_width: 1,
        min_height: 1,
        max_width: 8192,
        max_height: 8192,
        max_aspect: 8192,
        max_anisotropy: 1,
        fvf: TEXTURE_STAGES as u32, // D3DFVFCAPS_TEXCOORDCOUNTMASK
        texture_ops: 0x4f,          // DISABLE, SELECTARG1/2, MODULATE and ADD
        stages: TEXTURE_STAGES as u16,
        textures: TEXTURE_STAGES as u16,
        active_lights: 8,
        vertex_processing: crate::d3d9::LIGHT_CAPS,
        guid: HAL,
        ..Default::default()
    }
}
type EnumDevice = unsafe extern "system" fn(*mut u8, *mut u8, *mut DeviceDesc7, Handle) -> i32;
unsafe extern "system" fn enumerate_devices(
    _: Handle,
    callback: Option<EnumDevice>,
    ctx: Handle,
) -> i32 {
    let Some(f) = callback else {
        return INVALID;
    };
    let mut desc = *b"DeadOS Direct3D HAL\0";
    let mut name = *b"Direct3D HAL\0";
    unsafe {
        f(
            desc.as_mut_ptr(),
            name.as_mut_ptr(),
            &mut description(),
            ctx,
        )
    };
    0
}

#[repr(C)]
pub(super) struct HalDevice {
    table: *const Method,
    refs: AtomicU32,
    target: *mut Surface,
    depth: *mut Surface,
    // Protected by the target's parent guard.
    buffer: *mut buffer::Buffer,
    viewports: dx6::Viewports,
    batch: Option<dx6::Batch>,
    texture_handle: u32,
    material_handle: u32,
    texture_blend: u32,
    execute_id: u64,
    matrices: dx6::execute::Matrices,
}

unsafe extern "system" fn create_device(
    this: *mut *const Method,
    iid: *const [u8; 16],
    target: *mut Surface,
    out: *mut *mut HalDevice,
) -> i32 {
    unsafe { make_device(owner(this), iid, target, out, surface::Version::Seven) }
}

unsafe fn make_device(
    d: *mut Device,
    iid: *const [u8; 16],
    target: *mut Surface,
    out: *mut *mut HalDevice,
    version: surface::Version,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    if iid.is_null() || !unsafe { Surface::belongs(target, d) && (*target).version == version } {
        return INVALID;
    }
    if unsafe { iid.read_unaligned() } != HAL {
        return UNSUPPORTED;
    }
    let (table, report) = match version {
        surface::Version::One => (dx5::DEVICE_TABLE.as_ptr(), 2),
        surface::Version::Four => (dx6::DEVICE_TABLE.as_ptr(), 3),
        surface::Version::Seven => (METHODS.as_ptr(), 7),
    };
    unsafe { attach_device(target, table, report, out) }
}

pub(super) unsafe fn query_hal(target: *mut Surface, out: *mut *mut HalDevice) -> i32 {
    unsafe { attach_device(target, dx6::execute::DEVICE_TABLE.as_ptr(), 1, out) }
}

unsafe fn attach_device(
    target: *mut Surface,
    table: *const Method,
    report: u32,
    out: *mut *mut HalDevice,
) -> i32 {
    let s = unsafe { &*target };
    let d = s.owner;
    if s.desc.caps[0] & surface::TARGET == 0 {
        return dd(100);
    }
    if s.desc.caps[0] & surface::SYSTEM != 0 {
        return dd(747);
    }
    let window = unsafe { (*d).window.load(Ordering::Acquire) };
    if window == 0 {
        return UNSUPPORTED;
    }
    let _guard = s.guard();
    let state = unsafe { &mut *s.state() };
    if report == 1 && !state.original_device.is_null() {
        unsafe {
            surface::retain(target);
            out.write(state.original_device);
        }
        return 0;
    }
    if let Err(e) = state.available() {
        return e;
    }
    if state.renderer.is_some() {
        return surface::BUSY;
    }
    // CreateDevice captures the plane that is attached now, even when the
    // application subsequently changes the surface's attachment list.
    let z = state.attached;
    let depth = if z.is_null() {
        None
    } else {
        // Attachments are distinct depth-only surfaces from this parent.
        let plane = unsafe { &mut *(*z).state() };
        if let Err(e) = plane.available() {
            return e;
        }
        if plane.depth.is_some() {
            return surface::BUSY;
        }
        if unsafe { (*z).desc.caps[0] } & surface::SYSTEM != 0 {
            return dd(746);
        }
        Some((unsafe { (*z).desc.format.bits }, &mut plane.pixels))
    };
    // Execute buffers do not retain the surface. Use a generation
    // independent of its address so a recycled target cannot accept them.
    let execute_id = if report == 1 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let Ok(id) = NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        else {
            return MEMORY;
        };
        id
    } else {
        0
    };
    let mut device = ptr::null_mut();
    let hr = unsafe {
        object(
            HalDevice {
                table,
                refs: AtomicU32::new(1),
                target,
                depth: z,
                buffer: ptr::null_mut(),
                viewports: dx6::Viewports::default(),
                batch: None,
                texture_handle: 0,
                material_handle: 0,
                execute_id,
                matrices: dx6::execute::Matrices::default(),
                texture_blend: 2, // D3DTBLEND_MODULATE
            },
            &mut device,
        )
    };
    if hr != 0 {
        return hr;
    }
    let (renderer, binding) = match Renderer::new(
        report,
        window,
        s.desc.width,
        s.desc.height,
        &mut state.pixels,
        depth,
    ) {
        Ok(pair) => pair,
        Err(e) => {
            unsafe { destroy(device) };
            return e;
        }
    };
    unsafe {
        if let Some(binding) = binding {
            surface::hold_plane(z);
            (*(*z).state()).depth = Some(binding);
        }
        surface::retain(target);
        out.write(device);
    }
    if report == 1 {
        state.original_device = device;
    }
    state.renderer = Some(renderer);
    0
}

// The final surface Release owns the guard and the renderer. The original
// device has no separately retained target, depth attachment or vertex buffer.
pub(super) unsafe fn destroy_original(p: *mut HalDevice) {
    unsafe {
        dx5::remove_device(p);
        (*p).viewports.detach_all();
        destroy(p);
    }
}

unsafe extern "system" fn identify(
    p: *mut HalDevice,
    iid: *const [u8; 16],
    out: *mut *mut HalDevice,
) -> i32 {
    if iid.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        let id = match (*(*p).target).version {
            surface::Version::One => dx5::DEVICE2,
            surface::Version::Four => dx6::DEVICE3,
            surface::Version::Seven => DEVICE7,
        };
        let requested = iid.read_unaligned();
        if requested != IUNKNOWN && requested != id {
            return NO_INTERFACE;
        }
        add_device(p);
        out.write(p);
    }
    0
}
unsafe extern "system" fn add_device(p: *mut HalDevice) -> u32 {
    unsafe { (*p).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe extern "system" fn drop_device(p: *mut HalDevice) -> u32 {
    let refs = unsafe { (*p).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if refs == 0 {
        unsafe {
            let target = (*p).target;
            let textures = {
                let _guard = (*target).guard();
                dx5::remove_device(p);
                (*p).viewports.detach_all();
                let state = &mut *(*target).state();
                let z = (*p).depth;
                if !z.is_null() {
                    let plane = &mut *(*z).state();
                    if let Some(binding) = plane.depth.take() {
                        plane.lost = !binding.detach(&mut plane.pixels);
                    }
                    surface::release_plane(z);
                }
                if let Some(renderer) = state.renderer.take() {
                    state.lost = !renderer.detach(&mut state.pixels);
                }
                core::mem::take(&mut state.textures)
            };
            for texture in textures {
                if !texture.is_null() {
                    drop_surface(texture);
                }
            }
            if !(*p).buffer.is_null() {
                buffer::release_buffer((*p).buffer);
            }
            drop_surface(target);
            destroy(p);
        }
    }
    refs
}
unsafe extern "system" fn caps(_: Handle, out: *mut DeviceDesc7) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(description()) };
    0
}
type EnumFormat = unsafe extern "system" fn(*mut PixelFormat, Handle) -> i32;
unsafe extern "system" fn depth_formats(
    _: Handle,
    iid: *const [u8; 16],
    callback: Option<EnumFormat>,
    ctx: Handle,
) -> i32 {
    let Some(f) = callback else {
        return INVALID;
    };
    if iid.is_null() {
        return INVALID;
    }
    if unsafe { iid.read_unaligned() } != HAL {
        return UNSUPPORTED;
    }
    for mut pf in [depth::D24S8, depth::D16] {
        if unsafe { f(&mut pf, ctx) } == 0 {
            break;
        }
    }
    0
}

unsafe extern "system" fn formats(_: Handle, callback: Option<EnumFormat>, ctx: Handle) -> i32 {
    let Some(f) = callback else {
        return INVALID;
    };
    unsafe { f(&mut rgb(32), ctx) };
    0
}
unsafe extern "system" fn get_parent(p: *mut HalDevice, out: *mut *mut Device) -> i32 {
    unsafe {
        let id = match (*(*p).target).version {
            surface::Version::One => &dx5::D3D2,
            surface::Version::Four => &dx6::D3D3,
            surface::Version::Seven => &D3D7,
        };
        query((*(*p).target).owner, id, out)
    }
}
unsafe extern "system" fn get_target(p: *mut HalDevice, out: *mut *mut Surface) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        surface::retain((*p).target);
        out.write((*p).target)
    };
    0
}

/// A live device retains exactly one target. Its guard serializes renderer
/// access and both texture references. No operation here calls user code.
unsafe fn with_target(
    p: *mut HalDevice,
    f: impl FnOnce(&mut Renderer, &mut [*mut Surface; TEXTURE_STAGES]) -> i32,
) -> i32 {
    let target = unsafe { &*(*p).target };
    let _guard = target.guard();
    unsafe { with_locked_target(p, f) }
}

// A viewport can only reach the device through a weak pointer protected
// by this same guard. Keep that guard across lookup and rendering.
unsafe fn with_locked_target(
    p: *mut HalDevice,
    f: impl FnOnce(&mut Renderer, &mut [*mut Surface; TEXTURE_STAGES]) -> i32,
) -> i32 {
    let state = unsafe { &mut *(*(*p).target).state() };
    if let Err(e) = state.available() {
        return e;
    }
    let z = unsafe { (*p).depth };
    if !z.is_null() {
        if let Err(e) = unsafe { &*(*z).state() }.available() {
            return e;
        }
    }
    let Some(renderer) = &mut state.renderer else {
        return INVALID;
    };
    f(renderer, &mut state.textures)
}

unsafe extern "system" fn begin(p: *mut HalDevice) -> i32 {
    unsafe { with_target(p, |r, _| if r.begin() { 0 } else { dd(760) }) }
}
unsafe extern "system" fn end(p: *mut HalDevice) -> i32 {
    unsafe { with_target(p, |r, _| if r.end() { 0 } else { dd(761) }) }
}
unsafe extern "system" fn clear(
    p: *mut HalDevice,
    n: u32,
    rects: *const Rect,
    flags: u32,
    color: u32,
    z: f32,
    stencil: u32,
) -> i32 {
    unsafe {
        with_target(p, |r, _| {
            if let Err(hr) = clear_planes(r, flags) {
                return hr;
            }
            r.clear(n, rects, flags, color, z, stencil)
        })
    }
}

fn clear_planes(r: &Renderer, flags: u32) -> Result<(), i32> {
    if flags & 6 != 0 && !r.has_depth() {
        return Err(dd(2070));
    }
    if flags & 4 != 0 && !r.has_stencil() {
        return Err(dd(2071));
    }
    Ok(())
}

macro_rules! state_method {
    ($name:ident($($arg:ident:$ty:ty),*)) => {
        unsafe extern "system" fn $name(p: *mut HalDevice, $($arg: $ty),*) -> i32 {
            unsafe { with_target(p, |r, _| r.$name($($arg),*)) }
        }
    }
}
state_method!(set_viewport(v: *const Viewport));
state_method!(get_viewport(v: *mut Viewport));
state_method!(set_material(m: *const Material));
state_method!(get_material(m: *mut Material));
state_method!(set_light(index: u32, v: *const Light));
state_method!(get_light(index: u32, v: *mut Light));
state_method!(enable(index: u32, value: i32));
state_method!(enabled(index: u32, value: *mut i32));

macro_rules! transform {
    ($name:ident,$ty:ty) => {
        unsafe extern "system" fn $name(p: *mut HalDevice, kind: u32, m: $ty) -> i32 {
            let slot = match kind {
                1 => 256,
                2 | 3 | 16..=23 => kind,
                _ => return UNSUPPORTED,
            };
            unsafe { with_target(p, |r, _| r.$name(slot, m)) }
        }
    };
}
transform!(set_transform, *const Matrix);
transform!(get_transform, *mut Matrix);
transform!(multiply, *const Matrix);

fn render_state(kind: u32) -> bool {
    matches!(
        kind,
        7..=9 | 14..=16 | 19..=20 | 22..=25 | 27..=29 | 34..=38 | 52..=60
            | 136..=137 | 139..=143 | 145..=148
    )
}
unsafe extern "system" fn set_state(p: *mut HalDevice, kind: u32, value: u32) -> i32 {
    unsafe { with_target(p, |r, _| apply_state(r, kind, value)) }
}

fn apply_state(r: &mut Renderer, kind: u32, value: u32) -> i32 {
    if !render_state(kind)
        || kind == 7 && (value > 1 || value != 0 && !r.has_depth())
        || kind == 52 && value != 0 && !r.has_stencil()
    {
        return UNSUPPORTED;
    }
    unsafe { r.set_state(kind, value) }
}
unsafe extern "system" fn get_state(p: *mut HalDevice, kind: u32, out: *mut u32) -> i32 {
    if !render_state(kind) {
        return UNSUPPORTED;
    }
    unsafe { with_target(p, |r, _| r.get_state(kind, out)) }
}

unsafe extern "system" fn set_texture(p: *mut HalDevice, stage: u32, tex: *mut Surface) -> i32 {
    if stage as usize >= TEXTURE_STAGES {
        return UNSUPPORTED;
    }
    unsafe {
        if !tex.is_null()
            && (!Surface::belongs(tex, (*(*p).target).owner)
                || (*tex).version != (*(*p).target).version
                || (*tex).desc.caps[0] & surface::TEXTURE == 0)
        {
            return INVALID;
        }
        with_target(p, |r, textures| {
            let slot = &mut textures[stage as usize];
            if tex == *slot {
                return 0;
            }
            let hr = r.unbind(stage as usize);
            if hr != 0 {
                return hr;
            }
            if !tex.is_null() {
                surface::retain(tex);
            }
            let old = core::mem::replace(slot, tex);
            if !old.is_null() {
                drop_surface(old);
            }
            0
        })
    }
}
unsafe extern "system" fn get_texture(
    p: *mut HalDevice,
    stage: u32,
    out: *mut *mut Surface,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    if stage as usize >= TEXTURE_STAGES {
        return UNSUPPORTED;
    }
    unsafe {
        with_target(p, |_, textures| {
            let texture = textures[stage as usize];
            if !texture.is_null() {
                surface::retain(texture);
            }
            out.write(texture);
            0
        })
    }
}
fn stage_state(stage: u32, kind: u32) -> bool {
    stage < TEXTURE_STAGES as u32 && matches!(kind, 1..=6 | 11 | 13..=21 | 24)
}
unsafe extern "system" fn get_stage(
    p: *mut HalDevice,
    stage: u32,
    kind: u32,
    out: *mut u32,
) -> i32 {
    if !stage_state(stage, kind) {
        return UNSUPPORTED;
    }
    unsafe {
        with_target(p, |r, _| {
            let hr = r.get_stage(stage, kind, out);
            if hr == 0 && kind == 18 {
                out.write_unaligned(out.read_unaligned() + 1);
            }
            hr
        })
    }
}
unsafe extern "system" fn set_stage(p: *mut HalDevice, stage: u32, kind: u32, value: u32) -> i32 {
    if !stage_state(stage, kind) {
        return UNSUPPORTED;
    }
    // D3DTFP_NONE, POINT and LINEAR start at 1 in Direct3D 7.
    let mapped = match kind {
        18 if (1..=3).contains(&value) => value - 1,
        18 => return INVALID,
        16 | 17 if !(1..=2).contains(&value) => return UNSUPPORTED,
        _ => value,
    };
    unsafe { with_target(p, |r, _| r.set_stage(stage, kind, mapped)) }
}

// Called under the target guard. Direct3D 7 owns its indexed lights and
// Execute uses the explicit viewport supplied with each command stream.
unsafe fn bind_viewport_lights(p: *mut HalDevice, r: &mut Renderer) -> i32 {
    unsafe {
        if (*p).table == dx5::DEVICE_TABLE.as_ptr() || (*p).table == dx6::DEVICE_TABLE.as_ptr() {
            (*p).viewports.bind_lights(r)
        } else {
            0
        }
    }
}

// Only texture surfaces can be bound. They are distinct from the target
// and are protected by the same DirectDraw guard. Refresh a modified
// texture even when the application keeps it bound through Lock or Blt.
unsafe fn sampled(p: *mut HalDevice, f: impl FnOnce(&mut Renderer) -> i32) -> i32 {
    unsafe {
        with_target(p, |r, slots| {
            let hr = bind_viewport_lights(p, r);
            if hr != 0 {
                return hr;
            }
            let mut textures = *slots;
            if (*p).table == dx5::DEVICE_TABLE.as_ptr() {
                textures[0] = match dx5::bound_texture(p, r) {
                    Ok(t) => t,
                    Err(hr) => return hr,
                };
            }
            for (stage, &tex) in textures.iter().enumerate() {
                if !r.stage_enabled(stage) {
                    break;
                }
                let Some(texture) = tex.as_ref() else {
                    continue;
                };
                let state = &*texture.state();
                if let Err(e) = state.available() {
                    return e;
                }
                let hr = if stage == 1 && tex == textures[0] {
                    r.share_base()
                } else {
                    r.upload(
                        stage,
                        texture.desc.width,
                        texture.desc.height,
                        state.revision,
                        &state.pixels,
                    )
                };
                if hr != 0 {
                    return hr;
                }
            }
            f(r)
        })
    }
}
unsafe extern "system" fn validate(p: *mut HalDevice, passes: *mut u32) -> i32 {
    unsafe { sampled(p, |r| r.validate(passes)) }
}
unsafe extern "system" fn draw(
    p: *mut HalDevice,
    kind: u32,
    fvf: u32,
    data: *const u8,
    n: u32,
    flags: u32,
) -> i32 {
    if flags != 0 {
        return UNSUPPORTED;
    }
    unsafe {
        buffer::submit(p, ptr::null_mut(), |r| {
            r.draw(kind, fvf, data, n, ptr::null(), n)
        })
    }
}
unsafe extern "system" fn indexed(
    p: *mut HalDevice,
    kind: u32,
    fvf: u32,
    data: *const u8,
    vertices: u32,
    indices: *const u16,
    n: u32,
    flags: u32,
) -> i32 {
    if flags != 0 {
        return UNSUPPORTED;
    }
    if indices.is_null() {
        return INVALID;
    }
    unsafe {
        buffer::submit(p, ptr::null_mut(), |r| {
            r.draw(kind, fvf, data, vertices, indices, n)
        })
    }
}
