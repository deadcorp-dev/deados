//! Same PE verification client on Windows and DeadOS; use a disposable
//! writable drive and a sibling mountprobe.dll. The optional "nested" mode
//! launches existing Programs\driveprobe.exe and Programs\mountprobe.dll on
//! a mounted read-only tree without editing that volume.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use win32::{command, runtime::wide, *};

fn require(ok: bool, check: u32) {
    if !ok {
        unsafe { ExitProcess(check) }
    }
}

fn path(drive: u16, leaf: &str) -> Vec<u16> {
    [drive, 58, 92]
        .into_iter()
        .chain(leaf.encode_utf16())
        .chain([0])
        .collect()
}
fn same(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(&a, &b)| {
            a == b || a <= 127 && b <= 127 && (a as u8).eq_ignore_ascii_case(&(b as u8))
        })
}
unsafe fn module_path(module: Handle) -> Vec<u16> {
    let mut output = [0u16; 512];
    let n = unsafe { GetModuleFileNameW(module, output.as_mut_ptr(), 512) } as usize;
    require(n != 0 && n < output.len(), 10);
    output[..n].to_vec()
}
unsafe fn child(drive: u16, nested: bool) -> ! {
    unsafe {
        let exe = path(
            drive,
            if nested {
                "Programs\\driveprobe.exe"
            } else {
                "driveprobe.exe"
            },
        );
        let library = path(
            drive,
            if nested {
                "Programs\\mountprobe.dll"
            } else {
                "mountprobe.dll"
            },
        );
        require(same(&module_path(null_mut()), &exe[..exe.len() - 1]), 11);
        require(
            GetModuleHandleW(exe.as_ptr()) == GetModuleHandleW(null()),
            12,
        );
        let mut cwd = [0; 512];
        let n = GetCurrentDirectoryW(512, cwd.as_mut_ptr()) as usize;
        let expected = path(drive, if nested { "Programs" } else { "" });
        require(
            n < cwd.len() && same(&cwd[..n], &expected[..expected.len() - 1]),
            13,
        );
        for name in [&library[..], &wide("mountprobe.dll")[..]] {
            let module = LoadLibraryExW(name.as_ptr(), null_mut(), 0);
            require(!module.is_null(), 14);
            require(
                same(&module_path(module), &library[..library.len() - 1]),
                15,
            );
            require(GetModuleHandleW(library.as_ptr()) == module, 16);
            let address = GetProcAddress(module, b"Probe\0".as_ptr().cast());
            require(!address.is_null(), 17);
            let probe: unsafe extern "system" fn() -> u32 = core::mem::transmute(address);
            require(probe() == 0x137, 18);
            require(FreeLibrary(module) != 0, 19);
        }
        ExitProcess(0)
    }
}

