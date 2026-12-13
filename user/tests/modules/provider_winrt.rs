//! AMD64 HSTRING storage, caller-owned references and apartment balancing.
use super::{H, record, w};
use core::ptr::{null, null_mut};
#[link(name = "api-ms-win-core-winrt-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn RoInitialize(mode: u32) -> i32;
    fn RoUninitialize();
    fn RoGetActivationFactory(name: H, iid: *const u32, out: *mut H) -> i32;
    fn RoActivateInstance(name: H, out: *mut H) -> i32;
}
#[link(name = "api-ms-win-core-winrt-string-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn WindowsCreateString(src: *const u16, len: u32, out: *mut H) -> i32;
    fn WindowsCreateStringReference(
        src: *const u16,
        len: u32,
        header: *mut u64,
        out: *mut H,
    ) -> i32;
    fn WindowsGetStringRawBuffer(h: H, len: *mut u32) -> *const u16;
    fn WindowsDeleteString(h: H) -> i32;
}
pub unsafe fn test() -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let mut h = 1;
        let mut n = 99;
        check!(
            "rt.empty",
            WindowsCreateString(null(), 0, &mut h) == 0
                && h == 0
                && *WindowsGetStringRawBuffer(0, &mut n) == 0
                && n == 0
                && WindowsDeleteString(0) == 0
        );
        h = 1;
        check!(
            "rt.null",
            WindowsCreateString(null(), 1, &mut h) as u32 == 0x80004003 && h == 0
        );
        let mut src = w(b"A\0B\0");
        let p = src.as_mut_ptr();
        check!("rt.owned", WindowsCreateString(p, 3, &mut h) == 0 && h != 0);
        src[0] = 67;
        let data = WindowsGetStringRawBuffer(h, &mut n);
        check!(
            "rt.copy",
            n == 3
                && !data.is_null()
                && data != p
                && core::slice::from_raw_parts(data, 4) == [65, 0, 66, 0]
        );
        check!("rt.free", WindowsDeleteString(h) == 0);
        let mut header = [0u64; 3];
        let head = header.as_mut_ptr();
        check!(
            "rt.termination",
            WindowsCreateStringReference(p, 2, head, &mut h) as u32 == 0x80000017 && h == 0
        );
        check!(
            "rt.reference",
            WindowsCreateStringReference(p, 3, head, &mut h) == 0
                && h != 0
                && WindowsGetStringRawBuffer(h, null_mut()) == p
        );
        check!("rt.borrow", WindowsDeleteString(h) == 0 && src[0] == 67);
        check!("rt.invalid", RoInitialize(42) as u32 == 0x80070057);
        let hr = RoInitialize(1);
        check!("rt.init", hr == 0);
        if hr >= 0 {
            let again = RoInitialize(1);
            check!("rt.balance", again == 1);
            if again >= 0 {
                RoUninitialize();
            }
            let other = RoInitialize(0);
            check!("rt.model", other as u32 == 0x80010106);
            if other >= 0 {
                RoUninitialize();
            }
            let class = w(b"DeadOS.Unregistered\0");
            let iid = [0u32, 0, 0xc0, 0x46000000];
            let mut out = 1;
            check!(
                "rt.class",
                WindowsCreateString(class.as_ptr(), 19, &mut h) == 0
                    && RoGetActivationFactory(h, iid.as_ptr(), &mut out) as u32 == 0x80040154
                    && out == 0
            );
            out = 1;
            check!(
                "rt.instance",
                RoActivateInstance(h, &mut out) as u32 == 0x80040154 && out == 0
            );
            WindowsDeleteString(h);
            RoUninitialize();
        }
    }
    failures
}
