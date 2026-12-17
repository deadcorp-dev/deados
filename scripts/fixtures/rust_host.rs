//! AMD64 Windows and DeadOS compiler smoke test. Use a real inherited pipe
//! so a zero exit status without the requested output cannot pass.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr};
#[cfg(devlink_probe)]
mod devlink;
#[cfg(driver_probe)]
mod rust_driver_abi;
#[cfg(driver_probe)]
mod rust_reload;
#[cfg(devlink_probe)]
mod wlan_abi;

core::arch::global_asm!(include_str!("../../user/win32/src/stack.S"));
type H = usize;
#[repr(C)]
#[derive(Default)]
struct Child {
    process: H,
    thread: H,
    pid: u32,
    tid: u32,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetModuleFileNameW(module: H, buffer: *mut u16, count: u32) -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: H,
        creation: u32,
        flags: u32,
        template: H,
    ) -> H;
    fn CreateEventW(attr: H, manual: i32, initial: i32, name: H) -> H;
    fn GetOverlappedResult(file: H, ov: *mut H, count: *mut u32, wait: i32) -> i32;
    #[cfg(not(devlink_probe))]
    fn GetFileType(h: H) -> u32;
    fn GetFileSizeEx(h: H, size: *mut u64) -> i32;
    #[cfg(not(any(driver_probe, devlink_probe)))]
    fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
    fn GetCommandLineW() -> *const u16;
    fn GetStdHandle(which: u32) -> H;
    fn CreatePipe(read: *mut H, write: *mut H, security: *const H, size: u32) -> i32;
    fn ReadFile(h: H, data: *mut u8, size: u32, read: *mut u32, ov: H) -> i32;
    fn WriteFile(h: H, data: *const u8, size: u32, written: *mut u32, ov: H) -> i32;
    fn CloseHandle(h: H) -> i32;
    fn GetLastError() -> u32;
    fn OutputDebugStringA(s: *const u8);
    fn InitializeProcThreadAttributeList(
        list: *mut H,
        count: u32,
        flags: u32,
        bytes: *mut H,
    ) -> i32;
    fn UpdateProcThreadAttribute(
        list: *mut H,
        flags: u32,
        key: H,
        value: *const H,
        size: H,
        prev: H,
        out: H,
    ) -> i32;
    fn DeleteProcThreadAttributeList(list: *mut H);
    fn CreateProcessW(
        path: *const u16,
        cmd: *mut u16,
        pa: H,
        ta: H,
        inherit: i32,
        flags: u32,
        env: H,
        dir: H,
        start: *const H,
        child: *mut Child,
    ) -> i32;
    fn GetExitCodeProcess(h: H, status: *mut u32) -> i32;
    fn WaitForSingleObject(h: H, ms: u32) -> u32;
    fn ExitProcess(code: u32) -> !;
}

#[cfg(not(devlink_probe))]
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtWriteFile(
        h: H,
        event: H,
        apc: H,
        ctx: H,
        io: *mut H,
        data: *const u8,
        len: u32,
        offset: H,
        key: H,
    ) -> i32;
}

#[cfg(not(devlink_probe))]
fn stream_child() {
    unsafe {
        let line = GetCommandLineW();
        let mut size = 0;
        while line.add(size).read_volatile() != 0 {
            size += 1;
        }
        if !core::slice::from_raw_parts(line, size).ends_with(&[32, 45, 45, 112, 105, 112, 101]) {
            return;
        }
        let mut n = 0;
        if cfg!(cargo_probe) {
            let input = GetStdHandle(-10i32 as u32);
            let mut probe = 0u8;
            if GetFileType(input) != 2
                || ReadFile(input, &mut probe, 1, &mut n, 0) == 0
                || n != 0
                || WriteFile(input, &probe, 1, &mut n, 0) == 0
                || n != 1
            {
                ExitProcess(12);
            }
        }
        let mut io = [0usize; 2];
        if WriteFile(
            GetStdHandle(-11i32 as u32),
            b"win32 ".as_ptr(),
            6,
            &mut n,
            0,
        ) == 0
            || n != 6
        {
            ExitProcess(10);
        }
        if NtWriteFile(
            GetStdHandle(-12i32 as u32),
            0,
            0,
            0,
            io.as_mut_ptr(),
            b"native\n".as_ptr(),
            7,
            0,
            0,
        ) != 0
            || io != [0, 7]
        {
            ExitProcess(11);
        }
        ExitProcess(0);
    }
}

