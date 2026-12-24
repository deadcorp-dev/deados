use super::*;
use crate::dxgi::window::{ChainDesc, RGBA, SUBOBJECT, SWAP, client, present_pixels};

#[repr(C)]
pub(in crate::dxgi) struct Chain {
    table: *const Method,
    refs: AtomicU64,
    factory: This,
    device: *mut Device,
    desc: ChainDesc,
    back: *mut Resource,
}

impl Interface for Chain {
    unsafe fn refs(this: *mut Self) -> *const AtomicU64 {
        unsafe { &raw const (*this).refs }
    }
    unsafe fn supports(_: *mut Self, id: Guid) -> bool {
        matches!(id, super::super::OBJECT | SUBOBJECT | SWAP)
    }
    unsafe fn destroy(this: *mut Self) {
        unsafe {
            release((*this).back);
            super::super::release((*this).factory);
            dealloc(this.cast(), Layout::new::<Self>());
        }
    }
}

unsafe fn back_buffer(d: *mut Device, sd: &mut ChainDesc) -> Result<*mut Resource, i32> {
    if sd.format == BGRA && unsafe { (*d).api == Api::Ten } {
        return Err(ARG);
    }
    let (w, h) = client(sd.window).ok_or(INVALID)?;
    if sd.width == 0 {
        sd.width = w.max(1);
    }
    if sd.height == 0 {
        sd.height = h.max(1);
    }
    let desc = TextureDesc {
        width: sd.width,
        height: sd.height,
        mips: 1,
        slices: 1,
        format: sd.format,
        samples: 1,
        quality: 0,
        usage: 0,
        bind: 0x20,
        cpu: 0,
        misc: 0,
    };
    let mut back = ptr::null_mut();
    let hr = unsafe { texture(d, &desc, ptr::null(), &mut back) };
    if hr != 0 { Err(hr) } else { Ok(back) }
}

pub(in crate::dxgi) unsafe fn create_swap(
    factory: This,
    raw: *mut c_void,
    desc: *const ChainDesc,
    out: *mut *mut Chain,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if raw.is_null() || desc.is_null() {
            return INVALID;
        }
        let table = raw.cast::<*const Method>().read();
        if table != DEVICE_TABLE.as_ptr() && table != TEN_TABLE.as_ptr() {
            return UNSUPPORTED;
        }
        let d = raw.cast::<Device>();
        let mut sd = desc.read();
        if sd.count == 0 {
            return INVALID;
        }
        if sd.windowed == 0
            || sd.effect != 0
            || sd.samples != 1
            || sd.quality != 0
            || sd.flags != 0
            || sd.count != 1
            || sd.usage != 0x20
            || !matches!(sd.format, BGRA | RGBA)
            || sd.scan != 0
            || sd.scaling != 0
        {
            return UNSUPPORTED;
        }
        let back = match back_buffer(d, &mut sd) {
            Ok(r) => r,
            Err(hr) => return hr,
        };
        // The back buffer owns the device through every successful resize.
        let chain = allocate(Chain {
            table: CHAIN_TABLE.as_ptr(),
            refs: AtomicU64::new(1),
            factory,
            device: d,
            desc: sd,
            back,
        });
        if chain.is_null() {
            release(back);
            return MEMORY;
        }
        super::super::add(factory);
        out.write(chain);
        0
    }
}

pub(super) unsafe extern "system" fn factory(
    c: *mut Chain,
    id: *const Guid,
    out: *mut This,
) -> i32 {
    unsafe { super::super::query((*c).factory, id, out) }
}
pub(super) unsafe extern "system" fn swap_device(
    c: *mut Chain,
    id: *const Guid,
    out: *mut *mut Device,
) -> i32 {
    unsafe { device_query((*c).device, id, out) }
}
pub(super) unsafe extern "system" fn get_buffer(
    c: *mut Chain,
    index: u32,
    id: *const Guid,
    out: *mut *mut Resource,
) -> i32 {
    if index != 0 {
        if !out.is_null() {
            unsafe {
                out.write(ptr::null_mut());
            }
        }
        return INVALID;
    }
    unsafe { query((*c).back, id, out) }
}
pub(super) unsafe extern "system" fn swap_desc(c: *mut Chain, out: *mut ChainDesc) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write((*c).desc);
    }
    0
}

pub(super) unsafe extern "system" fn resize(
    c: *mut Chain,
    count: u32,
    width: u32,
    height: u32,
    format: u32,
    flags: u32,
) -> i32 {
    if count > 1 || !matches!(format, 0 | BGRA | RGBA) || flags != 0 {
        return UNSUPPORTED;
    }
    unsafe {
        let old = (*c).back;
        // An internal copy pin must not look like a live application view.
        // Preserve the old pixels in case allocation of the replacement fails.
        let ctx = &raw mut (*(*c).device).context;
        if !(*ctx).batch.resolve_copy(old) {
            fault(ctx);
            return reason((*c).device);
        }
        if (*old).busy() {
            return INVALID;
        }
        let mut sd = (*c).desc;
        if format != 0 {
            sd.format = format;
        }
        sd.width = width;
        sd.height = height;
        let new = match back_buffer((*c).device, &mut sd) {
            Ok(r) => r,
            Err(hr) => return hr,
        };
        (*c).desc = sd;
        (*c).back = new;
        release(old);
    }
    0
}

pub(super) unsafe extern "system" fn present(c: *mut Chain, interval: u32, flags: u32) -> i32 {
    if interval != 0 || flags != 0 {
        return UNSUPPORTED;
    }
    let hr = unsafe { reason((*c).device) };
    if hr != 0 {
        return hr;
    }
    let sd = unsafe { (*c).desc };
    let Some((w, h)) = client(sd.window) else {
        return INVALID;
    };
    if w == 0 || h == 0 {
        return 0x087a0001;
    } // DXGI_STATUS_OCCLUDED
    unsafe {
        let ctx = &raw mut (*(*c).device).context;
        if (w, h) == (sd.width, sd.height)
            && let Ok(window) = u32::try_from(sd.window)
            && (*ctx).batch.present(&(*ctx).state, (*c).back, window)
        {
            return 0;
        }
        resolve_draws(ctx);
        let hr = reason((*c).device);
        if hr != 0 {
            return hr;
        }
    }
    present_pixels(
        sd.window,
        (w, h),
        (sd.width, sd.height),
        sd.format,
        unsafe { (*(*c).back).pixels() },
    )
}
