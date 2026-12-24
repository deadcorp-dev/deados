//! IDirect3DDevice8. The methods shared verbatim with D3D9 have the
//! same parameter widths and calling convention, but different slots.
use super::*;
use deados_bindings::d3d8 as abi;

unsafe extern "system" fn cooperative(this: *mut Device) -> i32 {
    const DEVICE_NOT_RESET: i32 = 0x88760869u32 as i32;
    unsafe {
        let _guard = lock(this);
        if (*this).queries_lost {
            DEVICE_NOT_RESET
        } else {
            OK
        }
    }
}

unsafe extern "system" fn capabilities(_: *mut Device, out: *mut abi::Caps) -> i32 {
    unsafe { write(out, eight::capabilities()) }
}

unsafe extern "system" fn mode(this: *mut Device, out: *mut DisplayMode) -> i32 {
    unsafe { device_mode(this, 0, out) }
}

unsafe extern "system" fn resize(this: *mut Device, params: *mut abi::PresentParameters) -> i32 {
    unsafe { eight::parameters(params, |p| reset(this, p)) }
}

unsafe extern "system" fn back(
    this: *mut Device,
    index: u32,
    kind: u32,
    out: *mut *mut Level,
) -> i32 {
    unsafe { back_buffer(this, 0, index, kind, out) }
}

unsafe extern "system" fn set_ramp(this: *mut Device, flags: u32, ramp: *const GammaRamp) {
    unsafe { set_gamma(this, 0, flags, ramp) }
}

unsafe extern "system" fn get_ramp(this: *mut Device, out: *mut GammaRamp) {
    unsafe { get_gamma(this, 0, out) }
}

unsafe extern "system" fn create_texture(
    this: *mut Device,
    w: u32,
    h: u32,
    levels: u32,
    usage: u32,
    format: u32,
    pool: u32,
    out: *mut *mut Resource,
) -> i32 {
    if usage & USAGE_AUTOGEN != 0 {
        return INVALID;
    }
    unsafe {
        resource::create_texture(
            this,
            w,
            h,
            levels,
            usage,
            format,
            pool,
            out,
            ptr::null_mut(),
        )
    }
}

unsafe extern "system" fn create_buffer<const INDEX: bool>(
    this: *mut Device,
    length: u32,
    usage: u32,
    format: u32,
    pool: u32,
    out: *mut *mut Resource,
) -> i32 {
    unsafe {
        resource::create_buffer::<INDEX>(this, length, usage, format, pool, out, ptr::null_mut())
    }
}

unsafe extern "system" fn create_target(
    this: *mut Device,
    w: u32,
    h: u32,
    format: u32,
    samples: u32,
    lockable: i32,
    out: *mut *mut Level,
) -> i32 {
    unsafe {
        resource::create_render_target(
            this,
            w,
            h,
            format,
            samples,
            0,
            lockable,
            out,
            ptr::null_mut(),
        )
    }
}

unsafe extern "system" fn create_depth(
    this: *mut Device,
    w: u32,
    h: u32,
    format: u32,
    samples: u32,
    out: *mut *mut Level,
) -> i32 {
    unsafe { resource::create_depth(this, w, h, format, samples, 0, 0, out, ptr::null_mut()) }
}

unsafe extern "system" fn create_image(
    this: *mut Device,
    w: u32,
    h: u32,
    format: u32,
    out: *mut *mut Level,
) -> i32 {
    unsafe { resource::create_offscreen(this, w, h, format, POOL_SYSTEMMEM, out, ptr::null_mut()) }
}

