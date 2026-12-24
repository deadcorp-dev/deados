//! Windowed Direct3D 7 and 8 (x86), 9 and 9Ex. One HAL adapter supports indexed
//! fixed-function draws, depth and stencil, two texture stages and direct
//! or GDI presentation. The 9 interfaces accept subsets of Shader Models 2 and 3.
//! State blocks and full-screen swap chains report failure.
mod child;
mod declaration;
mod depth;
mod device;
pub(crate) use device::blit;
#[cfg(target_arch = "x86")]
pub(crate) use device::v7 as legacy;
#[cfg(target_arch = "x86")]
mod eight;
mod ex;
mod frequency;
mod lighting;
mod queries;
mod raster;
mod resource;
mod shader;

use crate::Handle;
use alloc::alloc::{Layout, alloc, dealloc};
use core::{
    ptr,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};
use deados_bindings::d3d9::*;
pub(crate) use device::Device;

const STREAMS: usize = 16;
// D3DVTXPCAPS_DIRECTIONALLIGHTS | D3DVTXPCAPS_POSITIONALLIGHTS
pub(crate) const LIGHT_CAPS: u32 = 0x8 | 0x10;
type Guid = [u8; 16];
pub(super) const OK: i32 = 0;
pub(super) const NO_INTERFACE: i32 = 0x80004002u32 as i32;
pub(super) const POINTER: i32 = 0x80004003u32 as i32;
pub(super) const MEMORY: i32 = 0x8007000eu32 as i32;
pub(super) const DEVICE_LOST: i32 = 0x88760868u32 as i32;
pub(super) const INVALID: i32 = 0x8876086cu32 as i32;
pub(super) const NOT_AVAILABLE: i32 = 0x8876086au32 as i32;
pub(super) const NOT_FOUND: i32 = 0x88760866u32 as i32;
pub(super) const VIDEO_MEMORY: i32 = 0x8876017cu32 as i32;
pub(super) const COLOR_OPERATION: i32 = 0x88760819u32 as i32;
pub(super) const COLOR_ARGUMENT: i32 = 0x8876081au32 as i32;
pub(super) const ALPHA_OPERATION: i32 = 0x8876081bu32 as i32;
pub(super) const ALPHA_ARGUMENT: i32 = 0x8876081cu32 as i32;
pub(super) const TEXTURE_FILTER: i32 = 0x88760822u32 as i32;

pub(super) const UNKNOWN: Guid = crate::guid(0x00000000_0000_0000_c000_000000000046);
const DIRECT3D: Guid = crate::guid(0x81bdcbca_64d4_426d_ae8d_ad0147f4275c);
const DIRECT3D_EX: Guid = crate::guid(0x02177241_69fc_400c_8ff1_93a44df6861d);
const DEVICE_EX: Guid = crate::guid(0xb18b10ce_2649_405a_870f_95f777d4313a);
const SWAP_CHAIN_EX: Guid = crate::guid(0x91886caf_1c3d_4d2e_a0ab_3e4c7d8d3303);
pub(super) const DEVICE: Guid = crate::guid(0xd0223b96_bf7a_43fd_92bd_a43b0d82b9eb);
pub(super) const RESOURCE: Guid = crate::guid(0x05eec05d_8f7d_4362_b999_d1baf357c704);
pub(super) const BASE_TEXTURE: Guid = crate::guid(0x580ca87e_1d3c_4d54_991d_b7d3e3c298ce);
pub(super) const TEXTURE: Guid = crate::guid(0x85c31227_3de5_4f00_9b3a_f11ac38c18b5);
pub(super) const SURFACE: Guid = crate::guid(0x0cfbaf3a_9ff6_429a_99b3_a2796af8b89b);
pub(super) const INDEX_BUFFER: Guid = crate::guid(0x7c9dd65e_d3f7_4529_acee_785830acde35);
pub(super) const VERTEX_BUFFER: Guid = crate::guid(0xb64bb1b5_fd70_4df6_bf91_19d0a12455e3);
pub(super) const SWAP_CHAIN: Guid = crate::guid(0x794950f2_adfc_458a_905e_10a10b0b503b);
// Stable identity for the single DeadOS adapter.
const ADAPTER_ID: Guid = crate::guid(0x6b0e6a0d_3a1f_4c55_9d2e_5f6a1d3b9c41);

