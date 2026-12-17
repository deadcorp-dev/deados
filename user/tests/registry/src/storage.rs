//! Writes cross the real native boundary and are recovered by the next guest.
use core::ptr;
use deados_win32::{
    files::{IoStatusBlock, NtFlushBuffersFile, NtSetInformationFile, NtWriteFile},
    *,
};
const NAME: &str = "C:\\Users\\Default\\AppData\\Local\\storage-probe.bin\0";
const DIRECTORY: &str = "C:\\Users\\Default\\AppData\\Local\\NativeIo\0";
const CREATED: &str = "C:\\Users\\Default\\AppData\\Local\\NativeIo\\probe.bin\0";
const NATIVE: &str = "\\??\\C:\\Users\\Default\\AppData\\Local\\NativeIo\\probe.bin";
static READ_ONLY: [u64; 4] = [0x5a5a5a5a5a5a5a5a; 4];
pub unsafe fn run() {
    unsafe {
        let name = wide::<{ NAME.len() }>(NAME);
        if GetFileAttributesW(name.as_ptr()) == u32::MAX {
            return;
        }
        let directory = wide::<{ DIRECTORY.len() }>(DIRECTORY);
        let made = CreateDirectoryW(directory.as_ptr(), ptr::null());
        assert!(made == 1 || GetLastError() == 183);
        let created_name = wide::<{ CREATED.len() }>(CREATED);
        let native_name = wide::<{ NATIVE.len() }>(NATIVE);
        let unicode = deados_win32::ntdll::UnicodeString::from_slice(&native_name);
        let attributes = deados_win32::ntdll::ObjectAttributes::new(0, &unicode);
        let mut creation_io = IoStatusBlock::default();
        assert_eq!(
            deados_win32::files::NtCreateFile(
                READ_ONLY.as_ptr() as *mut _,
                0xc0000000,
                &attributes,
                &mut creation_io,
                ptr::null(),
                0x80,
                7,
                3,
                0x60,
                ptr::null(),
                0
            ) as u32,
            0xc0000005
        );
        let created = CreateFileW(
            created_name.as_ptr(),
            0xc0000000,
            7,
            ptr::null(),
            4,
            0x80,
            0,
        );
        assert_ne!(created, usize::MAX);
        let existed = GetLastError() == 183;
        let mut count = 0;
        let mut before = [0; 6];
        if existed {
            assert_eq!(
                ReadFile(
                    created,
                    before.as_mut_ptr().cast(),
                    6,
                    &mut count,
                    ptr::null_mut()
                ),
                1
            );
            assert_eq!(&before, b"native");
        }
        assert_eq!(SetFilePointerEx(created, 0, ptr::null_mut(), 0), 1);
        assert_eq!(
            WriteFile(
                created,
                b"native".as_ptr().cast(),
                6,
                &mut count,
                ptr::null_mut()
            ),
            1
        );
        assert_eq!(count, 6);
        let mut standard = [0u64; 3];
        assert_eq!(
            files::NtQueryInformationFile(
                created,
                &mut creation_io,
                standard.as_mut_ptr().cast(),
                24,
                5
            ),
            0
        );
        assert_eq!(standard[0], 1 << 20);
        assert_eq!(standard[1], 6);
        let mut network = [0u64; 7];
        // The provider checks both native record layouts against the bindings in ntdll.rs.
        assert_eq!(
            files::NtQueryFullAttributesFile(
                (&raw const attributes).cast(),
                network.as_mut_ptr().cast(),
            ),
            0
        );
        assert_eq!(&network[4..6], &standard[..2]);
        assert_eq!(FlushFileBuffers(created), 1);
        assert_eq!(CloseHandle(created), 1);
        assert_eq!(
            CreateFileW(
                created_name.as_ptr(),
                0x40000000,
                7,
                ptr::null(),
                1,
                0x80,
                0
            ),
            usize::MAX
        );
        assert_eq!(GetLastError(), 80);
        super::storage_names::run();
        super::storage_create::run();
        let reader = CreateFileW(name.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0);
        let writer = CreateFileW(name.as_ptr(), 0xc0000000, 7, ptr::null(), 3, 0x80, 0);
        assert_ne!(reader, usize::MAX);
        assert_ne!(writer, usize::MAX);
        let expected: [u8; 1537] = core::array::from_fn(|i| ((i * 17 + 31) % 251) as u8);
        let mut io = IoStatusBlock {
            status: 0xa5a5a5a5,
            padding: 0x5a5a5a5a,
            information: usize::MAX,
        };
        assert_eq!(
            NtWriteFile(
                reader,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                expected.as_ptr().cast(),
                1,
                ptr::null(),
                ptr::null()
            ) as u32,
            0xc0000022
        );
        assert_eq!(io.status, 0xa5a5a5a5);
        assert_eq!(io.information, usize::MAX);
        assert_eq!(
            NtWriteFile(
                writer,
                0,
                None,
                ptr::null_mut(),
                READ_ONLY.as_ptr() as *mut _,
                expected.as_ptr().cast(),
                1,
                ptr::null(),
                ptr::null()
            ) as u32,
            0xc0000005
        );
        assert_eq!(
            NtWriteFile(
                writer,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                1usize as *const _,
                1,
                ptr::null(),
                ptr::null()
            ) as u32,
            0xc0000005
        );
        assert_eq!(io.status, 0xa5a5a5a5);
        assert_eq!(io.padding, 0x5a5a5a5a);
        assert_eq!(
            NtWriteFile(
                writer,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                ptr::null(),
                0,
                ptr::null(),
                ptr::null()
            ),
            0
        );
        assert_eq!(io.information, 0);
        assert_eq!(io.padding, 0x5a5a5a5a);
        let mut count = 0;
        assert_eq!(
            WriteFile(
                writer,
                expected.as_ptr().cast(),
                1537,
                &mut count,
                ptr::null_mut()
            ),
            1
        );
        assert_eq!(count, 1537);
        let mut size = 0;
        assert_eq!(GetFileSizeEx(reader, &mut size), 1);
        assert_eq!(size, 1537);
        let at = 1600i64;
        let byte = 99u8;
        assert_eq!(
            NtWriteFile(
                writer,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                (&byte as *const u8).cast(),
                1,
                &at,
                ptr::null()
            ),
            0
        );
        let mut data = [0; 1601];
        assert_eq!(
            ReadFile(
                reader,
                data.as_mut_ptr().cast(),
                1601,
                &mut count,
                ptr::null_mut()
            ),
            1
        );
        assert_eq!(count, 1601);
        assert_eq!(&data[..1537], &expected);
        assert_eq!(&data[1537..1600], &[0; 63]);
        assert_eq!(data[1600], 99);
        assert_eq!(SetFilePointerEx(writer, 1537, ptr::null_mut(), 0), 1);
        assert_eq!(SetEndOfFile(writer), 1);
        let append = CreateFileW(name.as_ptr(), 0x100004, 7, ptr::null(), 3, 0x80, 0);
        assert_ne!(append, usize::MAX);
        let at = 0i64;
        assert_eq!(
            NtWriteFile(
                append,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                (&byte as *const u8).cast(),
                1,
                &at,
                ptr::null()
            ),
            0
        );
        assert_eq!(GetFileSizeEx(reader, &mut size), 1);
        assert_eq!(size, 1538);
        assert_eq!(
            NtSetInformationFile(append, &mut io, (&at as *const i64).cast(), 8, 20) as u32,
            0xc0000022
        );
        assert_eq!(SetEndOfFile(writer), 1);
        assert_eq!(FlushFileBuffers(writer), 1);
        assert_eq!(NtFlushBuffersFile(reader, &mut io) as u32, 0xc0000022);
        assert_eq!(SetFilePointerEx(reader, 0, ptr::null_mut(), 0), 1);
        assert_eq!(
            ReadFile(
                reader,
                data.as_mut_ptr().cast(),
                1601,
                &mut count,
                ptr::null_mut()
            ),
            1
        );
        assert_eq!(count, 1537);
        assert_eq!(&data[..1537], &expected);
        assert_eq!(CloseHandle(append), 1);
        assert_eq!(CloseHandle(reader), 1);
        assert_eq!(CloseHandle(writer), 1);
    }
}
