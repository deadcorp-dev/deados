//! Use a unique volatile test key. Never write or delete an existing key.
use super::{GetCurrentProcessId, H, record, timeGetTime, w};
use core::ptr::{null, null_mut};
#[repr(C)]
struct String16 {
    len: u16,
    max: u16,
    buffer: *const u16,
}
#[repr(C)]
struct Attributes {
    len: u32,
    root: H,
    name: *const String16,
    flags: u32,
    security: H,
    qos: H,
}
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlNtStatusToDosError(s: u32) -> u32;
    fn RtlGetLastNtStatus() -> u32;
    fn RtlInitUnicodeString(s: *mut String16, name: *const u16);
    fn RtlFreeUnicodeString(s: *mut String16);
    fn RtlFormatCurrentUserKeyPath(s: *mut String16) -> u32;
    fn NtCreateKey(
        h: *mut H,
        access: u32,
        oa: *const Attributes,
        index: u32,
        class: H,
        flags: u32,
        result: *mut u32,
    ) -> u32;
    fn NtOpenKeyEx(h: *mut H, access: u32, oa: *const Attributes, flags: u32) -> u32;
    fn NtSetValueKey(
        h: H,
        name: *const String16,
        index: u32,
        kind: u32,
        data: *const u32,
        len: u32,
    ) -> u32;
    fn NtDeleteKey(h: H) -> u32;
    fn NtClose(h: H) -> u32;
}
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegQueryValueExW(
        h: H,
        name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u32,
        len: *mut u32,
    ) -> i32;
}
pub(super) unsafe fn test() -> u32 {
    let mut failures = 0;
    let mut check = |tag: &str, ok: bool| {
        record(tag, ok as u32);
        failures += u32::from(!ok)
    };
    unsafe {
        for (s, n) in [
            (0xc000000d, 87),
            (0xc0000035, 183),
            (0x103, 997),
            (0xc0000022, 5),
            (0xc0000034, 2),
            (0xdeadbeef, 317),
            (0, 0),
        ] {
            check(
                "native-status",
                RtlNtStatusToDosError(s) == n && RtlGetLastNtStatus() == s,
            );
        }
        let mut path = String16 {
            len: 0,
            max: 0,
            buffer: null(),
        };
        let mut name = String16 {
            len: 0,
            max: 0,
            buffer: null(),
        };
        let word = w(b"test\0");
        RtlInitUnicodeString(&mut name, word.as_ptr());
        check(
            "unicode-alias",
            name.len == 8 && name.max == 10 && name.buffer == word.as_ptr(),
        );
        let status = RtlFormatCurrentUserKeyPath(&mut path);
        check(
            "user-key",
            status == 0
                && path.len >= 30
                && path.max > path.len
                && path.len < 400
                && !path.buffer.is_null(),
        );
        if status != 0 || path.buffer.is_null() || path.len >= 400 {
            return failures;
        }
        let mut units = [0u16; 256];
        let count = path.len as usize / 2;
        core::ptr::copy_nonoverlapping(path.buffer, units.as_mut_ptr(), count);
        RtlFreeUnicodeString(&mut path);
        check(
            "unicode-free",
            path.len == 0 && path.max == 0 && path.buffer.is_null(),
        );
        let mut suffix = w(b"\\DeadOS-probe-0000000000000000\0");
        let seed = ((GetCurrentProcessId() as u64) << 32) | timeGetTime() as u64;
        for i in 0..16 {
            suffix[14 + i] = u16::from(b"0123456789ABCDEF"[((seed >> (4 * i)) & 15) as usize])
        }
        for (i, c) in suffix.iter().enumerate() {
            units[count + i] = *c
        }
        RtlInitUnicodeString(&mut path, units.as_ptr());
        let oa = Attributes {
            len: size_of::<Attributes>() as u32,
            root: 0,
            name: &path,
            flags: 64,
            security: 0,
            qos: 0,
        };
        let (mut h, mut disposition) = (0, 0);
        let created = NtCreateKey(&mut h, 0x10003, &oa, 0, 0, 1, &mut disposition);
        check("volatile-create", created == 0 && disposition == 1);
        if created != 0 {
            return failures;
        }
        if disposition != 1 {
            NtClose(h);
            return failures;
        }
        let mut read = 0;
        check("open-key", NtOpenKeyEx(&mut read, 1, &oa, 0) == 0);
        let value = 0x456789abu32;
        check("value-set", NtSetValueKey(h, &name, 0, 4, &value, 4) == 0);
        if read != 0 {
            let (mut kind, mut data, mut size) = (0, 0, 4);
            check(
                "value-query",
                RegQueryValueExW(
                    read,
                    word.as_ptr(),
                    null_mut(),
                    &mut kind,
                    &mut data,
                    &mut size,
                ) == 0
                    && data == value
                    && kind == 4
                    && size == 4,
            );
            check(
                "value-denied",
                NtSetValueKey(read, &name, 0, 4, &value, 4) == 0xc0000022,
            );
            NtClose(read);
        }
        check("delete-key", NtDeleteKey(h) == 0);
        check(
            "deleted-handle",
            NtSetValueKey(h, &name, 0, 4, &value, 4) == 0xc000017c,
        );
        check("close-key", NtClose(h) == 0);
        let mut check_handle = 0;
        let result = NtOpenKeyEx(&mut check_handle, 1, &oa, 0);
        check("missing-key", result == 0xc0000034);
        if result == 0 {
            NtClose(check_handle);
        }
    }
    failures
}