fn trace(s: &[u8]) {
    for chunk in s.chunks(96) {
        let mut line = [0u8; 100];
        line[..chunk.len()].copy_from_slice(chunk);
        unsafe {
            OutputDebugStringA(line.as_ptr());
            WriteFile(
                GetStdHandle(-11i32 as u32),
                line.as_ptr(),
                chunk.len() as u32,
                &mut 0,
                0,
            );
        }
    }
}

fn status(code: u32) {
    let mut line = *b"result=00000000\n";
    for i in 0..8 {
        line[7 + i] = b"0123456789abcdef"[((code >> (28 - i * 4)) & 15) as usize];
    }
    trace(&line);
}

struct Owned(H);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

// Only the guest verifier supplies -d and attaches a fresh FAT32 drive.
fn scratch() -> bool {
    switch(b'd')
}
fn switch(value: u8) -> bool {
    unsafe {
        let line = GetCommandLineW();
        let mut len = 0;
        while line.add(len).read_volatile() != 0 {
            len += 1;
        }
        core::slice::from_raw_parts(line, len).ends_with(&[32, 45, u16::from(value)])
    }
}

#[cfg(not(devlink_probe))]
fn launch(program: &[u8], args: &[u8]) -> Result<(), u32> {
    launch_to(program, args, &mut trace)
}

fn spawn_redirected(
    cmd: &mut [u16; 512],
    directory: &[u16; 512],
    inherit_all: bool,
) -> Result<(Owned, Owned), u32> {
    unsafe {
        let (mut read, mut write) = (0, 0);
        if CreatePipe(&mut read, &mut write, [24, 0, 1].as_ptr(), 0) == 0 {
            return Err(GetLastError());
        }
        let reader = Owned(read);
        let writer = Owned(write);
        // Also exercise ordinary bInheritHandles with redirected streams,
        // as used by std::process::Command on Windows.
        let input = if inherit_all {
            let nul = [78u16, 85, 76, 0];
            let h = CreateFileW(
                nul.as_ptr(),
                0xc0000000,
                7,
                [24usize, 0, 1].as_ptr() as H,
                3,
                0,
                0,
            );
            if h == H::MAX {
                return Err(GetLastError());
            }
            Some(Owned(h))
        } else {
            None
        };
        let mut list = [0usize; 32];
        let mut bytes = core::mem::size_of_val(&list);
        if InitializeProcThreadAttributeList(list.as_mut_ptr(), 1, 0, &mut bytes) == 0 {
            return Err(GetLastError());
        }
        let mut startup = [0usize; 14];
        startup[0] = if inherit_all { 104 } else { 112 };
        startup[10] = input.as_ref().map_or(0, |h| h.0);
        startup[7] = 0x100 << 32;
        startup[11] = write;
        startup[12] = write;
        startup[13] = list.as_ptr() as H;
        let mut child = Child::default();
        let ok = UpdateProcThreadAttribute(list.as_mut_ptr(), 0, 0x20002, &write, 8, 0, 0) != 0
            && CreateProcessW(
                ptr::null(),
                cmd.as_mut_ptr(),
                0,
                0,
                1,
                if inherit_all { 0 } else { 0x80000 },
                0,
                directory.as_ptr() as usize,
                startup.as_ptr(),
                &mut child,
            ) != 0;
        let error = GetLastError();
        DeleteProcThreadAttributeList(list.as_mut_ptr());
        if !ok {
            return Err(error);
        }
        drop(writer);
        let process = Owned(child.process);
        drop(Owned(child.thread));
        Ok((process, reader))
    }
}

