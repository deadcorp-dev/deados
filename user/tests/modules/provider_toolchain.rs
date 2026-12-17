//! AMD64 toolchain providers, tested without requiring a compiler installation.
use super::{CloseHandle, GetLastError, GetModuleFileNameW, H, record};
use core::ptr::{null, null_mut};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetBinaryTypeW(name: *const u16, result: *mut u32) -> i32;
    fn GetModuleHandleW(name: *const u16) -> H;
    fn K32EnumProcessModulesEx(
        h: H,
        modules: *mut H,
        bytes: u32,
        required: *mut u32,
        filter: u32,
    ) -> i32;
    fn GetProcessGroupAffinity(h: H, count: *mut u16, groups: *mut u16) -> i32;
    fn GetThreadGroupAffinity(h: H, group: *mut u64) -> i32;
    fn SetThreadGroupAffinity(h: H, group: *const H, previous: *mut H) -> i32;
    fn SearchPathW(
        path: *const u16,
        file: *const u16,
        ext: *const u16,
        n: u32,
        out: *mut u16,
        leaf: *mut *mut u16,
    ) -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        attrs: H,
        create: u32,
        flags: u32,
        template: H,
    ) -> H;
    fn ReOpenFile(handle: H, access: u32, share: u32, flags: u32) -> H;
    fn ReadFile(handle: H, data: *mut u8, size: u32, bytes: *mut u32, ov: H) -> i32;
}
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlPcToFileHeader(pc: H, base: *mut H) -> H;
}
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CopySid(cap: u32, dest: *mut u8, src: *const u8) -> i32;
    fn LookupPrivilegeValueW(host: *const u16, name: *const u16, luid: *mut u64) -> i32;
}
fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut buf = [0; N];
    for (out, unit) in buf.iter_mut().zip(text.encode_utf16()) {
        *out = unit;
    }
    buf
}

pub unsafe fn test() -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($name:expr, $value:expr) => {{
            let ok = $value;
            record($name, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let mut name = [0; 512];
        let n = GetModuleFileNameW(0, name.as_mut_ptr(), 512);
        let mut kind = u32::MAX;
        check!(
            "tool-binary",
            n > 0 && n < 512 && GetBinaryTypeW(name.as_ptr(), &mut kind) != 0 && kind == 6
        );
        let mut dll = [0; 512];
        let module = GetModuleHandleW(wide::<24>("kernel32.dll").as_ptr());
        check!(
            "tool-dll",
            module != 0
                && GetModuleFileNameW(module, dll.as_mut_ptr(), 512) != 0
                && GetBinaryTypeW(dll.as_ptr(), &mut kind) == 0
                && GetLastError() == 193
                && kind == 6
        );
        let mut base = 0;
        check!(
            "tool-base",
            RtlPcToFileHeader(test as *const () as H, &mut base) != 0
                && base == GetModuleHandleW(null())
        );
        let mut required = 1;
        check!(
            "tool-32",
            K32EnumProcessModulesEx(H::MAX, null_mut(), 0, &mut required, 1) != 0 && required == 0
        );
        check!(
            "tool-64",
            K32EnumProcessModulesEx(H::MAX, &mut base, 8, &mut required, 2) != 0
                && required >= 8
                && base == GetModuleHandleW(null())
        );
        check!(
            "tool-filter",
            K32EnumProcessModulesEx(H::MAX, null_mut(), 0, &mut required, 4) == 0
                && GetLastError() == 87
        );
        let mut groups = [0u16; 64];
        let mut count = 64;
        check!(
            "tool-groups",
            GetProcessGroupAffinity(H::MAX, &mut count, groups.as_mut_ptr()) != 0 && count > 0
        );
        let mut original = [0usize; 2];
        let mut old = [0; 2];
        let mut reset = [0usize; 2];
        let thread = H::MAX - 1;
        check!(
            "tool-group-query",
            GetThreadGroupAffinity(thread, original.as_mut_ptr().cast()) != 0 && original[0] != 0
        );
        let one = [original[0] & original[0].wrapping_neg(), original[1]];
        check!(
            "tool-group-change",
            SetThreadGroupAffinity(thread, one.as_ptr(), old.as_mut_ptr()) != 0 && old == original
        );
        check!(
            "tool-group-reset",
            SetThreadGroupAffinity(thread, [0; 2].as_ptr(), old.as_mut_ptr()) != 0
                && old == one
                && GetThreadGroupAffinity(thread, reset.as_mut_ptr().cast()) != 0
                && reset == original
        );
        check!(
            "tool-group-restore",
            SetThreadGroupAffinity(thread, original.as_ptr(), null_mut()) != 0
        );
        check!(
            "tool-mask",
            SetThreadGroupAffinity(thread, [1, 0xffff].as_ptr(), null_mut()) == 0
                && GetLastError() == 87
        );
        let mut full = [0; 512];
        let mut leaf = null_mut();
        check!(
            "tool-path",
            SearchPathW(
                null(),
                name.as_ptr(),
                null(),
                512,
                full.as_mut_ptr(),
                &mut leaf
            ) == n
                && full == name
                && !leaf.is_null()
                && leaf.read() != 0
        );
        let file = CreateFileW(name.as_ptr(), 0x80000000, 7, 0, 3, 0, 0);
        let mut data = [0u8; 2];
        let mut done = 0;
        check!(
            "tool-first",
            file != H::MAX
                && ReadFile(file, data.as_mut_ptr(), 1, &mut done, 0) != 0
                && done == 1
                && data[0] == b'M'
        );
        let second = ReOpenFile(file, 0x80000000, 7, 0);
        check!(
            "tool-reopen",
            second != H::MAX
                && second != file
                && ReadFile(second, data.as_mut_ptr(), 2, &mut done, 0) != 0
                && done == 2
                && data == *b"MZ"
        );
        check!(
            "tool-position",
            ReadFile(file, data.as_mut_ptr(), 1, &mut done, 0) != 0 && done == 1 && data[0] == b'Z'
        );
        let released = CloseHandle(second);
        check!("tool-close", CloseHandle(file) != 0 && released != 0);
        let mut luid = 0;
        check!(
            "tool-privilege",
            LookupPrivilegeValueW(
                null(),
                wide::<32>("SeChangeNotifyPrivilege").as_ptr(),
                &mut luid
            ) != 0
                && luid == 23
        );
        let sid = [1u8, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
        let mut out = [0u8; 12];
        check!(
            "tool-sid-short",
            CopySid(11, out.as_mut_ptr(), sid.as_ptr()) == 0
                && GetLastError() == 122
                && out == [0; 12]
        );
        check!(
            "tool-sid",
            CopySid(12, out.as_mut_ptr(), sid.as_ptr()) != 0 && out == sid
        );
    }
    failures
}