pub(super) const FMT_UNKNOWN: u32 = 0;
pub(super) const FMT_A8R8G8B8: u32 = 21;
pub(super) const FMT_X8R8G8B8: u32 = 22;
const FMT_R5G6B5: u32 = 23;
const FMT_X1R5G5B5: u32 = 24;
const FMT_A1R5G5B5: u32 = 25;
const FMT_A4R4G4B4: u32 = 26;

fn packed_color(format: u32) -> bool {
    matches!(
        format,
        FMT_R5G6B5 | FMT_X1R5G5B5 | FMT_A1R5G5B5 | FMT_A4R4G4B4
    )
}
pub(super) const FMT_D24S8: u32 = 75;
pub(super) const FMT_D24X8: u32 = 77;
pub(super) const FMT_D16: u32 = 80;
pub(super) const FMT_VERTEXDATA: u32 = 100;
pub(super) const FMT_INDEX16: u32 = 101;
pub(super) const FMT_INDEX32: u32 = 102;
pub(super) const HAL: u32 = 1;
pub(super) const POOL_DEFAULT: u32 = 0;
pub(super) const POOL_MANAGED: u32 = 1;
pub(super) const POOL_SYSTEMMEM: u32 = 2;
pub(super) const POOL_SCRATCH: u32 = 3;
pub(super) const USAGE_RENDERTARGET: u32 = 0x1;
pub(super) const USAGE_DEPTHSTENCIL: u32 = 2;
pub(super) const USAGE_DYNAMIC: u32 = 0x200;
pub(super) const USAGE_AUTOGEN: u32 = 0x400;
const QUERY_SRGB_READ: u32 = 0x0001_0000;
const QUERY_SRGB_WRITE: u32 = 0x0004_0000;
pub(super) const RTYPE_SURFACE: u32 = 1;
pub(super) const RTYPE_TEXTURE: u32 = 3;
pub(super) const RTYPE_VERTEXBUFFER: u32 = 6;
pub(super) const RTYPE_INDEXBUFFER: u32 = 7;

pub(super) fn depth_format(format: u32) -> bool {
    matches!(format, FMT_D16 | FMT_D24X8 | FMT_D24S8)
}

fn compression(format: u32) -> Option<deados_softgl::BlockFormat> {
    use deados_softgl::BlockFormat::*;
    match &format.to_le_bytes() {
        b"DXT1" => Some(Bc1),
        b"DXT2" | b"DXT3" => Some(Bc2),
        b"DXT4" | b"DXT5" => Some(Bc3),
        _ => None,
    }
}

pub(super) fn color_format(format: u32) -> bool {
    matches!(format, FMT_A8R8G8B8 | FMT_X8R8G8B8)
}

#[repr(transparent)]
#[derive(Clone, Copy)]
pub(super) struct Method(pub(super) *const ());
// SAFETY: immutable vtables contain only static system-ABI functions.
unsafe impl Sync for Method {}

/// Each Ex vtable starts with the complete original interface.
#[repr(C)]
struct Extended<const BASE: usize, const EXTRA: usize> {
    base: [Method; BASE],
    extra: [Method; EXTRA],
}

// Arity-specific stubs keep x86 stdcall stack cleanup exact. Every
// parameter of the stubbed methods occupies one native slot.
pub(super) unsafe extern "system" fn no1(_: usize) -> i32 {
    INVALID
}
pub(super) unsafe extern "system" fn no2(_: usize, _: usize) -> i32 {
    INVALID
}
pub(super) unsafe extern "system" fn no3(_: usize, _: usize, _: usize) -> i32 {
    INVALID
}
pub(super) unsafe extern "system" fn no4(_: usize, _: usize, _: usize, _: usize) -> i32 {
    INVALID
}
pub(super) unsafe extern "system" fn no5(_: usize, _: usize, _: usize, _: usize, _: usize) -> i32 {
    INVALID
}
pub(super) unsafe extern "system" fn no7(
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
) -> i32 {
    INVALID
}
pub(super) unsafe extern "system" fn no8(
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
) -> i32 {
    INVALID
}
pub(super) unsafe extern "system" fn no10(
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
) -> i32 {
    INVALID
}

