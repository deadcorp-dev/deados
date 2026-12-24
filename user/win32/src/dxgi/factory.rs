//! IDXGIFactory2 through IDXGIFactory4. Use the same boot snapshot as
//! EnumAdapters1, including the parent reference of each returned adapter.
use super::*;
use window::ChainDesc;

pub(super) unsafe extern "system" fn legacy(
    factory: This,
    raw: This,
    desc: *const ChainDesc,
    out: Out,
) -> i32 {
    unsafe {
        if d3d12::swap::is_queue(raw) {
            d3d12::swap::legacy(factory, raw, desc, out)
        } else {
            d3d11::create_swap(factory, raw.cast(), desc, out.cast())
        }
    }
}

unsafe fn find(this: This, luid: Option<Luid>, id: *const Guid, out: Out) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        for i in 0..(*this).count {
            let mut adapter = ptr::null_mut();
            let hr = enumerate(this, i, &mut adapter);
            if hr != 0 {
                return hr;
            }
            let found = match luid {
                Some(l) => l.low == (*adapter).luid.low && l.high == (*adapter).luid.high,
                None => (*adapter).software,
            };
            if found {
                let hr = query(adapter, id, out);
                release(adapter);
                return hr;
            }
            release(adapter);
        }
    }
    NOT_FOUND
}
pub(super) unsafe extern "system" fn by_luid(
    this: This,
    luid: Luid,
    id: *const Guid,
    out: Out,
) -> i32 {
    unsafe { find(this, Some(luid), id, out) }
}
pub(super) unsafe extern "system" fn warp(this: This, id: *const Guid, out: Out) -> i32 {
    unsafe { find(this, None, id, out) }
}
pub(super) unsafe extern "system" fn zero(_: This) -> u32 {
    0
}
pub(super) unsafe extern "system" fn core_window(
    _: This,
    _: This,
    _: This,
    _: *const window::Desc1,
    _: This,
    out: Out,
) -> i32 {
    unsafe { reject(out) }
}
pub(super) unsafe extern "system" fn composition(
    _: This,
    _: This,
    _: *const window::Desc1,
    _: This,
    out: Out,
) -> i32 {
    unsafe { reject(out) }
}
pub(super) unsafe extern "system" fn shared(_: This, _: usize, _: *mut Luid) -> i32 {
    UNSUPPORTED
}
pub(super) unsafe extern "system" fn watch_window(_: This, _: usize, _: u32, _: *mut u32) -> i32 {
    UNSUPPORTED
}
pub(super) unsafe extern "system" fn watch_event(_: This, _: usize, _: *mut u32) -> i32 {
    UNSUPPORTED
}
pub(super) unsafe extern "system" fn unregister(_: This, _: u32) {}
