use super::{H, record};
type This = *mut *const Methods;
#[repr(C)]
struct Methods {
    unknown: [H; 2],
    release: unsafe extern "system" fn(This) -> u32,
    count: unsafe extern "system" fn(This, *mut u32) -> i32,
    at: unsafe extern "system" fn(This, u32, *mut u32) -> i32,
    get: unsafe extern "system" fn(This, *const u32, *mut u64) -> i32,
    set: unsafe extern "system" fn(This, *const u32, *const u64) -> i32,
    commit: unsafe extern "system" fn(This) -> i32,
}
#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHGetPropertyStoreForWindow(hwnd: H, iid: *const u32, out: *mut This) -> i32;
}
#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn PropVariantClear(value: *mut u64) -> i32;
}
pub unsafe fn test(hwnd: H) -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    let iid = [0x886d8eeb, 0x44468cf2, 0xbacd028d, 0x99cfbd1d];
    let key = [0x9f4c2855, 0x4b399f79, 0xd4e1d0a8, 0xf3d5e12d, 5];
    let mut store = core::ptr::null_mut();
    unsafe {
        check!(
            "store.open",
            SHGetPropertyStoreForWindow(hwnd, iid.as_ptr(), &mut store) == 0 && !store.is_null()
        );
        if store.is_null() {
            return failures;
        }
        let methods = &**store;
        let mut name = (*b"DeadOS.Probe\0").map(u16::from);
        let value = [31u64, name.as_ptr() as u64, 0];
        check!(
            "store.set",
            (methods.set)(store, key.as_ptr(), value.as_ptr()) == 0 && (methods.commit)(store) == 0
        );
        name[0] = 0;
        core::hint::black_box(&name);
        (methods.release)(store);
        store = core::ptr::null_mut();
        check!(
            "store.reopen",
            SHGetPropertyStoreForWindow(hwnd, iid.as_ptr(), &mut store) == 0 && !store.is_null()
        );
        if store.is_null() {
            return failures;
        }
        let methods = &**store;
        let mut out = [0u64; 3];
        check!(
            "store.copy",
            (methods.get)(store, key.as_ptr(), out.as_mut_ptr()) >= 0
                && out[0] as u16 == 31
                && out[1] != 0
                && *(out[1] as *const u16) == 68
        );
        check!(
            "store.clear",
            PropVariantClear(out.as_mut_ptr()) == 0 && out[0] as u16 == 0
        );
        let mut after = [0u64; 3];
        check!(
            "store.remove",
            (methods.set)(store, key.as_ptr(), [0u64; 3].as_ptr()) >= 0
                && (methods.get)(store, key.as_ptr(), after.as_mut_ptr()) >= 0
                && after[0] as u16 == 0
        );
        PropVariantClear(after.as_mut_ptr());
        (methods.release)(store);
        let init = CoInitializeEx(0, 2);
        let mut unknown = core::ptr::null_mut();
        let hr = AccessibleObjectFromWindow(hwnd, 42, UNKNOWN.as_ptr(), &mut unknown);
        check!("acc.local", hr >= 0 && !unknown.is_null());
        if !unknown.is_null() {
            let vtable = unknown.cast::<*const [H; 3]>().read();
            let release: unsafe extern "system" fn(This) -> u32 =
                core::mem::transmute((*vtable)[2]);
            release(unknown);
        }
        if init >= 0 {
            CoUninitialize();
        }
    }
    failures
}

#[link(name = "oleacc", kind = "raw-dylib")]
unsafe extern "system" {
    fn AccessibleObjectFromWindow(hwnd: H, id: u32, iid: *const u32, out: *mut This) -> i32;
    fn LresultFromObject(iid: *const u32, wp: H, object: This) -> isize;
}
#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: H, flags: u32) -> i32;
    fn CoUninitialize();
}
const UNKNOWN: [u32; 4] = [0, 0, 0xc0, 0x46000000];
pub unsafe fn on_request(hwnd: H, wp: H) -> isize {
    let mut store = core::ptr::null_mut();
    unsafe {
        if SHGetPropertyStoreForWindow(hwnd, UNKNOWN.as_ptr(), &mut store) < 0 || store.is_null() {
            return 0;
        }
        let result = LresultFromObject(UNKNOWN.as_ptr(), wp, store);
        ((**store).release)(store);
        result
    }
}
