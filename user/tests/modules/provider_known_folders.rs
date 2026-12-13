use super::{H, record};
#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHGetKnownFolderPath(folder: *const u32, flags: u32, token: H, out: *mut *mut u16) -> i32;
    fn SHGetFolderPathW(owner: H, id: i32, token: H, flags: u32, out: *mut u16) -> i32;
}
#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoTaskMemFree(p: *mut u16);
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
        let windows = [0xf38bf404, 0x42f21d43, 0xde670593, 0x23fc280b];
        let local = [0xf1b32785, 0x4fcf6fba, 0x8e7b559d, 0x9170157f];
        for (name, id, key) in [
            ("known.windows", 0x24, windows),
            ("known.local", 0x1c, local),
        ] {
            let mut path = [0u16; 260];
            let mut p = core::ptr::null_mut();
            let mut q = core::ptr::null_mut();
            let ok = SHGetFolderPathW(0, id | 0x4000, 0, 0, path.as_mut_ptr()) == 0
                && SHGetKnownFolderPath(key.as_ptr(), 0x4000, 0, &mut p) == 0
                && !p.is_null()
                && SHGetKnownFolderPath(key.as_ptr(), 0x4000, 0, &mut q) == 0
                && !q.is_null()
                && p != q;
            CoTaskMemFree(p);
            check!(
                name,
                ok && path[0] != 0
                    && path
                        .iter()
                        .position(|v| *v == 0)
                        .is_some_and(|end| (0..=end).all(|i| *q.add(i) == path[i]))
            );
            CoTaskMemFree(q);
        }
        let mut p = 1usize as *mut u16;
        check!(
            "known.missing",
            SHGetKnownFolderPath([0u32; 4].as_ptr(), 0, 0, &mut p) as u32 == 0x80070002
                && p.is_null()
        );
    }
    failures
}
