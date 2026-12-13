//! Desktop session uses a local user profile on both test systems.
use super::{CloseHandle, GetLastError, H, WaitForSingleObject, record};
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateEventW(sa: H, manual: i32, initial: i32, name: H) -> H;
    fn SetEvent(event: H) -> i32;
}
#[link(name = "userenv", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegisterGPNotification(event: H, machine: i32) -> i32;
    fn UnregisterGPNotification(event: H) -> i32;
    fn EnterCriticalPolicySection(machine: i32) -> H;
    fn LeaveCriticalPolicySection(section: H) -> i32;
    fn GetProfileType(flags: *mut u32) -> i32;
}
pub unsafe fn test(guest: bool) -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    let mut flags = u32::MAX;
    check!(
        "profile.local",
        unsafe { GetProfileType(&mut flags) } != 0 && flags == 0
    );
    if guest {
        unsafe {
            let event = CreateEventW(0, 1, 0, 0);
            check!(
                "gp-register",
                event != 0 && RegisterGPNotification(event, 0) == 0 && GetLastError() == 1060
            );
            check!(
                "gp-unregister",
                UnregisterGPNotification(event) == 0 && GetLastError() == 6
            );
            check!(
                "gp-event",
                WaitForSingleObject(event, 0) == 258
                    && SetEvent(event) != 0
                    && WaitForSingleObject(event, 0) == 0
                    && CloseHandle(event) != 0
            );
            check!(
                "gp-enter",
                EnterCriticalPolicySection(1) == 0 && GetLastError() == 1060
            );
            check!(
                "gp-leave",
                LeaveCriticalPolicySection(0) == 0 && GetLastError() == 6
            );
        }
    }
    failures
}
