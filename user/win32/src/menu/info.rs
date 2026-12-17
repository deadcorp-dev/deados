//! MENUINFO queries for classic menus. No custom background or
//! owner-notification style can be installed by this provider.
use super::{Handle, edit, fail, snapshot};
#[repr(C)]
pub struct Info {
    size: u32,
    mask: u32,
    style: u32,
    max_height: u32,
    background: Handle,
    help: u32,
    data: usize,
}
const _: () = {
    assert!(size_of::<Info>() == if size_of::<usize>() == 8 { 40 } else { 28 });
    assert!(core::mem::offset_of!(Info, data) == if size_of::<usize>() == 8 { 32 } else { 24 });
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMenuInfo(menu: Handle, out: *mut Info) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<Info>() {
        return fail(87);
    }
    let m = match snapshot(menu) {
        Ok(m) => m,
        Err(e) => return fail(e),
    };
    unsafe {
        let mask = (*out).mask;
        if mask & !31 != 0 {
            return fail(87);
        }
        if mask & 1 != 0 {
            (*out).max_height = 0
        }
        if mask & 2 != 0 {
            (*out).background = 0
        }
        if mask & 4 != 0 {
            (*out).help = m.help
        }
        if mask & 8 != 0 {
            (*out).data = m.data
        }
        if mask & 16 != 0 {
            (*out).style = 0
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetMenuInfo(menu: Handle, input: *const Info) -> i32 {
    if input.is_null() || unsafe { (*input).size } as usize != size_of::<Info>() {
        return fail(87);
    }
    let mask = unsafe { (*input).mask };
    if mask & !31 != 0
        || unsafe {
            mask & 1 != 0 && (*input).max_height != 0
                || mask & 2 != 0 && (*input).background != 0
                || mask & 16 != 0 && (*input).style != 0
        }
    {
        return fail(50);
    }
    match edit(menu, |m| unsafe {
        if mask & 4 != 0 {
            m.help = (*input).help
        }
        if mask & 8 != 0 {
            m.data = (*input).data
        }
    }) {
        Ok(()) => 1,
        Err(e) => fail(e),
    }
}
