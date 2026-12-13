use super::{GetLastError, H, record};
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetUserNameW(name: *mut u16, count: *mut u32) -> i32;
    fn LookupAccountNameW(
        system: H,
        account: *const u16,
        sid: *mut u8,
        n: *mut u32,
        domain: *mut u16,
        m: *mut u32,
        usage: *mut u32,
    ) -> i32;
}
#[link(name = "secur32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetUserNameExW(format: u32, name: *mut u16, count: *mut u32) -> u8;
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
        check!(
            "account.sam.size",
            GetUserNameExW(2, core::ptr::null_mut(), &mut count) == 0
                && GetLastError() == 234
                && count > 2
                && count <= 512
        );
        let mut sam = [0u16; 512];
        let need = count;
        count = 512;
        check!(
            "account.sam.value",
            GetUserNameExW(2, sam.as_mut_ptr(), &mut count) != 0
                && count + 1 == need
                && count < 512
                && sam[count as usize] == 0
                && sam[..count as usize].contains(&92)
        );
        let leaf = sam[..(count as usize).min(sam.len())]
            .rsplit(|&c| c == 92)
            .next()
            .unwrap();
        let mut plain = [0xffffu16; 512];
        count = 1;
        check!(
            "account.user.size",
            GetUserNameW(plain.as_mut_ptr(), &mut count) == 0
                && GetLastError() == 122
                && count as usize == leaf.len() + 1
        );
        if count as usize <= plain.len() {
            check!(
                "account.user.value",
                GetUserNameW(plain.as_mut_ptr(), &mut count) != 0
                    && count as usize == leaf.len() + 1
                    && leaf.len() < plain.len()
                    && plain[leaf.len()] == 0
                    && &plain[..leaf.len()] == leaf
            );
        }
        let mut name = [0u16; 20];
        for (p, c) in name.iter_mut().zip("NT AUTHORITY\\system".encode_utf16()) {
            *p = c;
        }
        let (mut n, mut m, mut k) = (0, 0, 88);
        check!(
            "account.size",
            LookupAccountNameW(
                0,
                name.as_ptr(),
                core::ptr::null_mut(),
                &mut n,
                core::ptr::null_mut(),
                &mut m,
                &mut k
            ) == 0
                && GetLastError() == 122
                && n == 12
                && m == 13
                && k == 88
        );
        let mut sid = [0u32; 16];
        let mut domain = [65535u16; 16];
        n = 64;
        m = 16;
        check!(
            "account.system",
            LookupAccountNameW(
                0,
                name.as_ptr(),
                sid.as_mut_ptr().cast(),
                &mut n,
                domain.as_mut_ptr(),
                &mut m,
                &mut k
            ) != 0
                && k == 5
                && n == 64
                && m == 12
                && domain[..13]
                    .iter()
                    .copied()
                    .eq("NT AUTHORITY\0".encode_utf16())
                && sid[..3] == [0x101, 0x05000000, 18]
        );
    }
    failures
}