fn launch_to(program: &[u8], args: &[u8], output: &mut impl FnMut(&[u8])) -> Result<(), u32> {
    unsafe {
        let mut cmd = [0u16; 512];
        let n = GetModuleFileNameW(0, cmd.as_mut_ptr(), 512) as usize;
        if n == 0 || n >= 512 {
            return Err(GetLastError());
        }
        let mut at = cmd[..n].iter().rposition(|&x| x == 92).ok_or(3u32)? + 1;
        if !cfg!(driver_probe) && program.ends_with(b"rust-lld.exe") {
            let mut path = [0u16; 512];
            path[..at].copy_from_slice(&cmd[..at]);
            for (dest, byte) in path[at..].iter_mut().zip(b"hello.obj") {
                *dest = u16::from(*byte);
            }
            let file = CreateFileW(path.as_ptr(), 0x80000000, 7, 0, 3, 0, 0);
            if file == H::MAX {
                return Err(GetLastError());
            }
            let file = Owned(file);
            let mut size = 0;
            let mut data = [0u8; 2048];
            let mut bytes = 0;
            if GetFileSizeEx(file.0, &mut size) == 0
                || ReadFile(file.0, data.as_mut_ptr(), 2048, &mut bytes, 0) == 0
            {
                return Err(GetLastError());
            }
            if size < 20 || bytes as u64 != size.min(2048) || data[..2] != [0x64, 0x86] {
                return Err(193);
            }
            // LLVM uses an OVERLAPPED offset on a synchronous file for
            // small inputs. Check both the data and the completion result.
            for offset in [1, size as usize] {
                let event = CreateEventW(0, 0, 0, 0);
                if event == 0 {
                    return Err(GetLastError());
                }
                let event = Owned(event);
                let mut ov = [0usize, 0, offset, event.0];
                let mut sample = [0; 8];
                let mut count = 99;
                let read = ReadFile(
                    file.0,
                    sample.as_mut_ptr(),
                    8,
                    &mut count,
                    ov.as_mut_ptr() as H,
                );
                let error = GetLastError();
                if WaitForSingleObject(event.0, 0) != 0 {
                    return Err(1460);
                }
                let mut transferred = 99;
                let completed = GetOverlappedResult(file.0, ov.as_mut_ptr(), &mut transferred, 0);
                if offset == 1 {
                    if read == 0
                        || count != 8
                        || completed == 0
                        || transferred != 8
                        || sample != data[1..9]
                    {
                        return Err(13);
                    }
                } else if read != 0
                    || error != 38
                    || count != 0
                    || completed != 0
                    || GetLastError() != 38
                    || transferred != 0
                {
                    return Err(38);
                }
            }
            trace(b"COFF amd64\n");
        }
        let suffix = program;
        let mut directory = [0u16; 512];
        directory[..at].copy_from_slice(&cmd[..at]);
        if scratch() {
            if cfg!(driver_probe) {
                directory.fill(0);
                directory[..3].copy_from_slice(&[68, 58, 92]);
            } else if program.starts_with(br"target\") {
                cmd[0] = 68;
                at = 3;
            }
        }
        if at + suffix.len() + args.len() + 4 > cmd.len() {
            return Err(206);
        }
        cmd.copy_within(..at, 1);
        cmd[0] = 34;
        at += 1;
        for &c in suffix.iter().chain(b"\" ").chain(args) {
            cmd[at] = c as u16;
            at += 1;
        }
        cmd[at] = 0;
        let (process, reader) =
            spawn_redirected(&mut cmd, &directory, cfg!(cargo_probe) && args == b"--pipe")?;
        let mut data = [0u8; 512];
        let mut n = 0;
        loop {
            if ReadFile(reader.0, data.as_mut_ptr(), 512, &mut n, 0) == 0 {
                let err = GetLastError();
                if err != 109 {
                    return Err(err);
                }
                break;
            }
            if n == 0 {
                break;
            }
            output(&data[..n as usize]);
        }
        let mut code = 0;
        if WaitForSingleObject(process.0, 30000) != 0
            || GetExitCodeProcess(process.0, &mut code) == 0
        {
            return Err(1460);
        }
        if code != 0 {
            return Err(code);
        }
        Ok(())
    }
}

