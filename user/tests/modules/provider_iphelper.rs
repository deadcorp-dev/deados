//! No address-change request is started on Windows. The guest has no NIC.
use super::{H, record};
#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn NotifyAddrChange(h: *mut H, overlapped: *mut H) -> u32;
    fn CancelIPChangeNotify(overlapped: *mut H) -> i32;
    fn GetAdaptersAddresses(family: u32, flags: u32, reserved: H, out: H, bytes: *mut u32) -> u32;
    fn GetInterfaceInfo(out: H, bytes: *mut u32) -> u32;
}
#[link(name = "winhttp", kind = "raw-dylib")]
unsafe extern "system" {
    fn WinHttpGetIEProxyConfigForCurrentUser(config: *mut usize) -> i32;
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
    let mut buffer = [0usize; 4];
    let mut n = 0;
    unsafe {
        check!(
            "adapter.family",
            GetAdaptersAddresses(9999, 0, 0, 0, &mut n) == 87
        );
        check!(
            "adapter.cancel",
            CancelIPChangeNotify(buffer.as_mut_ptr()) == 0
        );
        check!(
            "proxy.invalid",
            WinHttpGetIEProxyConfigForCurrentUser(core::ptr::null_mut()) == 0
                && super::GetLastError() == 87
        );
        if guest {
            check!(
                "offline.proxy",
                WinHttpGetIEProxyConfigForCurrentUser(buffer.as_mut_ptr()) == 0
                    && super::GetLastError() == 2 && buffer == [0; 4]
            );
            let mut handle = 0;
            check!(
                "offline.notify",
                NotifyAddrChange(&mut handle, buffer.as_mut_ptr()) == 50
                    && handle == 0
                    && buffer == [0; 4]
            );
            check!(
                "offline.address",
                GetAdaptersAddresses(0, 0, 0, 0, &mut n) == 232
            );
            check!("offline.info", GetInterfaceInfo(0, &mut n) == 232);
        }
    }
    failures
}
