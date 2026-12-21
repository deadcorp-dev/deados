use super::*;
use alloc::vec::Vec;

const RGBA: u32 = 28;
const SWAP: Guid = guid(0x310d36a0_d2e7_4c0a_aa04_6a9d23b8886a);
const SUBOBJECT: Guid = guid(0x3d3e0379_f9de_4d58_bb6c_18d62992f1a6);

#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::dxgi) struct ChainDesc {
    width: u32,
    height: u32,
    refresh: [u32; 2],
    format: u32,
    scan: u32,
    scaling: u32,
    samples: u32,
    quality: u32,
    usage: u32,
    count: u32,
    window: Handle,
    windowed: i32,
    effect: u32,
    flags: u32,
}
const _: () = {
    assert!(size_of::<ChainDesc>() == 72);
    assert!(core::mem::offset_of!(ChainDesc, window) == 48);
    assert!(core::mem::offset_of!(ChainDesc, flags) == 64);
};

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

fn client(window: Handle) -> Option<(u32, u32)> {
    let mut r = crate::Rect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { crate::GetClientRect(window, &mut r) } == 0 {
        return None;
    }
    Some((
        r.right.saturating_sub(r.left).clamp(0, 8192) as u32,
        r.bottom.saturating_sub(r.top).clamp(0, 8192) as u32,
    ))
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
    let (w, h) = (w as usize, h as usize);
    let (sw, sh) = (sd.width as usize, sd.height as usize);
    // Bound each GDI transfer to 4 MiB. Discard swaps ignore source alpha.
    let rows = h.min((4 << 20) / (4 * w));
    let mut band = Vec::new();
    if band.try_reserve_exact(rows * w).is_err() {
        return MEMORY;
    }
    band.resize(rows * w, 0u32);
    let dc = unsafe { crate::GetDC(sd.window) };
    if dc == 0 {
        return INVALID;
    }
    let mut status = 0;
    for y in (0..h).step_by(rows) {
        let n = rows.min(h - y);
        let src = unsafe { (*(*c).back).pixels() };
        for row in 0..n {
            let offset = ((y + row) * sh / h) * sw;
            for x in 0..w {
                let p = src[offset + x * sw / w];
                band[row * w + x] = if sd.format == RGBA {
                    0xff000000 | (p & 0xff00) | ((p & 0xff) << 16) | ((p >> 16) & 0xff)
                } else {
                    p | 0xff000000
                };
            }
        }
        if unsafe { crate::dib(dc, 0, y as i32, w, n, &band) } == 0 {
            status = INVALID;
            break;
        }
    }
    unsafe {
        crate::ReleaseDC(sd.window, dc);
    }
    status
}