unsafe extern "system" fn no9(
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
) -> i32 {
    INVALID
}

/// Serializes one device and its resources. D3D9 permits concurrent use
/// only with D3DCREATE_MULTITHREADED, but the lock is cheap and also keeps
/// misbehaving callers from corrupting provider state. Holders never call
/// application code. The guard keeps a raw pointer so that it never
/// overlaps a mutable borrow of the device that contains the flag.
pub(crate) struct Guard(*const AtomicBool);
impl Guard {
    /// # Safety
    /// `flag` must stay valid until the guard drops.
    pub(crate) unsafe fn new(flag: *const AtomicBool) -> Self {
        let mut spins = 0u32;
        while unsafe { &*flag }
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            spins += 1;
            if spins < 64 {
                core::hint::spin_loop();
            } else {
                unsafe { crate::Sleep(0) };
            }
        }
        Self(flag)
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { &*self.0 }.store(false, Ordering::Release);
    }
}

pub(super) unsafe fn write<T>(out: *mut T, value: T) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write_unaligned(value) };
    OK
}

/// Current desktop mode. DeadOS does not report a refresh rate; zero is
/// the documented adapter-default value.
pub(super) fn display_mode() -> DisplayMode {
    let screen = crate::native(deados_abi::SCREEN, 0, 0, 0);
    let (width, height) = if screen == u64::MAX {
        (0, 0)
    } else {
        (screen as u32, (screen >> 32) as u32)
    };
    DisplayMode {
        width,
        height,
        refresh_rate: 0,
        format: FMT_X8R8G8B8,
    }
}

