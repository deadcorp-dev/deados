use super::{GetLastError, H, record};
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetPointerDevices(n: *mut u32, devices: H) -> i32;
    fn RegisterPointerDeviceNotifications(h: H, range: i32) -> i32;
    fn GetPointerDevice(h: H, info: *mut u64) -> i32;
    fn GetPointerType(id: u32, kind: *mut u32) -> i32;
    fn GetPointerPenInfo(id: u32, pen: *mut u64) -> i32;
    fn CloseTouchInputHandle(h: H) -> i32;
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
        let mut count = 0;
        let mut data = [0u64; 256];
        check!("digitizer.query", GetPointerDevices(&mut count, 0) != 0);
        check!(
            "digitizer.count",
            GetPointerDevices(core::ptr::null_mut(), 0) == 0 && GetLastError() == 87
        );
        check!(
            "digitizer.window",
            RegisterPointerDeviceNotifications(0, 0) == 0 && GetLastError() == 1400
        );
        check!(
            "digitizer.device",
            GetPointerDevice(0, data.as_mut_ptr()) == 0 && GetLastError() == 87
        );
        check!(
            "digitizer.id",
            GetPointerType(0, &mut count) == 0 && GetLastError() == 87
        );
        check!(
            "digitizer.pen",
            GetPointerPenInfo(0, data.as_mut_ptr()) == 0 && GetLastError() == 87
        );
        check!("digitizer.touch", CloseTouchInputHandle(0) == 0);
    }
    failures
}
