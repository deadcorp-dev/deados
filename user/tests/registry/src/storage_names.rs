//! File-name transactions and delete-pending lifetime at the real CPL3 boundary.
use core::ptr;
use deados_win32::{
    file_util,
    files::{IoStatusBlock, NtQueryInformationFile, NtSetInformationFile},
    *,
};
const TARGET: &str = "C:\\Users\\Default\\AppData\\Local\\NativeIo\\atomic.bin";
fn id(handle: Handle) -> u64 {
    let mut io = IoStatusBlock::default();
    let mut value = 0u64;
    assert_eq!(
        unsafe { NtQueryInformationFile(handle, &mut io, (&mut value as *mut u64).cast(), 8, 6) },
        0
    );
    value
}
pub unsafe fn run() {
    unsafe {
        let invalid = wide::<{ INVALID.len() }>(INVALID);
        assert_eq!(
            CreateFileW(invalid.as_ptr(), 0x40000000, 7, ptr::null(), 1, 0x80, 0),
            usize::MAX
        );
        assert_eq!(GetLastError(), 123);
        let target = wide::<{ TARGET.len() }>(TARGET);
        let terminated = file_util::terminated(&target).unwrap();
        file_util::replace(&target, b"old").unwrap();
        let old = CreateFileW(terminated.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0);
        assert_ne!(old, usize::MAX);
        let old_id = id(old);
        file_util::replace(&target, b"new").unwrap();
        let new = CreateFileW(terminated.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0);
        assert_ne!(new, usize::MAX);
        assert_ne!(id(new), old_id);
        let mut bytes = [0; 3];
        let mut count = 0;
        assert_eq!(
            ReadFile(
                old,
                bytes.as_mut_ptr().cast(),
                3,
                &mut count,
                ptr::null_mut()
            ),
            1
        );
        assert_eq!(&bytes, b"old");
        assert_eq!(
            ReadFile(
                new,
                bytes.as_mut_ptr().cast(),
                3,
                &mut count,
                ptr::null_mut()
            ),
            1
        );
        assert_eq!(&bytes, b"new");
        assert_eq!(CloseHandle(old), 1);
        assert_eq!(CloseHandle(new), 1);
        let denied = CreateFileW(terminated.as_ptr(), 0x80000000, 1, ptr::null(), 3, 0x80, 0);
        assert_ne!(denied, usize::MAX);
        assert_eq!(DeleteFileW(terminated.as_ptr()), 0);
        assert_eq!(GetLastError(), 32);
        assert_eq!(CloseHandle(denied), 1);
        let held = CreateFileW(terminated.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0);
        assert_ne!(held, usize::MAX);
        let deleting = CreateFileW(terminated.as_ptr(), 0x110000, 7, ptr::null(), 3, 0x80, 0);
        assert_ne!(deleting, usize::MAX);
        let mut io = IoStatusBlock::default();
        let yes = 1u8;
        let no = 0u8;
        assert_eq!(
            NtSetInformationFile(deleting, &mut io, (&yes as *const u8).cast(), 1, 13),
            0
        );
        assert_eq!(GetFileAttributesW(terminated.as_ptr()), u32::MAX);
        assert_eq!(GetLastError(), 303);
        assert_eq!(
            NtSetInformationFile(deleting, &mut io, (&no as *const u8).cast(), 1, 13),
            0
        );
        assert_ne!(GetFileAttributesW(terminated.as_ptr()), u32::MAX);
        assert_eq!(CloseHandle(deleting), 1);
        assert_eq!(DeleteFileW(terminated.as_ptr()), 1);
        assert_eq!(GetFileAttributesW(terminated.as_ptr()), u32::MAX);
        assert_eq!(GetLastError(), 303);
        assert_eq!(
            ReadFile(
                held,
                bytes.as_mut_ptr().cast(),
                3,
                &mut count,
                ptr::null_mut()
            ),
            1
        );
        assert_eq!(&bytes, b"new");
        assert_eq!(CloseHandle(held), 1);
        assert_eq!(GetFileAttributesW(terminated.as_ptr()), u32::MAX);
        assert_eq!(GetLastError(), 2);
        file_util::replace(&target, b"one").unwrap();
        let moved = wide::<{ MOVED.len() }>(MOVED);
        let moved_path = file_util::terminated(&moved).unwrap();
        assert_eq!(MoveFileExW(terminated.as_ptr(), moved_path.as_ptr(), 8), 1);
        assert_eq!(GetFileAttributesW(terminated.as_ptr()), u32::MAX);
        file_util::replace(&target, b"two").unwrap();
        assert_eq!(MoveFileExW(terminated.as_ptr(), moved_path.as_ptr(), 0), 0);
        assert_eq!(GetLastError(), 183);
        let target_open = CreateFileW(moved_path.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0);
        assert_ne!(target_open, usize::MAX);
        assert_eq!(MoveFileExW(terminated.as_ptr(), moved_path.as_ptr(), 1), 0);
        assert_eq!(GetLastError(), 5);
        assert_eq!(CloseHandle(target_open), 1);
        assert_eq!(MoveFileExW(terminated.as_ptr(), moved_path.as_ptr(), 1), 1);
        assert_eq!(file_util::contents(&moved, &mut bytes).unwrap(), 3);
        assert_eq!(&bytes, b"two");
        assert_eq!(DeleteFileW(moved_path.as_ptr()), 1);
    }
}
const MOVED: &str = "C:\\Users\\Default\\AppData\\Local\\NativeIo\\moved.bin";
const INVALID: &str = "C:\\Users\\Default\\AppData\\Local\\NativeIo\\file:stream\0";