pub(super) fn caps() -> Caps {
    let blend = 0x3ff; // ZERO through INVDESTCOLOR
    Caps {
        device_type: HAL,
        adapter_ordinal: 0,
        caps2: 0x6000_0000,                  // DYNAMICTEXTURES | CANAUTOGENMIPMAP
        caps3: 0x0000_0300,                  // COPY_TO_VIDMEM | COPY_TO_SYSTEMMEM
        presentation_intervals: 0x8000_0001, // IMMEDIATE | ONE
        // EXECUTESYSTEMMEMORY, TLVERTEXSYSTEMMEMORY, TEXTURESYSTEMMEMORY,
        // DRAWPRIMTLVERTEX, CANRENDERAFTERFLIP, DRAWPRIMITIVES2(EX),
        // HWTRANSFORMANDLIGHT and HWRASTERIZATION. Both stages run on
        // the CPU; the bits describe the supported fixed-function model.
        dev_caps: 0x0009_ad50,
        // CULLNONE | CULLCW | CULLCCW | COLORWRITEENABLE | BLENDOP |
        // SEPARATEALPHABLEND | POSTBLENDSRGBCONVERT
        primitive_misc_caps: 0x0022_08f0,
        raster_caps: 0x0100_2010, // SCISSORTEST | MIPMAPLODBIAS | ZTEST
        z_cmp_caps: 0xff,
        stencil_caps: 0x1ff, // All eight operations and TWOSIDED
        src_blend_caps: blend,
        dest_blend_caps: blend,
        alpha_cmp_caps: 0xff,
        shade_caps: 0x0000_4008, // COLORGOURAUDRGB | ALPHAGOURAUDBLEND
        // PERSPECTIVE | ALPHA | MIPMAP; no power-of-two or square restriction.
        texture_caps: 0x4005,
        texture_filter_caps: 0x0303_0300,
        texture_address_caps: 0x3f, // Independent U/V, including MIRRORONCE
        line_caps: 0xf,             // TEXTURE | ZTEST | BLEND | ALPHACMP
        max_texture_width: resource::MAX_EXTENT,
        max_texture_height: resource::MAX_EXTENT,
        max_texture_repeat: 8192,
        max_texture_aspect_ratio: resource::MAX_EXTENT,
        max_anisotropy: 1,
        max_vertex_w: 1.0e10,
        guard_band_left: -32768.0,
        guard_band_top: -32768.0,
        guard_band_right: 32767.0,
        guard_band_bottom: 32767.0,
        fvf_caps: 8,
        // DISABLE through BLENDFACTORALPHA except ADDSIGNED2X, plus
        // BLENDCURRENTALPHA.
        texture_op_caps: 0x0000_beff,
        max_texture_blend_stages: 2,
        max_simultaneous_textures: 2,
        max_active_lights: lighting::COUNT as u32,
        vertex_processing_caps: LIGHT_CAPS,
        max_point_size: 1.0,
        max_primitive_count: 0x00ff_ffff,
        max_vertex_index: 0x00ff_ffff,
        max_streams: STREAMS as u32,
        max_stream_stride: 255,
        master_adapter_ordinal: 0,
        adapter_ordinal_in_group: 0,
        number_of_adapters_in_group: 1,
        dev_caps2: 0x11, // STREAMOFFSET | CAN_STRETCHRECT_FROM_TEXTURES
        num_simultaneous_rts: 1,
        stretch_rect_filter_caps: 0x0300_0300,
        ..Caps::default()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Api {
    #[cfg(target_arch = "x86")]
    Eight,
    Nine,
    Ex,
}

impl Api {
    fn is_eight(self) -> bool {
        match self {
            #[cfg(target_arch = "x86")]
            Self::Eight => true,
            _ => false,
        }
    }

    fn accepts(self, iid: Guid, factory: bool) -> bool {
        iid == UNKNOWN
            || match self {
                #[cfg(target_arch = "x86")]
                Self::Eight => {
                    iid == if factory {
                        eight::DIRECT3D
                    } else {
                        eight::DEVICE
                    }
                }
                Self::Nine | Self::Ex => {
                    let base = if factory { DIRECT3D } else { DEVICE };
                    let extended = if factory { DIRECT3D_EX } else { DEVICE_EX };
                    iid == base || (self == Self::Ex && iid == extended)
                }
            }
    }
}

#[repr(C)]
pub(super) struct Direct3D {
    table: *const Method,
    refs: AtomicU32,
    api: Api,
}

unsafe extern "system" fn d3d_add(this: *mut Direct3D) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
pub(super) unsafe extern "system" fn d3d_release(this: *mut Direct3D) -> u32 {
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if n == 0 {
        unsafe { dealloc(this.cast(), Layout::new::<Direct3D>()) };
    }
    n
}
unsafe extern "system" fn d3d_query(this: *mut Direct3D, id: *const Guid, out: *mut usize) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(0);
        if id.is_null() {
            return NO_INTERFACE;
        }
        let iid = id.read_unaligned();
        if !(*this).api.accepts(iid, true) {
            return NO_INTERFACE;
        }
        d3d_add(this);
        out.write(this as usize);
    }
    OK
}
unsafe extern "system" fn adapter_count(_: *mut Direct3D) -> u32 {
    1
}
unsafe extern "system" fn adapter_identifier(
    _: *mut Direct3D,
    adapter: u32,
    _flags: u32,
    out: *mut AdapterIdentifier,
) -> i32 {
    if adapter != 0 || out.is_null() {
        return INVALID;
    }
    let mut id = AdapterIdentifier {
        driver: [0; 512],
        description: [0; 512],
        device_name: [0; 32],
        driver_version: 0,
        vendor_id: 0,
        device_id: 0,
        sub_sys_id: 0,
        revision: 0,
        device_identifier: ADAPTER_ID,
        whql_level: 0,
    };
    let copy = |dest: &mut [u8], text: &[u8]| dest[..text.len()].copy_from_slice(text);
    copy(&mut id.driver, b"deados_runtime.dll");
    copy(&mut id.description, b"DeadOS Basic Render");
    // Matches the GDI device name of the only monitor.
    copy(&mut id.device_name, b"\\\\.\\DISPLAY1");
    unsafe { write(out, id) }
}
unsafe extern "system" fn mode_count(_: *mut Direct3D, adapter: u32, format: u32) -> u32 {
    u32::from(adapter == 0 && format == FMT_X8R8G8B8)
}
unsafe extern "system" fn enum_modes(
    _: *mut Direct3D,
    adapter: u32,
    format: u32,
    index: u32,
    out: *mut DisplayMode,
) -> i32 {
    if adapter != 0 || index != 0 {
        return INVALID;
    }
    if format != FMT_X8R8G8B8 {
        return NOT_AVAILABLE;
    }
    unsafe { write(out, display_mode()) }
}
unsafe extern "system" fn adapter_mode(
    _: *mut Direct3D,
    adapter: u32,
    out: *mut DisplayMode,
) -> i32 {
    if adapter != 0 {
        return INVALID;
    }
    unsafe { write(out, display_mode()) }
}
unsafe extern "system" fn check_type(
    _: *mut Direct3D,
    adapter: u32,
    kind: u32,
    display: u32,
    back: u32,
    windowed: i32,
) -> i32 {
    if adapter != 0 {
        return INVALID;
    }
    let back_ok = color_format(back) || (back == FMT_UNKNOWN && windowed != 0);
    if kind == HAL && display == FMT_X8R8G8B8 && back_ok && windowed != 0 {
        OK
    } else {
        NOT_AVAILABLE
    }
}
unsafe extern "system" fn check_format(
    _: *mut Direct3D,
    adapter: u32,
    kind: u32,
    display: u32,
    usage: u32,
    rtype: u32,
    format: u32,
) -> i32 {
    if adapter != 0 {
        return INVALID;
    }
    if kind == HAL
        && display == FMT_X8R8G8B8
        && rtype == RTYPE_SURFACE
        && usage == USAGE_DEPTHSTENCIL
        && depth_format(format)
    {
        return OK;
    }
    if kind == HAL
        && display == FMT_X8R8G8B8
        && rtype == RTYPE_TEXTURE
        && (compression(format).is_some() || packed_color(format))
        && usage & !(USAGE_DYNAMIC | USAGE_AUTOGEN | QUERY_SRGB_READ | 0x0002_0000 | 0x0020_0000)
            == 0
    {
        // D3DOK_NOAUTOGEN permits creation with just one level.
        return if usage & USAGE_AUTOGEN != 0 {
            0x0876_086f
        } else {
            OK
        };
    }
    // RENDERTARGET, DYNAMIC, QUERY_FILTER,
    // QUERY_POSTPIXELSHADER_BLENDING and QUERY_WRAPANDMIP.
    let autogen = if rtype == RTYPE_TEXTURE {
        USAGE_AUTOGEN
    } else {
        0
    };
    let allowed = autogen
        | USAGE_RENDERTARGET
        | USAGE_DYNAMIC
        | QUERY_SRGB_WRITE
        | QUERY_SRGB_READ
        | 0x0002_0000
        | 0x0008_0000
        | 0x0020_0000;
    if kind == HAL
        && display == FMT_X8R8G8B8
        && matches!(rtype, RTYPE_SURFACE | RTYPE_TEXTURE)
        && color_format(format)
        && usage & !allowed == 0
    {
        OK
    } else {
        NOT_AVAILABLE
    }
}
unsafe extern "system" fn check_multisample(
    _: *mut Direct3D,
    adapter: u32,
    kind: u32,
    format: u32,
    _windowed: i32,
    samples: u32,
    quality: *mut u32,
) -> i32 {
    if adapter != 0 {
        return INVALID;
    }
    if kind != HAL || !(color_format(format) || depth_format(format)) || samples != 0 {
        return NOT_AVAILABLE;
    }
    if !quality.is_null() {
        unsafe { quality.write_unaligned(1) };
    }
    OK
}
unsafe extern "system" fn check_conversion(
    _: *mut Direct3D,
    adapter: u32,
    kind: u32,
    source: u32,
    target: u32,
) -> i32 {
    if adapter != 0 {
        return INVALID;
    }
    if kind == HAL && color_format(source) && color_format(target) {
        OK
    } else {
        NOT_AVAILABLE
    }
}
unsafe extern "system" fn device_caps(
    _: *mut Direct3D,
    adapter: u32,
    kind: u32,
    out: *mut Caps,
) -> i32 {
    if adapter != 0 || out.is_null() {
        return INVALID;
    }
    if kind != HAL {
        return NOT_AVAILABLE;
    }
    unsafe { write(out, caps()) }
}
unsafe extern "system" fn adapter_monitor(_: *mut Direct3D, adapter: u32) -> Handle {
    if adapter != 0 {
        return 0;
    }
    // MONITOR_DEFAULTTOPRIMARY
    unsafe { crate::MonitorFromPoint(crate::Point { x: 0, y: 0 }, 1) }
}
unsafe extern "system" fn create_device(
    this: *mut Direct3D,
    adapter: u32,
    kind: u32,
    focus: Handle,
    behavior: u32,
    params: *mut PresentParameters,
    out: *mut *mut Device,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if adapter != 0 || params.is_null() {
            return INVALID;
        }
        if kind != HAL {
            return NOT_AVAILABLE;
        }
        device::create(this, focus, behavior, params, out)
    }
}

