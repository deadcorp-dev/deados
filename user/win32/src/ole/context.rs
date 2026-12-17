//! An explicitly initialized apartment owns one context identity. External
//! references survive teardown but cannot call into a detached apartment.
use super::*;

const UNKNOWN: Uuid = Uuid {
    data1: 0,
    ..FACTORY
};
const CALLBACK: Uuid = Uuid {
    data1: 0x1da,
    ..FACTORY
};
const NO_INTERFACE: i32 = 0x80004002u32 as i32;
type Call = unsafe extern "system" fn(*mut c_void) -> i32;
#[repr(C)]
struct Vtable {
    unknown: UnknownVtable,
    callback: unsafe extern "system" fn(
        *mut Context,
        Option<Call>,
        *mut c_void,
        *const Uuid,
        i32,
        *mut c_void,
    ) -> i32,
}
const _: () = {
    assert!(size_of::<Vtable>() == 4 * size_of::<usize>());
    assert!(core::mem::offset_of!(Vtable, callback) == 3 * size_of::<usize>());
};
#[repr(C)]
pub(super) struct Context {
    vtable: &'static Vtable,
    refs: AtomicU32,
}
static TABLE: Vtable = Vtable {
    unknown: UnknownVtable {
        query,
        add_ref: retain,
        release: drop_ref,
    },
    callback,
};
unsafe extern "system" fn retain(this: *mut c_void) -> u32 {
    unsafe {
        (*this.cast::<Context>())
            .refs
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }
}
unsafe extern "system" fn drop_ref(this: *mut c_void) -> u32 {
    let count = unsafe {
        (*this.cast::<Context>())
            .refs
            .fetch_sub(1, Ordering::AcqRel)
            - 1
    };
    if count == 0 {
        unsafe { CoTaskMemFree(this) };
    }
    count
}
unsafe extern "system" fn query(this: *mut c_void, iid: *const Uuid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if iid.is_null() {
        return INVALID;
    }
    if !matches!(unsafe { *iid }, UNKNOWN | CALLBACK) {
        return NO_INTERFACE;
    }
    unsafe {
        retain(this);
        out.write(this)
    }
    0
}
unsafe extern "system" fn callback(
    this: *mut Context,
    call: Option<Call>,
    arg: *mut c_void,
    iid: *const Uuid,
    _method: i32,
    outer: *mut c_void,
) -> i32 {
    let Some(call) = call else { return INVALID };
    if iid.is_null() || arg.is_null() {
        return INVALID;
    }
    if !outer.is_null() {
        return UNSUPPORTED;
    }
    let apt = current();
    if apt.is_null() {
        return NOT_INITIALIZED;
    }
    if unsafe { (*apt).context } != this {
        return 0x8001010eu32 as i32;
    }
    unsafe { call(arg) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoGetObjectContext(iid: *const Uuid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if iid.is_null() {
        return INVALID;
    }
    let apt = current();
    if apt.is_null() {
        return NOT_INITIALIZED;
    }
    if !matches!(unsafe { *iid }, UNKNOWN | CALLBACK) {
        return NO_INTERFACE;
    }
    unsafe {
        if (*apt).context.is_null() {
            let ctx = CoTaskMemAlloc(size_of::<Context>()).cast::<Context>();
            if ctx.is_null() {
                return MEMORY;
            }
            ctx.write(Context {
                vtable: &TABLE,
                refs: AtomicU32::new(1),
            });
            (*apt).context = ctx;
        }
        query((*apt).context.cast(), iid, out)
    }
}
