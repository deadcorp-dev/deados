//! Native directory cursor, capture and Win32 find checks executed at CPL3.
use core::ptr;
use deados_win32::{files::*, ntdll::*, *};
macro_rules! w {
    ($text:literal) => {
        wide::<{ $text.len() }>($text)
    };
}
macro_rules! check {
    ($condition:expr,$code:expr) => {
        if !$condition {
            ExitProcess($code);
        }
    };
}
static READ_ONLY: [u64; 128] = [0; 128];
pub unsafe fn run() {
    unsafe {
        let path = w!("\\??\\C:\\Windows\\System32");
        let unicode = UnicodeString::from_slice(&path);
        let attributes = ObjectAttributes::new(0, &unicode);
        let mut handle = 0;
        let mut io = IoStatusBlock {
            status: 0x5a5a5a5a,
            padding: 0x13572468,
            information: usize::MAX,
        };
        check!(
            NtOpenFile(&mut handle, 0x100001, &attributes, &mut io, 7, 0x21) == 0,
            170
        );
        check!(
            CloseHandle(handle | 0x100000000) == 0 && GetLastError() == 6,
            192
        );
        let mask = w!("*.exe");
        let filter = UnicodeString::from_slice(&mask);
        io.status = 0x5a5a5a5a;
        io.information = usize::MAX;
        check!(
            NtQueryDirectoryFileEx(
                handle,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                READ_ONLY.as_ptr() as *mut _,
                1024,
                3,
                2,
                &filter
            ) as u32
                == 0xc0000005,
            171
        );
        check!(io.status == 0x5a5a5a5a && io.information == usize::MAX, 172);
        let mut output = [0xa5a5a5a5a5a5a5a5u64; 128];
        let bytes = output.as_mut_ptr().cast::<u8>();
        check!(
            NtQueryDirectoryFileEx(
                handle,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                bytes.cast(),
                13,
                12,
                2,
                &filter
            ) as u32
                == 0x80000005,
            173
        );
        check!(
            io.information == 13
                && *bytes.add(13) == 0xa5
                && ptr::read_unaligned(bytes.add(8).cast::<u32>()) == 24,
            174
        );
        let ignored = w!("*.ttf");
        let ignored = UnicodeString::from_slice(&ignored);
        check!(
            NtQueryDirectoryFileEx(
                handle,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                bytes.cast(),
                32,
                12,
                2,
                &ignored
            ) == 0
                && io.information == 0,
            175
        );
        check!(
            NtQueryDirectoryFileEx(
                handle,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                bytes.cast(),
                1024,
                3,
                2,
                &ignored
            ) == 0,
            176
        );
        check!(
            *bytes.add(94) == 101
                && ptr::read_unaligned(bytes.add(60).cast::<u32>()) == 24
                && io.padding == 0x13572468,
            177
        );
        let mut count = 1;
        loop {
            let status = NtQueryDirectoryFileEx(
                handle,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                bytes.cast(),
                1024,
                12,
                2,
                ptr::null(),
            );
            if status as u32 == 0x80000006 {
                break;
            }
            check!(status == 0 && io.information > 12, 178);
            count += 1;
            if count > 10 {
                ExitProcess(179);
            }
        }
        check!(count == 5 && io.information == 0, 180);
        check!(
            NtQueryDirectoryFileEx(
                handle,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                bytes.cast(),
                1024,
                12,
                3,
                ptr::null()
            ) == 0
                && *bytes.add(12) == 101,
            181
        );
        check!(
            NtQueryDirectoryFileEx(
                handle,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                bytes.cast(),
                1024,
                12,
                18,
                ptr::null()
            ) == 0
                && *bytes.add(12) == 101,
            182
        );
        check!(
            NtQueryDirectoryFileEx(
                handle,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                bytes.cast(),
                1024,
                12,
                2,
                ptr::null()
            ) == 0
                && *bytes.add(12) == 114,
            183
        );
        check!(NtClose(handle) == 0, 184);
        let path = w!("C:\\Windows\\*.*\0");
        let mut data = FindDataW::default();
        let search = FindFirstFileW(path.as_ptr(), &mut data);
        check!(search != usize::MAX && data.attributes & 16 != 0, 185);
        let mut count = 1;
        while FindNextFileW(search, &mut data) != 0 {
            check!(data.attributes & 16 != 0, 186);
            count += 1;
            if count > 4 {
                ExitProcess(187);
            }
        }
        check!(
            count == 2
                && GetLastError() == 18
                && FindClose(search) != 0
                && FindClose(search) == 0
                && GetLastError() == 6,
            188
        );
        let relative = w!("*.exe\0");
        let search = FindFirstFileW(relative.as_ptr(), &mut data);
        check!(
            search != usize::MAX && data.size_low > 0 && data.alternate[0] == 0,
            189
        );
        let mut count = 1;
        while FindNextFileW(search, &mut data) != 0 {
            count += 1;
            if count > 10 {
                ExitProcess(190);
            }
        }
        check!(count == 5 && FindClose(search) != 0, 191);
    }
}
