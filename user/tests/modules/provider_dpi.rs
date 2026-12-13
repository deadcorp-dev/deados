//! Awareness selection is per-process, tested only in this throwaway probe.
use super::{GetLastError, H, record};
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn MonitorFromPoint(point: i64, flags: u32) -> H;
    fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetDpiForWindow(h: H) -> u32;
    fn GetDpiForSystem() -> u32;
    fn SetProcessDpiAwarenessContext(c: isize) -> i32;
    fn GetThreadDpiAwarenessContext() -> isize;
    fn GetAwarenessFromDpiAwarenessContext(c: isize) -> i32;
    fn IsValidDpiAwarenessContext(c: isize) -> i32;
    fn AreDpiAwarenessContextsEqual(a: isize, b: isize) -> i32;
    fn IsProcessDPIAware() -> i32;
}
#[link(name = "api-ms-win-shcore-scaling-l1-1-1", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetDpiForMonitor(h: H, kind: u32, x: *mut u32, y: *mut u32) -> i32;
    fn GetScaleFactorForMonitor(h: H, scale: *mut u32) -> i32;
    fn SetProcessDpiAwareness(awareness: i32) -> i32;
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
        check!(
            "dpi.context",
            IsValidDpiAwarenessContext(-4) != 0 && IsValidDpiAwarenessContext(0) == 0
        );
        check!(
            "dpi.invalid",
            SetProcessDpiAwarenessContext(0) == 0 && GetLastError() == 87
        );
        check!("dpi.select", SetProcessDpiAwarenessContext(-4) != 0);
        let c = GetThreadDpiAwarenessContext();
        check!(
            "dpi.read",
            GetAwarenessFromDpiAwarenessContext(c) == 2
                && AreDpiAwarenessContextsEqual(c, -4) != 0
                && IsProcessDPIAware() != 0
        );
        check!(
            "dpi.repeat",
            SetProcessDpiAwarenessContext(-2) == 0 && GetLastError() == 5
        );
        check!("dpi.shcore", SetProcessDpiAwareness(1) as u32 == 0x80070005);
        check!(
            "dpi.screen",
            GetSystemMetricsForDpi(0, 144) == GetSystemMetrics(0)
        );
        check!(
            "dpi.fixed",
            GetSystemMetricsForDpi(5, 192) == GetSystemMetricsForDpi(5, 96)
        );
        check!(
            "dpi.icons",
            GetSystemMetricsForDpi(11, 144) == 48 && GetSystemMetricsForDpi(50, 192) == 32
        );
        check!(
            "dpi.scroll",
            GetSystemMetricsForDpi(2, 192) == 2 * GetSystemMetricsForDpi(2, 96)
        );
        check!(
            "dpi.zero",
            GetSystemMetricsForDpi(0, 0) == 0 && GetLastError() == 87
        );
        check!(
            "dpi.index",
            GetSystemMetricsForDpi(-1, 96) == 0 && GetLastError() == 87
        );
        let m = MonitorFromPoint(0, 1);
        let (mut x, mut y, mut scale) = (0, 0, 0);
        check!(
            "dpi.system",
            GetDpiForWindow(0) == 0 && GetDpiForSystem() > 0
        );
        check!(
            "dpi.monitor",
            m != 0 && GetDpiForMonitor(m, 0, &mut x, &mut y) == 0 && x != 0 && x == y
        );
        check!(
            "dpi.scale",
            GetScaleFactorForMonitor(m, &mut scale) == 0 && scale > 0
        );
        check!(
            "dpi.bad",
            GetDpiForMonitor(0, 0, &mut x, &mut y) as u32 == 0x80070006
        );
    }
    failures
}
