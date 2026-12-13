use super::record;
use core::ptr::{null, null_mut};
#[link(name = "netapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn NetGetJoinInformation(server: *const u16, name: *mut *mut u16, status: *mut u32) -> u32;
    fn NetApiBufferFree(buffer: *mut u16) -> u32;
    fn DsRoleGetPrimaryDomainInformation(
        server: *const u16,
        level: u32,
        info: *mut *mut u32,
    ) -> u32;
    fn DsRoleFreeMemory(info: *mut u32);
    fn NetGetAadJoinInformation(tenant: *const u16, info: *mut *mut u8) -> i32;
    fn NetFreeAadJoinInformation(info: *mut u8);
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
        let mut name = null_mut();
        let mut status = 0;
        check!(
            "net.join",
            NetGetJoinInformation(null(), &mut name, &mut status) == 0
                && !name.is_null()
                && matches!(status, 1 | 2)
                && (status == 1) == (*name == 0)
        );
        check!("net.free", NetApiBufferFree(name) == 0);
        let mut basic = null_mut();
        check!(
            "net.role",
            DsRoleGetPrimaryDomainInformation(null(), 1, &mut basic) == 0
                && !basic.is_null()
                && *basic == 0
                && *basic.add(1) & 0x01000000 == 0
        );
        if !basic.is_null() {
            DsRoleFreeMemory(basic);
        }
        let mut account = null_mut();
        let hr = NetGetAadJoinInformation(null(), &mut account);
        record("net.hr", hr as u32);
        record("net.present", u32::from(!account.is_null()));
        check!("net.cloud", hr == 1 && account.is_null());
        if !account.is_null() {
            NetFreeAadJoinInformation(account);
        }
    }
    failures
}
