use super::{GetLastError, H, record};
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegisterDeviceNotificationW(h: H, filter: H, flags: u32) -> H;
    fn RegisterPowerSettingNotification(h: H, guid: *const u32, flags: u32) -> H;
    fn UnregisterDeviceNotification(h: H) -> i32;
    fn UnregisterPowerSettingNotification(h: H) -> i32;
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
            "notice.filter",
            RegisterDeviceNotificationW(0, 0, 0) == 0 && GetLastError() == 87
        );
        check!(
            "notice.device",
            UnregisterDeviceNotification(0) == 0 && GetLastError() == 6
        );
        check!(
            "notice.flags",
            RegisterPowerSettingNotification(0, [0u32; 4].as_ptr(), 256) == 0
                && GetLastError() == 87
        );
        check!(
            "notice.power",
            UnregisterPowerSettingNotification(0) == 0 && GetLastError() == 87
        );
    }
    failures
}