/// Null color keeps the current target. Null depth unbinds it. Complete
/// all validation and any fallible readback before replacing either.
unsafe extern "system" fn targets(this: *mut Device, color: *mut Level, depth: *mut Level) -> i32 {
    unsafe {
        let _guard = lock(this);
        if !color.is_null()
            && (Level::device(color) != this || Level::usage(color) & USAGE_RENDERTARGET == 0)
        {
            return INVALID;
        }
        if !depth.is_null() {
            if Level::device(depth) != this || Level::usage(depth) != USAGE_DEPTHSTENCIL {
                return INVALID;
            }
            let target = if color.is_null() {
                (*this).target
            } else {
                color
            };
            let c = &*Level::image(target);
            let z = &*Level::image(depth);
            if z.width < c.width || z.height < c.height {
                return INVALID;
            }
        }
        if !color.is_null() && depth == (*this).depth && !preserve_depth(this, color) {
            return DEVICE_LOST;
        }
        let hr = bind_depth(this, depth);
        if hr == OK && !color.is_null() {
            bind_target(this, color);
        }
        hr
    }
}

unsafe extern "system" fn target(this: *mut Device, out: *mut *mut Level) -> i32 {
    unsafe { get_target(this, 0, out) }
}

unsafe extern "system" fn set_state(this: *mut Device, kind: u32, value: u32) -> i32 {
    match kind {
        153 => unsafe { set_software(this, value as i32) },
        10 | 40 | 47 | 164 if value != 0 => INVALID,
        1..=173 => unsafe { set_render_state(this, kind, value) },
        _ => INVALID,
    }
}

unsafe extern "system" fn get_state(this: *mut Device, kind: u32, out: *mut u32) -> i32 {
    match kind {
        153 => unsafe {
            let _guard = lock(this);
            write(out, get_software(this) as u32)
        },
        1..=173 => unsafe { get_render_state(this, kind, out) },
        _ => INVALID,
    }
}

/// Before D3D9, address and filter controls were texture stage states.
fn sampler(kind: u32) -> Option<u32> {
    match kind {
        13 | 14 => Some(kind - 12), // ADDRESSU/V
        25 => Some(3),              // ADDRESSW
        15..=21 => Some(kind - 11), // BORDERCOLOR through MAXANISOTROPY
        _ => None,
    }
}

pub(super) unsafe extern "system" fn get_stage(
    this: *mut Device,
    stage: u32,
    kind: u32,
    out: *mut u32,
) -> i32 {
    if stage >= 8 || !matches!(kind, 1..=11 | 13..=28) {
        return INVALID;
    }
    unsafe {
        match sampler(kind) {
            Some(id) => get_sampler_state(this, stage, id, out),
            None => get_stage_state(this, stage, kind, out),
        }
    }
}

pub(super) unsafe extern "system" fn set_stage(
    this: *mut Device,
    stage: u32,
    kind: u32,
    value: u32,
) -> i32 {
    if stage >= 8 || !matches!(kind, 1..=11 | 13..=28) {
        return INVALID;
    }
    unsafe {
        match sampler(kind) {
            Some(id) => set_sampler_state(this, stage, id, value),
            None => set_stage_state(this, stage, kind, value),
        }
    }
}

unsafe extern "system" fn stream(
    this: *mut Device,
    index: u32,
    vb: *mut Resource,
    stride: u32,
) -> i32 {
    unsafe { set_stream(this, index, vb, 0, stride) }
}

unsafe extern "system" fn read_stream(
    this: *mut Device,
    index: u32,
    vb: *mut *mut Resource,
    stride: *mut u32,
) -> i32 {
    let mut offset = 0;
    unsafe { get_stream(this, index, vb, &mut offset, stride) }
}

unsafe extern "system" fn indexed(
    this: *mut Device,
    kind: u32,
    min: u32,
    vertices: u32,
    start: u32,
    count: u32,
) -> i32 {
    unsafe { draw_indexed(this, kind, 0, min, vertices, start, count) }
}

// Pixel shader zero selects the fixed-function texture pipeline.
unsafe extern "system" fn set_pixel(_: *mut Device, handle: u32) -> i32 {
    if handle == 0 { OK } else { INVALID }
}

unsafe extern "system" fn get_pixel(_: *mut Device, out: *mut u32) -> i32 {
    unsafe { write(out, 0) }
}

