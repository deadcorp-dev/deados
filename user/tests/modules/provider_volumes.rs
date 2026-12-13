use super::{CloseHandle, GetLastError, GetModuleFileNameW, H, record, w};
use core::ptr::null_mut;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetVolumePathNameW(p: *const u16, out: *mut u16, n: u32) -> i32;
    fn GetVolumeNameForVolumeMountPointW(p: *const u16, out: *mut u16, n: u32) -> i32;
    fn GetVolumePathNamesForVolumeNameW(
        p: *const u16,
        out: *mut u16,
        n: u32,
        need: *mut u32,
    ) -> i32;
    fn FindFirstVolumeW(out: *mut u16, n: u32) -> H;
    fn FindNextVolumeW(h: H, out: *mut u16, n: u32) -> i32;
    fn FindVolumeClose(h: H) -> i32;
    fn CreateFileW(
        p: *const u16,
        access: u32,
        share: u32,
        sa: H,
        creation: u32,
        flags: u32,
        template: H,
    ) -> H;
    fn GetFinalPathNameByHandleW(h: H, out: *mut u16, n: u32, flags: u32) -> u32;
}
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryObject(h: H, class: u32, out: *mut u64, n: u32, used: *mut u32) -> u32;
    fn NtQueryVolumeInformationFile(h: H, io: *mut H, out: *mut u64, n: u32, class: u32) -> u32;
}
pub(super) unsafe fn test() -> u32 {
    let mut failures = 0;
    let mut check = |tag: &str, ok: bool| {
        record(tag, ok as u32);
        failures += u32::from(!ok)
    };
    unsafe {
        let mut path = [0u16; 512];
        let count = GetModuleFileNameW(0, path.as_mut_ptr(), 512);
        let mut drive = [0u16; 260];
        let mut id = [0u16; 64];
        let mut list = [0u16; 512];
        let mut n = 0;
        check(
            "root",
            count >= 4
                && GetVolumePathNameW(path.as_ptr(), drive.as_mut_ptr(), 260) != 0
                && drive[0] == path[0]
                && drive[2] == 92,
        );
        check(
            "volume-id",
            GetVolumeNameForVolumeMountPointW(drive.as_ptr(), id.as_mut_ptr(), 64) != 0
                && id.starts_with(&w(br"\\?\Volume{"))
                && id[48] == 92
                && id[49] == 0,
        );
        check(
            "volume-short",
            GetVolumePathNamesForVolumeNameW(id.as_ptr(), list.as_mut_ptr(), 1, &mut n) == 0
                && GetLastError() == 234
                && n >= 5,
        );
        check(
            "mounts",
            GetVolumePathNamesForVolumeNameW(id.as_ptr(), list.as_mut_ptr(), 512, &mut n) != 0
                && list[..n as usize]
                    .windows(4)
                    .any(|s| (0..4).all(|i| s[i] == drive[i]))
                && list[n as usize - 1] == 0,
        );
        let handle = FindFirstVolumeW(list.as_mut_ptr(), 512);
        check("volumes", handle != H::MAX);
        if handle != H::MAX {
            let mut found = false;
            for _ in 0..128 {
                if (0..49).all(|i| list[i] == id[i]) {
                    found = true
                }
                if FindNextVolumeW(handle, list.as_mut_ptr(), 512) == 0 {
                    break;
                }
            }
            check("volumes-end", found && GetLastError() == 18);
            check("volumes-close", FindVolumeClose(handle) != 0);
        }
        let h = CreateFileW(path.as_ptr(), 0x80000000, 7, 0, 3, 0, 0);
        check("file-open", h != H::MAX);
        if h == H::MAX {
            return failures;
        }
        let need = GetFinalPathNameByHandleW(h, null_mut(), 0, 0);
        check(
            "final-path",
            need == count + 5
                && GetFinalPathNameByHandleW(h, list.as_mut_ptr(), 512, 0) == count + 4
                && list.starts_with(&w(br"\\?\")),
        );
        check(
            "final-guid",
            GetFinalPathNameByHandleW(h, list.as_mut_ptr(), 512, 1) > 49
                && (0..49).all(|i| list[i] == id[i]),
        );
        let native = GetFinalPathNameByHandleW(h, list.as_mut_ptr(), 512, 2);
        let mut info = [0u64; 256];
        let data = info.as_mut_ptr();
        check(
            "object-info",
            NtQueryObject(h, 0, data, 56, &mut n) == 0
                && n == 56
                && (info[0] >> 32) & 1 != 0
                && info[1] as u32 >= 1,
        );
        check(
            "object-type",
            NtQueryObject(h, 2, data, 2048, &mut n) == 0
                && info[0] as u16 == 8
                && info[1] != 0
                && (0..4).all(|i| *(info[1] as *const u16).add(i) == w(b"File")[i]),
        );
        check(
            "native-name",
            native > 8
                && NtQueryObject(h, 1, data, 2048, &mut n) == 0
                && (info[0] as u16 as u32) == 2 * native
                && info[1] != 0
                && (0..native as usize).all(|i| *(info[1] as *const u16).add(i) == list[i]),
        );
        let mut io = [0usize; 2];
        check(
            "fs-device",
            NtQueryVolumeInformationFile(h, io.as_mut_ptr(), data, 8, 4) == 0
                && io[1] == 8
                && info[0] as u32 == 7,
        );
        check(
            "fs-size",
            NtQueryVolumeInformationFile(h, io.as_mut_ptr(), data, 24, 3) == 0
                && io[1] == 24
                && info[0] >= info[1]
                && info[2] as u32 != 0
                && info[2] >> 32 >= 512,
        );
        check(
            "fs-attrs",
            NtQueryVolumeInformationFile(h, io.as_mut_ptr(), data, 2048, 5) == 0
                && io[1] > 12
                && info[0] >> 32 > 0
                && info[1] as u32 != 0,
        );
        check("file-release", CloseHandle(h) != 0);
    }
    failures
}