static DIRECT3D_METHODS: [Method; 17] = [
    Method(d3d_query as _),
    Method(d3d_add as _),
    Method(d3d_release as _),
    Method(no2 as _), // RegisterSoftwareDevice
    Method(adapter_count as _),
    Method(adapter_identifier as _),
    Method(mode_count as _),
    Method(enum_modes as _),
    Method(adapter_mode as _),
    Method(check_type as _),
    Method(check_format as _),
    Method(check_multisample as _),
    Method(check_depth as _),
    Method(check_conversion as _),
    Method(device_caps as _),
    Method(adapter_monitor as _),
    Method(create_device as _),
];
static DIRECT3D_EX_METHODS: Extended<17, 5> = Extended {
    base: DIRECT3D_METHODS,
    extra: [
        Method(ex::mode_count as _),
        Method(ex::enum_modes as _),
        Method(ex::adapter_mode as _),
        Method(ex::create_device as _),
        Method(ex::adapter_luid as _),
    ],
};
unsafe extern "system" fn check_depth(
    _: *mut Direct3D,
    adapter: u32,
    kind: u32,
    display: u32,
    target: u32,
    depth: u32,
) -> i32 {
    if adapter != 0 {
        INVALID
    } else if kind == HAL && display == FMT_X8R8G8B8 && color_format(target) && depth_format(depth)
    {
        OK
    } else {
        NOT_AVAILABLE
    }
}

