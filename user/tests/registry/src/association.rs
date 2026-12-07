//! Actual authored registry classes dispatch to real separately loaded handlers.
use core::ptr;
use deados_win32::{shell::ExecuteInfo, *};
pub unsafe fn run() {
    unsafe {
        for (target, expected, directory) in [
            (
                "tahoma.ttf",
                "C:\\Windows\\Fonts\\tahoma.ttf",
                "C:\\Windows\\Fonts",
            ),
            ("\\Windows", "C:\\Windows", ""),
            (
                "deados-test:quoted\"target",
                "deados-test:quoted\"target",
                "",
            ),
        ] {
            let mut file = [0; 512];
            for (out, unit) in file.iter_mut().zip(target.encode_utf16()) {
                *out = unit;
            }
            let mut value = [0; 512];
            for (out, unit) in value.iter_mut().zip(expected.encode_utf16()) {
                *out = unit;
            }
            let variable = wide::<20>("DEADOS_ASSOC_TARGET\0");
            assert_eq!(
                SetEnvironmentVariableW(variable.as_ptr(), value.as_ptr()),
                1
            );
            let mut cwd = [0; 512];
            let mut child_cwd = [0; 512];
            if directory.is_empty() {
                assert!(GetCurrentDirectoryW(512, cwd.as_mut_ptr()) > 0);
            } else {
                for (out, unit) in cwd.iter_mut().zip(directory.encode_utf16()) {
                    *out = unit;
                }
                child_cwd.copy_from_slice(&cwd);
            }
            let directory_variable = wide::<17>("DEADOS_ASSOC_DIR\0");
            assert_eq!(
                SetEnvironmentVariableW(directory_variable.as_ptr(), cwd.as_ptr()),
                1
            );
            let parameters = wide::<15>("/x \"two words\"\0");
            let mut info = ExecuteInfo {
                size: core::mem::size_of::<ExecuteInfo>() as u32,
                mask: 0x540,
                file: file.as_ptr(),
                parameters: parameters.as_ptr(),
                directory: if directory.is_empty() {
                    ptr::null()
                } else {
                    child_cwd.as_ptr()
                },
                show: 1,
                ..core::mem::zeroed()
            };
            assert_eq!(ShellExecuteExW(&mut info), 1);
            assert!(info.instance > 32 && info.process != 0);
            assert_eq!(WaitForSingleObject(info.process, u32::MAX), 0);
            let mut exit = 0x103;
            assert_eq!(GetExitCodeProcess(info.process, &mut exit), 1);
            assert_eq!(exit, 0);
            assert_eq!(CloseHandle(info.process), 1);
        }
        let absent = wide::<{ ABSENT.len() }>(ABSENT);
        let mut info = ExecuteInfo {
            size: core::mem::size_of::<ExecuteInfo>() as u32,
            mask: 0x540,
            file: absent.as_ptr(),
            show: 1,
            ..core::mem::zeroed()
        };
        assert_eq!(ShellExecuteExW(&mut info), 0);
        assert_eq!(GetLastError(), 1155);
        assert_eq!(info.process, 0);
        let missing = wide::<{ MISSING.len() }>(MISSING);
        info.file = missing.as_ptr();
        assert_eq!(ShellExecuteExW(&mut info), 0);
        assert_eq!(GetLastError(), 2);
        let variable = wide::<20>("DEADOS_ASSOC_TARGET\0");
        assert_eq!(SetEnvironmentVariableW(variable.as_ptr(), ptr::null()), 1);
        let variable = wide::<17>("DEADOS_ASSOC_DIR\0");
        assert_eq!(SetEnvironmentVariableW(variable.as_ptr(), ptr::null()), 1);
    }
}
const ABSENT: &str = "unregistered-deados:anything\0";
const MISSING: &str = "C:\\Windows\\System32\\missing.ttf\0";