unsafe extern "system" fn process_vertices(
    _: *mut Device,
    _: u32,
    _: u32,
    _: u32,
    _: *mut Resource,
    _: u32,
) -> i32 {
    INVALID
}

pub(super) static METHODS: [Method; 97] = [
    Method(query as _),
    Method(add as _),
    Method(release as _),
    Method(cooperative as _),
    Method(texture_memory as _),
    Method(no2 as _), // ResourceManagerDiscardBytes
    Method(direct3d as _),
    Method(capabilities as _),
    Method(mode as _),
    Method(creation as _),
    Method(no4 as _), // SetCursorProperties
    Method(cursor_position as _),
    Method(show_cursor as _),
    Method(no3 as _), // CreateAdditionalSwapChain
    Method(resize as _),
    Method(present as _),
    Method(back as _),
    Method(no2 as _), // GetRasterStatus
    Method(set_ramp as _),
    Method(get_ramp as _),
    Method(create_texture as _),
    Method(no9 as _), // CreateVolumeTexture
    Method(no7 as _), // CreateCubeTexture
    Method(create_buffer::<false> as _),
    Method(create_buffer::<true> as _),
    Method(create_target as _),
    Method(create_depth as _),
    Method(create_image as _),
    Method(resource::copy_rects as _),
    Method(resource::update_texture as _),
    Method(no2 as _), // GetFrontBuffer
    Method(targets as _),
    Method(target as _),
    Method(get_depth as _),
    Method(begin_scene as _),
    Method(end_scene as _),
    Method(clear as _),
    Method(set_transform as _),
    Method(get_transform as _),
    Method(multiply_transform as _),
    Method(set_viewport as _),
    Method(get_viewport as _),
    Method(set_material as _),
    Method(get_material as _),
    Method(lighting::set as _),
    Method(lighting::get as _),
    Method(lighting::enable as _),
    Method(lighting::enabled as _),
    Method(no3 as _), // SetClipPlane
    Method(no3 as _), // GetClipPlane
    Method(set_state as _),
    Method(get_state as _),
    Method(no1 as _), // BeginStateBlock
    Method(no2 as _), // EndStateBlock
    Method(no2 as _), // ApplyStateBlock
    Method(no2 as _), // CaptureStateBlock
    Method(no2 as _), // DeleteStateBlock
    Method(no3 as _), // CreateStateBlock
    Method(no2 as _), // SetClipStatus
    Method(no2 as _), // GetClipStatus
    Method(get_texture as _),
    Method(set_texture as _),
    Method(get_stage as _),
    Method(set_stage as _),
    Method(validate_device as _),
    Method(no4 as _), // GetInfo
    Method(no3 as _), // SetPaletteEntries
    Method(no3 as _), // GetPaletteEntries
    Method(no2 as _), // SetCurrentTexturePalette
    Method(no2 as _), // GetCurrentTexturePalette
    Method(draw_primitive as _),
    Method(indexed as _),
    Method(draw_primitive_up as _),
    Method(draw_indexed_up as _),
    Method(process_vertices as _),
    Method(no5 as _), // CreateVertexShader
    Method(declaration::set_fvf as _),
    Method(declaration::get_fvf as _),
    Method(no2 as _), // DeleteVertexShader
    Method(no4 as _), // SetVertexShaderConstant
    Method(no4 as _), // GetVertexShaderConstant
    Method(no4 as _), // GetVertexShaderDeclaration
    Method(no4 as _), // GetVertexShaderFunction
    Method(stream as _),
    Method(read_stream as _),
    Method(bind_indices as _),
    Method(read_indices as _),
    Method(no3 as _), // CreatePixelShader
    Method(set_pixel as _),
    Method(get_pixel as _),
    Method(no2 as _), // DeletePixelShader
    Method(no4 as _), // SetPixelShaderConstant
    Method(no4 as _), // GetPixelShaderConstant
    Method(no4 as _), // GetPixelShaderFunction
    Method(no4 as _), // DrawRectPatch
    Method(no4 as _), // DrawTriPatch
    Method(no2 as _), // DeletePatch
];
