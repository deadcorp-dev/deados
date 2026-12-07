//! Execute the unchanged authored PE over native-verified argument cases.
use super::require;
use alloc::vec::Vec;
use core::ptr;
use win32::*;
#[path = "args_cases.rs"]
mod cases;
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Cursor<'_> {
    fn dword(&mut self) -> u32 {
        require(self.at + 4 <= self.bytes.len(), 1620);
        let value = u32::from_le_bytes(self.bytes[self.at..self.at + 4].try_into().unwrap());
        self.at += 4;
        value
    }
    fn row(&mut self, expected: &str) {
        let n = self.dword() as usize;
        require(n <= 32766 && self.at + n * 2 <= self.bytes.len(), 1621);
        let actual = self.bytes[self.at..self.at + n * 2]
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]));
        require(actual.eq(expected.encode_utf16()), 1622);
        self.at += n * 2;
    }
}
unsafe fn make_file(name: &str) {
    unsafe {
        let name = runtime::wide(name);
        let file = CreateFileW(
            name.as_ptr(),
            0x40000000,
            7,
            ptr::null(),
            2,
            0x80,
            ptr::null_mut(),
        );
        require(file as usize != usize::MAX, 1623);
        let mut n = 0;
        require(
            WriteFile(
                file,
                b"authored\n".as_ptr().cast(),
                9,
                &mut n,
                ptr::null_mut(),
            ) != 0
                && n == 9,
            1624,
        );
        require(CloseHandle(file) != 0, 1625);
    }
}
pub unsafe fn check() {
    unsafe {
        const DIRECTORY: &str = "C:\\Users\\Default\\AppData\\Local\\DeadOS";
        const IMAGE: &str = "C:\\Windows\\System32\\args-process.exe";
        const TRACE: &str = "C:\\Users\\Default\\AppData\\Local\\DeadOS\\args.trace";
        for directory in [
            "C:\\Users\\Default\\AppData\\Local\\DeadOS\\dir.txt",
            "C:\\Users\\Default\\AppData\\Local\\DeadOS\\sub",
        ] {
            let path = runtime::wide(directory);
            require(
                CreateDirectoryW(path.as_ptr(), ptr::null()) != 0 || GetLastError() == 183,
                1626,
            );
        }
        let files = [
            "C:\\Users\\Default\\AppData\\Local\\DeadOS\\a.txt",
            "C:\\Users\\Default\\AppData\\Local\\DeadOS\\B.txt",
            "C:\\Users\\Default\\AppData\\Local\\DeadOS\\two words.txt",
            "C:\\Users\\Default\\AppData\\Local\\DeadOS\\sub\\z.txt",
        ];
        for path in files {
            make_file(path);
        }
        let image = runtime::wide(IMAGE);
        let directory = runtime::wide(DIRECTORY);
        let trace = runtime::wide(TRACE);
        for case in cases::CASES {
            let mut environment = Vec::new();
            for (key, value) in [
                ("SystemRoot", "C:\\Windows"),
                ("DEADOS_ARGS_TRACE", TRACE),
                ("DEADOS_SAMPLE", "original"),
                (
                    "DEADOS_ARGS_WILDCARD",
                    if case.wildcard { "1" } else { "0" },
                ),
                (
                    "DEADOS_ARGS_NEWMODE",
                    if case.new_mode != 0 { "1" } else { "0" },
                ),
                (
                    "DEADOS_ARGS_MUTATE_FIRST",
                    if case.mutate_first { "1" } else { "0" },
                ),
            ] {
                environment.extend(key.encode_utf16());
                environment.push(61);
                environment.extend(value.encode_utf16());
                environment.push(0);
            }
            environment.push(0);
            let mut line = runtime::wide(case.command);
            let startup = StartupInfo::new();
            let mut process = ProcessInformation::new();
            require(
                CreateProcessW(
                    image.as_ptr(),
                    line.as_mut_ptr(),
                    ptr::null(),
                    ptr::null(),
                    0,
                    0x400,
                    environment.as_ptr().cast(),
                    directory.as_ptr(),
                    &startup,
                    &mut process,
                ) != 0,
                1627,
            );
            require(WaitForSingleObject(process.process, 10000) == 0, 1628);
            let mut status = 0;
            require(
                GetExitCodeProcess(process.process, &mut status) != 0 && status == 0,
                1629,
            );
            require(
                CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
                1630,
            );
            let file = CreateFileW(
                trace.as_ptr(),
                0x80000000,
                7,
                ptr::null(),
                3,
                0x80,
                ptr::null_mut(),
            );
            require(file as usize != usize::MAX, 1631);
            let mut size = 0i64;
            require(
                GetFileSizeEx(file, &mut size) != 0 && (32..65536).contains(&size),
                1632,
            );
            let mut bytes = alloc::vec![0u8; size as usize];
            let mut n = 0;
            require(
                ReadFile(
                    file,
                    bytes.as_mut_ptr().cast(),
                    size as u32,
                    &mut n,
                    ptr::null_mut(),
                ) != 0
                    && n as i64 == size,
                1633,
            );
            require(CloseHandle(file) != 0, 1634);
            let mut input = Cursor {
                bytes: &bytes,
                at: 0,
            };
            require(
                input.dword() == 0x32524741
                    && input.dword() as usize == case.arguments.len()
                    && input.dword() == 6,
                1635,
            );
            require(
                input.dword() == case.new_mode as u32 && input.dword() == u32::from(case.wildcard),
                1636,
            );
            let fallback = alloc::format!("\"{IMAGE}\"");
            let command = if case.command.is_empty() {
                &fallback
            } else {
                case.command
            };
            require(
                input.dword() as usize == command.encode_utf16().count()
                    && input.dword() == 0
                    && input.dword() == 0,
                1637,
            );
            input.row(command);
            for argument in case.arguments {
                input.row(if *argument == "<actual-image>" {
                    IMAGE
                } else {
                    argument
                });
            }
            input.row(if case.mutate_first {
                "before-first"
            } else {
                "original"
            });
            require(
                input.dword() as usize == case.arguments.len()
                    && input.dword() == 6
                    && input.dword() == case.new_mode as u32,
                1638,
            );
            input.row(if case.mutate_first {
                "before-first"
            } else {
                "original"
            });
            for argument in case.arguments {
                input.row(if *argument == "<actual-image>" {
                    IMAGE
                } else {
                    argument
                });
            }
            require(input.at == bytes.len(), 1639);
        }
        for name in files.into_iter().chain([TRACE]) {
            let path = runtime::wide(name);
            require(DeleteFileW(path.as_ptr()) != 0, 1640);
        }
    }
}