pub(super) unsafe fn add_d3d(this: *mut Direct3D) {
    unsafe { d3d_add(this) };
}

/// SDK versions 31 (9.0b) and 32 (9.0c), optionally with the debug bit.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Direct3DCreate9(version: u32) -> *mut Direct3D {
    factory(version, false).unwrap_or(ptr::null_mut())
}

fn factory(version: u32, ex: bool) -> Result<*mut Direct3D, i32> {
    if !matches!(version & 0x7fff_ffff, 31 | 32) {
        return Err(NOT_AVAILABLE);
    }
    new_factory(if ex { Api::Ex } else { Api::Nine })
}

fn new_factory(api: Api) -> Result<*mut Direct3D, i32> {
    unsafe {
        let this = alloc(Layout::new::<Direct3D>()).cast::<Direct3D>();
        if this.is_null() {
            return Err(MEMORY);
        }
        this.write(Direct3D {
            table: match api {
                #[cfg(target_arch = "x86")]
                Api::Eight => eight::METHODS.as_ptr(),
                Api::Ex => DIRECT3D_EX_METHODS.base.as_ptr(),
                Api::Nine => DIRECT3D_METHODS.as_ptr(),
            },
            refs: AtomicU32::new(1),
            api,
        });
        Ok(this)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DXVA2CreateDirect3DDeviceManager9(
    _reset: *mut u32,
    out: *mut usize,
) -> u32 {
    if out.is_null() || _reset.is_null() {
        return 0x80070057;
    }
    unsafe { out.write(0) }
    0x80041003
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DXVA2CreateVideoService(
    _device: usize,
    _iid: *const u32,
    out: *mut usize,
) -> u32 {
    if out.is_null() {
        return 0x80070057;
    }
    unsafe { out.write(0) }
    0x80041003
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Direct3DCreate9Ex(version: u32, out: *mut *mut Direct3D) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    match factory(version, true) {
        Ok(api) => unsafe { write(out, api) },
        Err(e) => e,
    }
}
