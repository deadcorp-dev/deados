//! Cross-process tests observe the child through real handles and native waits.
use core::ptr;
use deados_win32::*;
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
pub unsafe fn run() {
    unsafe {
        let variable = w!("DEADOS_TEST\0");
        let initial = w!("child value\0");
        let changed = w!("parent after spawn\0");
        let mut buffer = [0x5a5au16; 128];
        let system = w!("SystemRoot\0");
        check!(
            GetEnvironmentVariableW(system.as_ptr(), ptr::null_mut(), 0) == 11,
            150
        );
        check!(
            GetEnvironmentVariableW(system.as_ptr(), buffer.as_mut_ptr(), 2) == 11
                && buffer[0] == 0x5a5a,
            151
        );
        let source = w!("%SystemRoot%\\System32\\%NOT_PRESENT%\0");
        let count = ExpandEnvironmentStringsW(source.as_ptr(), buffer.as_mut_ptr(), 128);
        check!(
            count > 0
                && buffer[..count as usize - 1]
                    .iter()
                    .copied()
                    .eq("C:\\Windows\\System32\\%NOT_PRESENT%".encode_utf16()),
            152
        );
        let app = w!("C:\\Windows\\System32\\process-probe.exe\0");
        let directory = w!("C:\\Windows\0");
        let mut startup: StartupInfo = core::mem::zeroed();
        startup.size = core::mem::size_of::<StartupInfo>() as u32;
        let missing = w!("not-present.exe\0");
        let mut failed = ProcessInformation {
            process: usize::MAX,
            thread: usize::MAX,
            pid: 0x5a5a5a5a,
            tid: 0x5a5a5a5a,
        };
        check!(
            CreateProcessW(
                missing.as_ptr(),
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                0,
                0,
                ptr::null(),
                ptr::null(),
                &startup,
                &mut failed
            ) == 0
                && GetLastError() == 2,
            153
        );
        check!(
            failed.process == usize::MAX && failed.pid == 0x5a5a5a5a,
            154
        );
        for custom in [false, true] {
            check!(
                SetEnvironmentVariableW(variable.as_ptr(), initial.as_ptr()) != 0,
                155
            );
            let inherited = w!("\"custom argv zero\" --startup-child \"two words\"\0");
            let explicit = w!("\"custom argv zero\" --custom\0");
            let mut command = [0u16; 128];
            let line = if custom {
                &explicit[..]
            } else {
                &inherited[..]
            };
            command[..line.len()].copy_from_slice(line);
            let environment = w!("DEADOS_TEST=custom value\0\0");
            let mut child = ProcessInformation::default();
            check!(
                CreateProcessW(
                    app.as_ptr(),
                    command.as_mut_ptr(),
                    ptr::null(),
                    ptr::null(),
                    0,
                    if custom { 0x400 } else { 0 },
                    if custom {
                        environment.as_ptr().cast()
                    } else {
                        ptr::null()
                    },
                    directory.as_ptr(),
                    &startup,
                    &mut child
                ) != 0,
                156
            );
            check!(
                child.pid != GetCurrentProcessId() && child.tid != GetCurrentThreadId(),
                157
            );
            check!(
                ntdll::NtTerminateProcess(child.thread, 99) as u32 == 0xc0000024,
                168
            );
            let mut exit = 0;
            check!(
                GetExitCodeProcess(child.process, &mut exit) != 0 && exit == 259,
                158
            );
            check!(WaitForSingleObject(child.thread, 0) == 258, 159);
            check!(
                SetEnvironmentVariableW(variable.as_ptr(), changed.as_ptr()) != 0,
                160
            );
            check!(WaitForSingleObject(child.process, 5000) == 0, 161);
            check!(
                GetExitCodeProcess(child.process, &mut exit) != 0 && exit == 0,
                162
            );
            check!(WaitForSingleObject(child.thread, 0) == 0, 163);
            let count = GetEnvironmentVariableW(variable.as_ptr(), buffer.as_mut_ptr(), 128);
            check!(
                buffer[..count as usize]
                    .iter()
                    .copied()
                    .eq("parent after spawn".encode_utf16()),
                164
            );
            check!(
                CloseHandle(child.process) != 0 && CloseHandle(child.thread) != 0,
                165
            );
        }
        check!(
            SetEnvironmentVariableW(variable.as_ptr(), ptr::null()) != 0,
            166
        );
        SetLastError(0);
        check!(
            GetEnvironmentVariableW(variable.as_ptr(), buffer.as_mut_ptr(), 128) == 0
                && GetLastError() == 203,
            167
        );
    }
}
