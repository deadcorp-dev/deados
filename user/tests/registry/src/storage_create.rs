//! Native create dispositions preserve grants, identity, sharing and live EOF.
use core::ptr;
use deados_win32::{
    files::{IoStatusBlock, NtCreateFile, NtQueryInformationFile},
    ntdll::{ObjectAttributes, UnicodeString},
    *,
};
const PATH: &str = "C:\\Users\\Default\\AppData\\Local\\NativeIo\\create.bin\0";
const NATIVE: &str = "\\??\\C:\\Users\\Default\\AppData\\Local\\NativeIo\\create.bin";
unsafe fn identity(handle: Handle) -> u64 {
    let mut value = 0;
    let mut io = IoStatusBlock::default();
    assert_eq!(
        unsafe { NtQueryInformationFile(handle, &mut io, (&mut value as *mut u64).cast(), 8, 6) },
        0
    );
    value
}
pub unsafe fn run() {
    unsafe {
        let path = wide::<{ PATH.len() }>(PATH);
        let native = wide::<{ NATIVE.len() }>(NATIVE);
        let name = UnicodeString::from_slice(&native);
        let attributes = ObjectAttributes::new(0, &name);
        let mut io = IoStatusBlock::default();
        assert_eq!(
            CreateFileW(path.as_ptr(), 0xc0000000, 7, ptr::null(), 5, 0x80, 0),
            usize::MAX
        );
        assert_eq!(GetLastError(), 2);
        let original = CreateFileW(path.as_ptr(), 0xc0000000, 7, ptr::null(), 2, 0x82, 0);
        assert_ne!(original, usize::MAX);
        assert_eq!(GetLastError(), 0);
        let old_id = identity(original);
        let mut bytes = 0;
        assert_eq!(
            WriteFile(
                original,
                b"old".as_ptr().cast(),
                3,
                &mut bytes,
                ptr::null_mut()
            ),
            1
        );
        assert_eq!(
            CreateFileW(path.as_ptr(), 0x80000000, 7, ptr::null(), 2, 0x80, 0),
            usize::MAX
        );
        assert_eq!(GetLastError(), 5);
        let mut size = 0;
        assert_eq!(GetFileSizeEx(original, &mut size), 1);
        assert_eq!(size, 3);
        let overwritten = CreateFileW(path.as_ptr(), 0xc0000000, 7, ptr::null(), 2, 0x84, 0);
        assert_ne!(overwritten, usize::MAX);
        assert_eq!(GetLastError(), 183);
        assert_eq!(identity(overwritten), old_id);
        assert_eq!(GetFileSizeEx(original, &mut size), 1);
        assert_eq!(size, 0);
        assert_eq!(GetFileAttributesW(path.as_ptr()) & 6, 6);
        assert_eq!(CloseHandle(overwritten), 1);
        assert_eq!(SetFilePointerEx(original, 0, ptr::null_mut(), 0), 1);
        assert_eq!(
            WriteFile(
                original,
                b"old".as_ptr().cast(),
                3,
                &mut bytes,
                ptr::null_mut()
            ),
            1
        );
        let mut denied = usize::MAX;
        assert_eq!(
            NtCreateFile(
                &mut denied,
                0xc0000000,
                &attributes,
                &mut io,
                ptr::null(),
                0x80,
                7,
                0,
                0x60,
                ptr::null(),
                0
            ) as u32,
            0xc0000022
        );
        assert_eq!(denied, usize::MAX);
        let mut fresh = 0;
        assert_eq!(
            NtCreateFile(
                &mut fresh,
                0xc0010000,
                &attributes,
                &mut io,
                ptr::null(),
                0x80,
                7,
                0,
                0x60,
                ptr::null(),
                0
            ),
            0
        );
        assert_eq!(io.information, 0);
        assert_ne!(identity(fresh), old_id);
        assert_eq!(GetFileAttributesW(path.as_ptr()) & 6, 0);
        assert_eq!(GetFileSizeEx(fresh, &mut size), 1);
        assert_eq!(size, 0);
        assert_eq!(SetFilePointerEx(original, 0, ptr::null_mut(), 0), 1);
        let mut old = [0; 3];
        assert_eq!(
            ReadFile(
                original,
                old.as_mut_ptr().cast(),
                3,
                &mut bytes,
                ptr::null_mut()
            ),
            1
        );
        assert_eq!(&old, b"old");
        assert_eq!(CloseHandle(original), 1);
        assert_eq!(CloseHandle(fresh), 1);
        let truncated = CreateFileW(path.as_ptr(), 0x40000000, 7, ptr::null(), 5, 0x80, 0);
        assert_ne!(truncated, usize::MAX);
        assert_eq!(CloseHandle(truncated), 1);
        assert_eq!(DeleteFileW(path.as_ptr()), 1);
    }
}
