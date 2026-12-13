//! Use a fresh directory, isolated from other writers in the temp folder.
use super::{CloseHandle, GetLastError, H, WaitForSingleObject, record, w};
use core::ptr::null_mut;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetTempPathW(n: u32, out: *mut u16) -> u32;
    fn GetTempFileNameW(dir: *const u16, prefix: *const u16, id: u32, out: *mut u16) -> u32;
    fn CreateDirectoryW(dir: *const u16, attrs: H) -> i32;
    fn RemoveDirectoryW(dir: *const u16) -> i32;
    fn MoveFileW(old: *const u16, new: *const u16) -> i32;
    fn DeleteFileW(path: *const u16) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sa: H,
        creation: u32,
        flags: u32,
        template: H,
    ) -> H;
    fn ReadDirectoryChangesW(
        h: H,
        buf: *mut u32,
        len: u32,
        tree: i32,
        filter: u32,
        n: *mut u32,
        ov: H,
        callback: H,
    ) -> i32;
    fn GetOverlappedResult(file: H, ov: H, n: *mut u32, wait: i32) -> i32;
    fn CancelIoEx(file: H, ov: H) -> i32;
    fn CreateEventW(sa: H, manual: i32, initial: i32, name: H) -> H;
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
        let mut temp = [0u16; 520];
        let mut path = [0u16; 520];
        let dir = path.as_mut_ptr();
        if GetTempPathW(520, temp.as_mut_ptr()) == 0
            || GetTempFileNameW(temp.as_ptr(), w(b"dir\0").as_ptr(), 0, dir) == 0
            || DeleteFileW(dir) == 0
            || CreateDirectoryW(dir, 0) == 0
        {
            return 1;
        }
        let len = path.iter().position(|v| *v == 0).unwrap_or(0);
        let mut one = path;
        one[len..len + 7].copy_from_slice(&w(b"\\a.txt\0"));
        let mut two = one;
        two[len + 1] = 98;
        let h = CreateFileW(dir, 1, 7, 0, 3, 0x42000000, 0);
        let event = CreateEventW(0, 1, 0, 0);
        let mut o = [0usize, 0, 0, event];
        let ov = o.as_mut_ptr() as H;
        let mut data = [0u32; 256];
        let mut n = 0;
        let read = |buf: *mut u32| ReadDirectoryChangesW(h, buf, 1024, 0, 1, null_mut(), ov, 0);
        check!(
            "watch-start",
            h != usize::MAX
                && read(data.as_mut_ptr()) != 0
                && GetOverlappedResult(h, ov, &mut n, 0) == 0
                && GetLastError() == 996
        );
        let file = CreateFileW(one.as_ptr(), 0x40000000, 7, 0, 1, 0x80, 0);
        check!(
            "watch-create",
            file != usize::MAX
                && WaitForSingleObject(event, 1200) == 0
                && GetOverlappedResult(h, ov, &mut n, 0) != 0
                && n >= 22
                && data[1] == 1
                && data[2] == 10
                && data[3] as u16 == 97
        );
        CloseHandle(file);
        let renamed = file != usize::MAX && MoveFileW(one.as_ptr(), two.as_ptr()) != 0;
        check!(
            "watch-buffered",
            renamed
                && read(data.as_mut_ptr()) != 0
                && WaitForSingleObject(event, 1200) == 0
                && GetOverlappedResult(h, ov, &mut n, 0) != 0
                && data[1] == 4
                && data[3] as u16 == 97
        );
        let next = (data[0] / 4) as usize;
        check!(
            "watch-rename",
            next > 0 && next + 3 < data.len() && data[next + 1] == 5 && data[next + 3] as u16 == 98
        );
        let pending = read(data.as_mut_ptr()) != 0;
        let removed = file != usize::MAX
            && DeleteFileW(if renamed { two.as_ptr() } else { one.as_ptr() }) != 0;
        check!(
            "watch-delete",
            pending
                && removed
                && WaitForSingleObject(event, 1200) == 0
                && GetOverlappedResult(h, ov, &mut n, 0) != 0
                && data[1] == 2
        );
        check!(
            "watch-cancel",
            read(data.as_mut_ptr()) != 0
                && CancelIoEx(h, ov) != 0
                && WaitForSingleObject(event, 1200) == 0
                && GetOverlappedResult(h, ov, &mut n, 0) == 0
                && GetLastError() == 995
        );
        CloseHandle(h);
        CloseHandle(event);
        check!("watch-retire", RemoveDirectoryW(dir) != 0);
    }
    failures
}