unsafe fn spawn(application: *const u16, command: &mut [u16], cwd: &[u16]) -> Result<u32, u32> {
    unsafe {
        let mut info = ProcessInformation::new();
        if CreateProcessW(
            application,
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            0,
            null(),
            cwd.as_ptr(),
            &StartupInfo::new(),
            &mut info,
        ) == 0
        {
            return Err(GetLastError());
        }
        require(CloseHandle(info.thread) != 0, 20);
        require(WaitForSingleObject(info.process, 30000) == 0, 21);
        let mut status = 0;
        require(GetExitCodeProcess(info.process, &mut status) != 0, 22);
        require(CloseHandle(info.process) != 0, 23);
        Ok(status)
    }
}
fn line(exe: &[u16], drive: u16) -> Vec<u16> {
    [34].into_iter()
        .chain(exe[..exe.len() - 1].iter().copied())
        .chain([34, 32])
        .chain("child ".encode_utf16())
        .chain([drive, 0])
        .collect()
}
unsafe fn nested_parent(drive: u16) -> ! {
    unsafe {
        let exe = path(drive, "Programs\\driveprobe.exe");
        let directory = path(drive, "Programs");
        for app in [exe.as_ptr(), null()] {
            let mut command = line(&exe, drive);
            command.pop();
            command.extend(" nested".encode_utf16());
            command.push(0);
            match spawn(app, &mut command, &directory) {
                Ok(0) => {}
                Ok(status) => ExitProcess(20000 + status),
                Err(status) => ExitProcess(10000 + status),
            }
        }
        ExitProcess(0)
    }
}
unsafe fn copy(source: &[u16], destination: &[u16]) -> bool {
    unsafe {
        let from = CreateFileW(source.as_ptr(), 0x80000000, 7, null(), 3, 0x80, null_mut());
        if from == usize::MAX as Handle {
            return false;
        }
        let to = CreateFileW(
            destination.as_ptr(),
            0x40000000,
            0,
            null(),
            1,
            0x80,
            null_mut(),
        );
        if to == usize::MAX as Handle {
            CloseHandle(from);
            return false;
        }
        let mut data = alloc::vec![0u8; 16384];
        let ok = loop {
            let mut read = 0;
            if ReadFile(
                from,
                data.as_mut_ptr().cast(),
                data.len() as u32,
                &mut read,
                null_mut(),
            ) == 0
            {
                break false;
            }
            if read == 0 {
                break true;
            }
            let mut written = 0;
            if WriteFile(to, data.as_ptr().cast(), read, &mut written, null_mut()) == 0
                || read != written
            {
                break false;
            }
        };
        let a = CloseHandle(from);
        let b = CloseHandle(to);
        ok && a != 0 && b != 0
    }
}
unsafe fn parent(drive: u16) -> ! {
    unsafe {
        let source = module_path(null_mut());
        let mut source_dll = source[..source.iter().rposition(|c| *c == 92).unwrap() + 1].to_vec();
        source_dll.extend("mountprobe.dll".encode_utf16());
        source_dll.push(0);
        let mut source_exe = source;
        source_exe.push(0);
        let exe = path(drive, "driveprobe.exe");
        let dll = path(drive, "mountprobe.dll");
        let root = path(drive, "");
        require(copy(&source_exe, &exe), 31);
        require(copy(&source_dll, &dll), 32);
        let mut error = 0;
        for app in [exe.as_ptr(), null()] {
            match spawn(app, &mut line(&exe, drive), &root) {
                Ok(0) => {}
                Ok(status) => {
                    error = 20000 + status;
                    break;
                }
                Err(status) => {
                    error = 10000 + status;
                    break;
                }
            }
        }
        if error == 0 {
            // Relative launch from the foreign current directory.
            require(SetCurrentDirectoryW(root.as_ptr()) != 0, 33);
            let relative = wide("driveprobe.exe");
            match spawn(relative.as_ptr(), &mut line(&relative, drive), &root) {
                Ok(0) => {}
                Ok(status) => error = 30000 + status,
                Err(status) => error = 40000 + status,
            }
        }
        if error == 0 {
            for (leaf, expected) in [("missing.exe", 2), ("Absent\\missing.exe", 3)] {
                let missing = path(drive, leaf);
                require(
                    spawn(missing.as_ptr(), &mut line(&missing, drive), &root) == Err(expected),
                    40 + expected,
                );
            }
            let bad = path(drive, "badimage.exe");
            let file = CreateFileW(bad.as_ptr(), 0x40000000, 0, null(), 1, 0x80, null_mut());
            require(file != usize::MAX as Handle, 45);
            let mut text = [0u8; 72];
            text[..2].copy_from_slice(b"MZ");
            text[60] = 64;
            text[64..68].copy_from_slice(b"PE\0\0");
            text[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
            let mut written = 0;
            require(
                WriteFile(
                    file,
                    text.as_ptr().cast(),
                    text.len() as u32,
                    &mut written,
                    null_mut(),
                ) != 0
                    && written == text.len() as u32
                    && CloseHandle(file) != 0,
                46,
            );
            match spawn(bad.as_ptr(), &mut line(&bad, drive), &root) {
                // The truncated COFF fixture is refused as BAD_EXE_FORMAT
                // or EXE_MACHINE_TYPE_MISMATCH. Neither is a path failure.
                Err(193 | 216) => {}
                Err(status) => error = 50000 + status,
                Ok(status) => error = 60000 + status,
            }
            require(DeleteFileW(bad.as_ptr()) != 0, 48);
        }
        require(DeleteFileW(exe.as_ptr()) != 0, 49);
        require(DeleteFileW(dll.as_ptr()) != 0, 50);
        ExitProcess(error)
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    // Refuse modal loader-error dialogs in this unattended test.
    unsafe {
        SetErrorMode(0x8003);
    }
    let tail = command::command_tail(command::command_line());
    let (first, used) = command::argument(tail);
    let is_child = first.iter().copied().eq("child".encode_utf16());
    let (drive, rest) = if is_child {
        let (drive, consumed) = command::argument(&tail[used..]);
        (drive, &tail[used + consumed..])
    } else {
        (first, &tail[used..])
    };
    let nested = command::argument(rest)
        .0
        .iter()
        .copied()
        .eq("nested".encode_utf16());
    require(drive.len() == 1 && (65..=90).contains(&drive[0]), 1);
    unsafe {
        if is_child {
            child(drive[0], nested);
        }
        if nested {
            nested_parent(drive[0]);
        }
        parent(drive[0])
    }
}
