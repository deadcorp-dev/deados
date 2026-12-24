//! Window clippers for primary surface transfers.
use super::*;

const IID: [u8; 16] = guid(0x6c14db85_a733_11ce_a521_0020af0be560);
static METHODS: [Method; 9] = table!(
    identify,
    retain,
    drop_clipper,
    no4,
    get_window,
    no3,
    no2,
    no3,
    set_window
);

#[repr(C)]
pub(in crate::ddraw) struct Clipper {
    table: *const Method,
    refs: AtomicU32,
    pub(super) window: AtomicUsize,
}

pub(in crate::ddraw) unsafe extern "system" fn create_clipper(
    _: Handle,
    flags: u32,
    out: *mut *mut Clipper,
    outer: Handle,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    if outer != 0 || flags != 0 {
        return UNSUPPORTED;
    }
    unsafe {
        object(
            Clipper {
                table: METHODS.as_ptr(),
                refs: AtomicU32::new(1),
                window: AtomicUsize::new(0),
            },
            out,
        )
    }
}
unsafe extern "system" fn identify(
    p: *mut Clipper,
    iid: *const [u8; 16],
    out: *mut *mut Clipper,
) -> i32 {
    if iid.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if !matches!(iid.read_unaligned(), IUNKNOWN | IID) {
            return NO_INTERFACE;
        }
        retain(p);
        out.write(p);
    }
    0
}
pub(super) unsafe fn ours(p: *mut Clipper) -> bool {
    unsafe { (*p).table == METHODS.as_ptr() }
}
pub(super) unsafe extern "system" fn retain(p: *mut Clipper) -> u32 {
    unsafe { (*p).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
pub(super) unsafe extern "system" fn drop_clipper(p: *mut Clipper) -> u32 {
    let n = unsafe { (*p).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if n == 0 {
        unsafe { destroy(p) };
    }
    n
}
unsafe extern "system" fn set_window(p: *mut Clipper, flags: u32, window: Handle) -> i32 {
    if flags != 0 || (window != 0 && unsafe { crate::IsWindow(window) } == 0) {
        return INVALID;
    }
    unsafe { (*p).window.store(window, Ordering::Release) };
    0
}
unsafe extern "system" fn get_window(p: *mut Clipper, out: *mut Handle) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    let window = unsafe { (*p).window.load(Ordering::Acquire) };
    unsafe { out.write(window) };
    if window == 0 { dd(569) } else { 0 }
}
