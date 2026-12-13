//! Same-queue WM_GETOBJECT exchanges. No cross-process COM marshaler,
//! standard control proxies or fallback accessibility tree.
use crate::{GetCurrentThreadId, Handle, SendMessageW, ole, queue, window_record};
use core::{ffi::c_void, ptr};
use deados_bindings::{ole32::UnknownVtable, oleaut32::Variant, rpcrt4::Uuid};
type Object = *mut c_void;
const INVALID: i32 = 0x80070057u32 as i32;
const INTERFACE: i32 = 0x80004002u32 as i32;
const NOT_IMPL: i32 = 0x80004001u32 as i32;
const UNEXPECTED: i32 = 0x8000ffffu32 as i32;

// Only the caller's active synchronous request may receive a reference.
// The stack of requests supports nested SendMessage calls without exposing
// a pointer in the application's message or return value.
#[derive(Clone, Copy)]
struct Request {
    cookie: usize,
    object: Object,
}
const EMPTY: Request = Request {
    cookie: 0,
    object: ptr::null_mut(),
};
const LIMIT: usize = 16;
static mut REQUESTS: [Request; LIMIT] = [EMPTY; LIMIT];
static mut DEPTH: usize = 0;
pub(crate) fn detach() {
    unsafe {
        while DEPTH != 0 {
            DEPTH -= 1;
            let object = REQUESTS[DEPTH].object;
            REQUESTS[DEPTH] = EMPTY;
            if !object.is_null() {
                ole::release(object);
            }
        }
    }
}
static mut NEXT: usize = 1;
fn local() -> bool {
    unsafe { GetCurrentThreadId() == queue::thread() }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LresultFromObject(
    iid: *const Uuid,
    wp: usize,
    object: Object,
) -> isize {
    if iid.is_null() || object.is_null() {
        return INVALID as isize;
    }
    if !local() {
        return UNEXPECTED as isize;
    }
    unsafe {
        if DEPTH == 0 {
            return UNEXPECTED as isize;
        }
        let request = &raw mut REQUESTS[DEPTH - 1];
        if (*request).cookie != wp || !(*request).object.is_null() {
            return UNEXPECTED as isize;
        }
        let mut result = ptr::null_mut();
        let vt = object.cast::<*const UnknownVtable>().read();
        let hr = ((*vt).query)(object, iid, &mut result);
        if hr < 0 {
            return hr as isize;
        }
        if result.is_null() {
            return INTERFACE as isize;
        }
        if (*request).cookie != wp || !(*request).object.is_null() {
            ole::release(result);
            return UNEXPECTED as isize;
        }
        (*request).object = result;
        wp as isize
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AccessibleObjectFromWindow(
    hwnd: Handle,
    id: u32,
    iid: *const Uuid,
    out: *mut Object,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    if iid.is_null() || hwnd == 0 {
        return INVALID;
    }
    if !local() || unsafe { window_record(hwnd) }.is_none() {
        return INTERFACE;
    }
    unsafe {
        let cookie = NEXT;
        NEXT = if cookie == 0x7fff_ffff { 1 } else { cookie + 1 };
        if DEPTH == LIMIT {
            return 0x8007000eu32 as i32;
        }
        let index = DEPTH;
        REQUESTS[index] = Request {
            cookie,
            object: ptr::null_mut(),
        };
        DEPTH += 1;
        let reply = SendMessageW(hwnd, 0x3d, cookie, id as i32 as isize);
        DEPTH = index;
        let object = REQUESTS[index].object;
        REQUESTS[index] = EMPTY;
        if object.is_null() {
            return INTERFACE;
        }
        let result = if reply == cookie as isize {
            let vt = object.cast::<*const UnknownVtable>().read();
            ((*vt).query)(object, iid, out)
        } else {
            INTERFACE
        };
        ole::release(object);
        result
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateStdAccessibleObject(
    hwnd: Handle,
    _id: i32,
    iid: *const Uuid,
    out: *mut Object,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    if hwnd == 0 || iid.is_null() {
        return INVALID;
    }
    INTERFACE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AccessibleChildren(
    parent: Object,
    start: i32,
    count: i32,
    items: *mut Variant,
    obtained: *mut i32,
) -> i32 {
    if obtained.is_null() {
        return INVALID;
    }
    unsafe { obtained.write(0) };
    if parent.is_null() || start < 0 || count < 0 || items.is_null() {
        return INVALID;
    }
    NOT_IMPL
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WindowFromAccessibleObject(object: Object, out: *mut Handle) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(0) };
    if object.is_null() {
        return INVALID;
    }
    NOT_IMPL
}
