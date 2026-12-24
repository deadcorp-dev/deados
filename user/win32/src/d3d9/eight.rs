//! IDirect3D8 has no format selector on mode enumeration, no format
//! conversion method, and distinct structures for creation and capabilities.
use super::*;
use deados_bindings::d3d8 as abi;

pub(super) const DIRECT3D: Guid = crate::guid(0x1dd9e8da_1c77_4d40_b0cf_98fefdff9512);
pub(super) const DEVICE: Guid = crate::guid(0x7385e5df_8fe8_41d5_86b6_d7b48547b6cf);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Direct3DCreate8(version: u32) -> *mut Direct3D {
    // WoW64 on build 26300 accepts 8.0 and the 8.1 SDK range.
    if !matches!(version, 120 | 220..=319) {
        return ptr::null_mut();
    }
    new_factory(Api::Eight).unwrap_or(ptr::null_mut())
}

unsafe extern "system" fn identifier(
    this: *mut Direct3D,
    adapter: u32,
    flags: u32,
    out: *mut abi::AdapterIdentifier,
) -> i32 {
    let mut id = core::mem::MaybeUninit::uninit();
    unsafe {
        let hr = adapter_identifier(this, adapter, flags, id.as_mut_ptr());
        if hr != OK {
            return hr;
        }
        let id = id.assume_init();
        write(
            out,
            abi::AdapterIdentifier {
                driver: id.driver,
                description: id.description,
                driver_version: id.driver_version,
                vendor_id: id.vendor_id,
                device_id: id.device_id,
                sub_sys_id: id.sub_sys_id,
                revision: id.revision,
                device_identifier: id.device_identifier,
                whql_level: id.whql_level,
            },
        )
    }
}

unsafe extern "system" fn count(this: *mut Direct3D, adapter: u32) -> u32 {
    unsafe { mode_count(this, adapter, FMT_X8R8G8B8) }
}

unsafe extern "system" fn enumerate(
    this: *mut Direct3D,
    adapter: u32,
    index: u32,
    out: *mut DisplayMode,
) -> i32 {
    unsafe { enum_modes(this, adapter, FMT_X8R8G8B8, index, out) }
}

unsafe extern "system" fn check_device(
    this: *mut Direct3D,
    adapter: u32,
    kind: u32,
    display: u32,
    back: u32,
    windowed: i32,
) -> i32 {
    if back == FMT_UNKNOWN {
        return INVALID;
    }
    unsafe { check_type(this, adapter, kind, display, back, windowed) }
}

unsafe extern "system" fn format(
    this: *mut Direct3D,
    adapter: u32,
    kind: u32,
    display: u32,
    usage: u32,
    resource: u32,
    format: u32,
) -> i32 {
    if usage & !(USAGE_DYNAMIC | USAGE_RENDERTARGET | USAGE_DEPTHSTENCIL) != 0 {
        return NOT_AVAILABLE;
    }
    unsafe { check_format(this, adapter, kind, display, usage, resource, format) }
}

unsafe extern "system" fn multisample(
    this: *mut Direct3D,
    adapter: u32,
    kind: u32,
    format: u32,
    windowed: i32,
    samples: u32,
) -> i32 {
    unsafe {
        check_multisample(
            this,
            adapter,
            kind,
            format,
            windowed,
            samples,
            ptr::null_mut(),
        )
    }
}

pub(super) fn capabilities() -> abi::Caps {
    let mut c = caps();
    c.caps2 = 0x2008_0000; // DYNAMICTEXTURES | CANRENDERWINDOWED
    c.caps3 = 0;
    c.presentation_intervals = 0; // Only the default interval in windowed mode.
    c.primitive_misc_caps &= 0x8f0;
    c.raster_caps &= 0x2010;
    c.stencil_caps &= 0xff;
    c.vertex_shader_version = 0;
    c.max_vertex_shader_const = 0;
    c.pixel_shader_version = 0;
    c.pixel_shader_1x_max_value = 0.0;
    // SAFETY: through MaxPixelShaderValue both headers contain the same
    // sequence of 53 DWORDs and floats. No padding or D3DCAPS9 tail escapes.
    const { assert!(core::mem::offset_of!(Caps, dev_caps2) == size_of::<abi::Caps>()) }
    unsafe { ptr::read((&raw const c).cast::<abi::Caps>()) }
}

unsafe extern "system" fn get_caps(
    _: *mut Direct3D,
    adapter: u32,
    kind: u32,
    out: *mut abi::Caps,
) -> i32 {
    if adapter != 0 || out.is_null() {
        return INVALID;
    }
    if kind != HAL {
        return NOT_AVAILABLE;
    }
    unsafe { write(out, capabilities()) }
}

/// Only publish normalized parameters once the device or reset succeeds.
pub(super) unsafe fn parameters(
    params: *mut abi::PresentParameters,
    apply: impl FnOnce(&mut PresentParameters) -> i32,
) -> i32 {
    if params.is_null() {
        return INVALID;
    }
    let mut p = unsafe { params.read_unaligned() };
    if p.back_buffer_format == FMT_UNKNOWN
        || (p.windowed != 0 && p.full_screen_presentation_interval != 0)
    {
        return INVALID;
    }
    let mut common = PresentParameters {
        back_buffer_width: p.back_buffer_width,
        back_buffer_height: p.back_buffer_height,
        back_buffer_format: p.back_buffer_format,
        back_buffer_count: p.back_buffer_count,
        multi_sample_type: p.multi_sample_type,
        multi_sample_quality: 0,
        swap_effect: p.swap_effect,
        device_window: p.device_window,
        windowed: p.windowed,
        enable_auto_depth_stencil: p.enable_auto_depth_stencil,
        auto_depth_stencil_format: p.auto_depth_stencil_format,
        flags: p.flags,
        full_screen_refresh_rate: p.full_screen_refresh_rate,
        presentation_interval: p.full_screen_presentation_interval,
    };
    let hr = apply(&mut common);
    if hr == OK {
        p.back_buffer_width = common.back_buffer_width;
        p.back_buffer_height = common.back_buffer_height;
        p.back_buffer_count = common.back_buffer_count;
        p.device_window = common.device_window;
        unsafe { params.write_unaligned(p) };
    }
    hr
}

unsafe extern "system" fn create(
    this: *mut Direct3D,
    adapter: u32,
    kind: u32,
    focus: Handle,
    behavior: u32,
    params: *mut abi::PresentParameters,
    out: *mut *mut Device,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        parameters(params, |p| {
            create_device(this, adapter, kind, focus, behavior, p, out)
        })
    }
}

pub(super) static METHODS: [Method; 16] = [
    Method(d3d_query as _),
    Method(d3d_add as _),
    Method(d3d_release as _),
    Method(no2 as _), // RegisterSoftwareDevice
    Method(adapter_count as _),
    Method(identifier as _),
    Method(count as _),
    Method(enumerate as _),
    Method(adapter_mode as _),
    Method(check_device as _),
    Method(format as _),
    Method(multisample as _),
    Method(check_depth as _),
    Method(get_caps as _),
    Method(adapter_monitor as _),
    Method(create as _),
];
