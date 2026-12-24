//! IDirect3D9Ex adapter discovery and the extra IDirect3DDevice9Ex methods.
//! The inherited methods share the device and resource implementations.
use super::resource::Level;
use super::*;
use deados_bindings::d3dkmt::Luid;

const PROGRESSIVE: u32 = 1;
const IDENTITY: u32 = 1;

pub(super) unsafe extern "system" fn mode_count(
    _: *mut Direct3D,
    adapter: u32,
    filter: *const DisplayModeFilter,
) -> u32 {
    if adapter != 0
        || filter.is_null()
        || unsafe { ptr::addr_of!((*filter).size).read_unaligned() }
            != size_of::<DisplayModeFilter>() as u32
    {
        return 0;
    }
    let f = unsafe { filter.read_unaligned() };
    u32::from(f.format == FMT_X8R8G8B8 && matches!(f.scan_line_ordering, 0 | PROGRESSIVE))
}

pub(super) unsafe extern "system" fn enum_modes(
    this: *mut Direct3D,
    adapter: u32,
    filter: *const DisplayModeFilter,
    index: u32,
    out: *mut DisplayModeEx,
) -> i32 {
    if out.is_null() || index >= unsafe { mode_count(this, adapter, filter) } {
        return INVALID;
    }
    unsafe { mode(out, ptr::null_mut()) }
}

pub(super) unsafe fn mode(out: *mut DisplayModeEx, rotation: *mut u32) -> i32 {
    if out.is_null() && rotation.is_null() {
        return INVALID;
    }
    if !out.is_null() {
        let size = size_of::<DisplayModeEx>() as u32;
        if unsafe { ptr::addr_of!((*out).size).read_unaligned() } != size {
            return INVALID;
        }
        let current = display_mode();
        if current.width == 0 || current.height == 0 {
            return NOT_AVAILABLE;
        }
        unsafe {
            out.write_unaligned(DisplayModeEx {
                size,
                mode: current,
                scan_line_ordering: PROGRESSIVE,
            });
        }
    }
    if !rotation.is_null() {
        unsafe { rotation.write_unaligned(IDENTITY) };
    }
    OK
}

pub(super) unsafe extern "system" fn adapter_mode(
    _: *mut Direct3D,
    adapter: u32,
    out: *mut DisplayModeEx,
    rotation: *mut u32,
) -> i32 {
    if adapter != 0 {
        return INVALID;
    }
    unsafe { mode(out, rotation) }
}

pub(super) unsafe extern "system" fn device_mode(
    _: *mut Device,
    chain: u32,
    out: *mut DisplayModeEx,
    rotation: *mut u32,
) -> i32 {
    if chain != 0 {
        return INVALID;
    }
    unsafe { mode(out, rotation) }
}

pub(super) unsafe extern "system" fn adapter_luid(
    _: *mut Direct3D,
    adapter: u32,
    out: *mut Luid,
) -> i32 {
    if adapter != 0 || out.is_null() {
        return INVALID;
    }
    // Use the boot graphics registry, just as DXGI and D3DKMT do.
    let read = |field| crate::d3dkmt::call(deados_abi::graphics::INFO, &[adapter, field]);
    let (Ok(low), Ok(high)) = (read(0), read(1)) else {
        return NOT_AVAILABLE;
    };
    unsafe {
        write(
            out,
            Luid {
                low,
                high: high as i32,
            },
        )
    }
}

pub(super) unsafe extern "system" fn create_device(
    this: *mut Direct3D,
    adapter: u32,
    kind: u32,
    focus: Handle,
    behavior: u32,
    params: *mut PresentParameters,
    fullscreen: *const DisplayModeEx,
    out: *mut *mut Device,
) -> i32 {
    if !fullscreen.is_null() {
        if !out.is_null() {
            unsafe { out.write(ptr::null_mut()) };
        }
        return INVALID;
    }
    unsafe { super::create_device(this, adapter, kind, focus, behavior, params, out) }
}

pub(super) unsafe extern "system" fn check_state(_: *mut Device, window: Handle) -> i32 {
    // This windowed provider has no exclusive fullscreen owner or device removal.
    if window == 0 {
        return OK;
    }
    if unsafe { crate::IsWindow(window) } == 0 {
        return INVALID;
    }
    if unsafe { crate::IsIconic(window) } != 0 {
        return 0x0876_0878; // S_PRESENT_OCCLUDED
    }
    OK
}

// The synchronous presenter never queues more than one frame. Keep the
// requested ceiling for GetMaximumFrameLatency, including zero (default).
pub(super) unsafe extern "system" fn set_latency(this: *mut Device, limit: u32) -> i32 {
    unsafe {
        let _guard = device::lock(this);
        (*this).latency = limit;
    }
    OK
}

pub(super) unsafe extern "system" fn get_latency(this: *mut Device, out: *mut u32) -> i32 {
    unsafe {
        let _guard = device::lock(this);
        write(out, (*this).latency)
    }
}

unsafe fn reject_surface(out: *mut *mut Level) -> i32 {
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) };
    }
    INVALID
}

pub(super) unsafe extern "system" fn create_surface<const DEPTH: bool>(
    this: *mut Device,
    width: u32,
    height: u32,
    format: u32,
    samples: u32,
    quality: u32,
    flag: i32,
    out: *mut *mut Level,
    shared: *mut usize,
    usage: u32,
) -> i32 {
    let implied = if DEPTH {
        USAGE_DEPTHSTENCIL
    } else {
        USAGE_RENDERTARGET
    };
    if usage & !implied != 0 || quality != 0 {
        return unsafe { reject_surface(out) };
    }
    let create = if DEPTH {
        resource::create_depth
    } else {
        resource::create_render_target
    };
    unsafe {
        create(
            this, width, height, format, samples, quality, flag, out, shared,
        )
    }
}

pub(super) unsafe extern "system" fn create_offscreen(
    this: *mut Device,
    width: u32,
    height: u32,
    format: u32,
    pool: u32,
    out: *mut *mut Level,
    shared: *mut usize,
    usage: u32,
) -> i32 {
    if usage != 0 {
        return unsafe { reject_surface(out) };
    }
    unsafe { resource::create_offscreen(this, width, height, format, pool, out, shared) }
}