// Isolate Cargo's writable home and select the staged compiler explicitly.
#[cfg(not(any(driver_probe, devlink_probe)))]
fn cargo_environment() -> Result<(), u32> {
    let mut path = [0u16; 512];
    let length = unsafe { GetModuleFileNameW(0, path.as_mut_ptr(), 512) } as usize;
    if length == 0 || length >= path.len() {
        return Err(206);
    }
    let dir = path[..length].iter().rposition(|&x| x == 92).ok_or(3u32)? + 1;
    for (name, value) in [
        ("CARGO_TARGET_DIR", "target"),
        ("CARGO_HOME", "cargo-home"),
        ("RUSTC", r"rust\bin\rustc.exe"),
    ] {
        let mut key = [0u16; 32];
        for (out, unit) in key.iter_mut().zip(name.encode_utf16()) {
            *out = unit;
        }
        if dir + value.len() >= path.len() {
            return Err(206);
        }
        path[dir..].fill(0);
        for (out, unit) in path[dir..].iter_mut().zip(value.encode_utf16()) {
            *out = unit;
        }
        let mut destination = path;
        if scratch() && name == "CARGO_TARGET_DIR" {
            destination[0] = 68;
        }
        if unsafe { SetEnvironmentVariableW(key.as_ptr(), destination.as_ptr()) } == 0 {
            return Err(unsafe { GetLastError() });
        }
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    #[cfg(devlink_probe)]
    devlink::main();
    #[cfg(not(devlink_probe))]
    stream_child();
    #[cfg(driver_probe)]
    {
        let result = rust_reload::exercise();
        status(result.err().unwrap_or(0));
        unsafe { ExitProcess(i32::from(result.is_err()) as u32) }
    }
    #[cfg(not(any(driver_probe, devlink_probe)))]
    run_toolchain()
}

#[cfg(not(any(driver_probe, devlink_probe)))]
fn run_toolchain() -> ! {
    let compiler = br"rust\bin\rustc.exe".as_slice();
    let compile: &[u8] = if cfg!(std_probe) {
        b"--edition=2024 -Cpanic=abort -O -Cprefer-dynamic --emit=obj hello.rs -o hello.obj"
    } else {
        b"--edition=2024 -Cpanic=abort -O --emit=obj hello.rs -o hello.obj"
    };
    let link: &[u8] = if cfg!(std_probe) {
        b"-flavor link /entry:start /subsystem:console /nodefaultlib /out:hello.exe hello.obj kernel32.lib ruststd.lib"
    } else {
        b"-flavor link /entry:start /subsystem:console /nodefaultlib /out:hello.exe hello.obj kernel32.lib"
    };
    let mut cases: &[(&[u8], &[u8])] = &[
        (b"rt.exe", b"--pipe"),
        (compiler, b"--version"),
        (compiler, b"--print sysroot"),
        (compiler, compile),
        (br"rust\bin\rust-lld.exe", link),
        (b"hello.exe", b""),
    ];
    let cargo = br"rust\bin\cargo.exe".as_slice();
    let build = b"build --locked --offline --release --quiet".as_slice();
    let cargo_cases: &[(&[u8], &[u8])] = &[
        (b"rt.exe", b"--pipe"),
        (cargo, b"--version"),
        (cargo, build),
        (br"target\release\hello.exe", b""),
        (cargo, build),
    ];
    if cfg!(cargo_probe) {
        if let Err(code) = cargo_environment() {
            status(code);
            unsafe { ExitProcess(1) }
        }
        cases = cargo_cases;
    } else if !cfg!(compile_probe) {
        cases = &cases[..3];
    }
    for &(program, args) in cases {
        trace(args);
        let result = launch(program, args);
        status(result.err().unwrap_or(0));
        if result.is_err() {
            unsafe { ExitProcess(1) }
        }
    }
    unsafe { ExitProcess(0) }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(101) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(p: *mut c_void, x: i32, n: usize) -> *mut c_void {
    for i in 0..n {
        unsafe { p.cast::<u8>().add(i).write_volatile(x as u8) }
    }
    p
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(p: *mut c_void, s: *const c_void, n: usize) -> *mut c_void {
    for i in 0..n {
        unsafe {
            p.cast::<u8>()
                .add(i)
                .write_volatile(s.cast::<u8>().add(i).read_volatile())
        }
    }
    p
}
// The freestanding development agent has no CRT. Lexicographic ordering
// of the public addresses and nonces may lower to this compiler helper.
#[cfg(devlink_probe)]
#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    let (a, b) = (a.cast::<u8>(), b.cast::<u8>());
    for i in 0..n {
        // SAFETY: the C caller supplies two readable ranges of n bytes.
        let (x,y) = unsafe { (a.add(i).read_volatile(), b.add(i).read_volatile()) };
        if x != y { return i32::from(x) - i32::from(y); }
    }
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memmove(p: *mut c_void, s: *const c_void, n: usize) -> *mut c_void {
    if (p as usize) < s as usize {
        return unsafe { memcpy(p, s, n) };
    }
    for i in (0..n).rev() {
        unsafe {
            p.cast::<u8>()
                .add(i)
                .write_volatile(s.cast::<u8>().add(i).read_volatile())
        }
    }
    p
}
