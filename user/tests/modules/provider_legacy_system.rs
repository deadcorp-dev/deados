//! AMD64 legacy Win32 queries. Compare properties that do not depend on
//! the logged-in user, installed memory or application manifest.
use super::{GetLastError, SetEnvironmentVariableA, record};

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetUserNameA(name: *mut u8, count: *mut u32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExpandEnvironmentStringsA(src: *const u8, dst: *mut u8, count: u32) -> u32;
    fn GlobalMemoryStatus(status: *mut u64);
    fn GlobalMemoryStatusEx(status: *mut u64) -> i32;
    fn GetVersionExA(info: *mut u32) -> i32;
    fn VerifyVersionInfoA(info: *const u32, fields: u32, conditions: u64) -> i32;
    fn VerSetConditionMask(mask: u64, field: u32, condition: u8) -> u64;
}

pub unsafe fn test() -> u32 {
    let mut failures = 0;
    let mut check = |label: &str, ok: bool| {
        record(label, ok as u32);
        failures += u32::from(!ok);
    };
    unsafe {
        let mut name = [0xffu8; 514];
        let mut count = 1;
        check(
            "account.ansi.size",
            GetUserNameA(name.as_mut_ptr(), &mut count) == 0 && GetLastError() == 122 && count > 1,
        );
        // Build 26100 returns twice the successful count on a short buffer
        // for the single-byte account names in this profile.
        count /= 2;
        let needed = count as usize;
        check(
            "account.ansi.exact",
            (2..name.len()).contains(&needed)
                && GetUserNameA(name.as_mut_ptr(), &mut count) != 0
                && count as usize == needed
                && !name[..needed - 1].contains(&0)
                && name[needed - 1] == 0
                && name[needed] == 0xff,
        );

        let key = b"DEADOS_PROBE_EXPAND\0".as_ptr();
        let input = b"[%deados_probe_expand%]%DEADOS_PROBE_ABSENT%\0".as_ptr();
        let expected = b"[abc]%DEADOS_PROBE_ABSENT%\0";
        let mut out = [0xff; 64];
        let n = expected.len() as u32;
        check(
            "expand.set",
            SetEnvironmentVariableA(key, b"abc\0".as_ptr()) != 0,
        );
        check(
            "expand.size",
            ExpandEnvironmentStringsA(input, core::ptr::null_mut(), 0) == n + 1,
        );
        check(
            "expand.short",
            ExpandEnvironmentStringsA(input, out.as_mut_ptr(), n) == n + 1
                && out[0] == 0
                && out[1] == 0xff,
        );
        check(
            "expand.exact",
            ExpandEnvironmentStringsA(input, out.as_mut_ptr(), n + 1) == n
                && &out[..expected.len()] == expected
                && out[expected.len()] == 0xff,
        );
        check(
            "expand.remove",
            SetEnvironmentVariableA(key, core::ptr::null()) != 0,
        );

        // MEMORYSTATUS ends after six SIZE_T counts. Leave a guard word.
        let mut legacy = [u64::MAX; 8];
        let mut extended = [0u64; 8];
        extended[0] = 64;
        GlobalMemoryStatus(legacy.as_mut_ptr());
        check(
            "memory.legacy",
            legacy[0] as u32 == 56
                && legacy[0] >> 32 <= 100
                && legacy[7] == u64::MAX
                && GlobalMemoryStatusEx(extended.as_mut_ptr()) != 0
                && legacy[1] == extended[1]
                && legacy[1] > 0
                && legacy[2] <= legacy[1]
                && legacy[3] >= legacy[4]
                && legacy[5] == extended[5]
                && legacy[6] <= legacy[5],
        );

        // OSVERSIONINFOEXA has a 128-byte string and product type at byte 154.
        let mut version = [0u32; 39];
        version[0] = 156;
        let product = VerSetConditionMask(0, 0x80, 1);
        check(
            "version.ansi.product",
            GetVersionExA(version.as_mut_ptr()) != 0
                && VerifyVersionInfoA(version.as_ptr(), 0x80, product) != 0,
        );
        version[38] ^= 1 << 16;
        check(
            "version.ansi.mismatch",
            VerifyVersionInfoA(version.as_ptr(), 0x80, product) == 0 && GetLastError() == 1150,
        );
    }
    failures
}
