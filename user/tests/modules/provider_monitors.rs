use super::{H, record};
type Rect = [i32; 4];
type Callback = unsafe extern "system" fn(H, H, *mut Rect, *mut u32) -> i32;
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn EnumDisplayMonitors(dc: H, clip: *const Rect, cb: Callback, arg: *mut u32) -> i32;
    fn GetMonitorInfoW(m: H, p: *mut i32) -> i32;
    fn EnumDisplayDevicesW(parent: *const u16, index: u32, p: *mut u32, flags: u32) -> i32;
    fn EnumDisplaySettingsExW(parent: *const u16, index: u32, p: *mut u32, flags: u32) -> i32;
    fn IsRectEmpty(r: *const Rect) -> i32;
    fn IntersectRect(dst: *mut Rect, a: *const Rect, b: *const Rect) -> i32;
    fn GetDisplayConfigBufferSizes(flags: u32, paths: H, modes: H) -> i32;
    fn QueryDisplayConfig(flags: u32, paths: H, p: H, modes: H, m: H, t: H) -> i32;
}
unsafe extern "system" fn visit(m: H, dc: H, r: *mut Rect, n: *mut u32) -> i32 {
    let mut info = [0i32; 10];
    info[0] = 40;
    unsafe {
        if dc == 0
            && *r == [1, 2, 6, 7]
            && GetMonitorInfoW(m, info.as_mut_ptr()) != 0
            && info[9] & 1 == 1
        {
            *n += 1;
        }
    }
    0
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
        let r = [1, 2, 6, 7];
        let mut n = 0;
        check!(
            "monitor.stop",
            EnumDisplayMonitors(0, &r, visit, &mut n) == 0 && n == 1
        );
        let mut a = [2, 3, 7, 8];
        check!(
            "monitor.alias",
            IntersectRect(&raw mut a, &raw const a, &r) != 0
                && a == [2, 3, 6, 7]
                && IsRectEmpty(&a) == 0
        );
        check!(
            "monitor.edges",
            IntersectRect(&mut a, &r, &[6, 2, 10, 7]) == 0 && a == [0; 4] && IsRectEmpty(&a) != 0
        );
        check!(
            "monitor.empty",
            EnumDisplayMonitors(0, &a, visit, &mut n) != 0 && n == 1
        );
        let mut device = [0u32; 210];
        device[0] = 840;
        check!(
            "monitor.adapter",
            EnumDisplayDevicesW(core::ptr::null(), 0, device.as_mut_ptr(), 0) != 0
                && device[1] != 0
        );
        let mut mode = [0u32; 55];
        mode[17] = 220;
        check!(
            "monitor.current",
            EnumDisplaySettingsExW(core::ptr::null(), u32::MAX, mode.as_mut_ptr(), 0) != 0
                && mode[43] > 0
                && mode[44] > 0
        );
        check!(
            "monitor.buffers",
            GetDisplayConfigBufferSizes(2, 0, 0) == 87
        );
        check!("monitor.paths", QueryDisplayConfig(2, 0, 0, 0, 0, 0) == 87);
    }
    failures
}
