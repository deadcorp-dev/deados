//! Authored public shared-data client for Windows and DeadOS.
//! WDK KUSER_SHARED_DATA / KSYSTEM_TIME declarations, not implementation code.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr};
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
const SHARED: usize = 0x7ffe0000;
#[repr(C)]
struct Version {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    text: [u16; 128],
}
#[repr(C, align(8))]
struct Startup {
    size: u32,
    rest: [u8; 100],
}
#[repr(C)]
struct Process {
    process: usize,
    thread: usize,
    pid: u32,
    tid: u32,
}
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlGetVersion(version: *mut Version) -> i32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetModuleFileNameW(module: usize, output: *mut u16, count: u32) -> u32;
    fn GetCommandLineW() -> *const u16;
    fn GetEnvironmentVariableW(name: *const u16, output: *mut u16, count: u32) -> u32;
    fn GetTickCount64() -> u64;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    fn GetSystemTimeAsFileTime(value: *mut u64);
    fn Sleep(milliseconds: u32);
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        creation: u32,
        attributes: u32,
        template: usize,
    ) -> usize;
    fn ReadFile(
        file: usize,
        buffer: *mut c_void,
        count: u32,
        read: *mut u32,
        overlap: *mut c_void,
    ) -> i32;
    fn GetLastError() -> u32;
    fn CloseHandle(handle: usize) -> i32;
    fn CreateProcessW(
        application: *const u16,
        command: *mut u16,
        ps: *const c_void,
        ts: *const c_void,
        inherit: i32,
        flags: u32,
        environment: *const c_void,
        directory: *const u16,
        startup: *const Startup,
        process: *mut Process,
    ) -> i32;
    fn WaitForSingleObject(handle: usize, milliseconds: u32) -> u32;
    fn GetExitCodeProcess(handle: usize, code: *mut u32) -> i32;
}
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn word(at: usize) -> u32 {
    unsafe { ((SHARED + at) as *const u32).read_volatile() }
}
unsafe fn quad(at: usize) -> u64 {
    unsafe { ((SHARED + at) as *const u64).read_volatile() }
}
unsafe fn clock(at: usize) -> u64 {
    loop {
        let high = unsafe { word(at + 4) };
        let low = unsafe { word(at) };
        if high == unsafe { word(at + 8) } {
            return (u64::from(high) << 32) | u64::from(low);
        }
    }
}
fn wide(text: &str) -> [u16; 512] {
    let mut out = [0; 512];
    for (at, value) in out.iter_mut().zip(text.encode_utf16()) {
        *at = value;
    }
    out
}
unsafe fn facts() {
    unsafe {
        let full_pages = quad(0x310);
        require(
            full_pages > 0 && word(0x2e8) == full_pages.min(u64::from(u32::MAX)) as u32,
            2419,
        );
        let mut version: Version = core::mem::zeroed();
        version.size = core::mem::size_of::<Version>() as u32;
        require(RtlGetVersion(&mut version) == 0, 2400);
        require(
            word(0x26c) == version.major
                && word(0x270) == version.minor
                && (word(0x260) & 0x0fffffff) == version.build,
            2401,
        );
        let mut frequency = 0i64;
        require(
            QueryPerformanceFrequency(&mut frequency) != 0
                && frequency > 0
                && quad(0x300) == frequency as u64,
            2402,
        );
        let mut root = [0u16; 512];
        let key = wide("SystemRoot");
        let count = GetEnvironmentVariableW(key.as_ptr(), root.as_mut_ptr(), 512) as usize;
        require(count > 0 && count < 260, 2403);
        for (i, expected) in root.iter().enumerate().take(count + 1) {
            let actual = ((SHARED + 0x30 + i * 2) as *const u16).read_volatile();
            require(actual == *expected, 2404);
        }
        require(
            word(0x264) != 0 && ((SHARED + 0x268) as *const u8).read_volatile() != 0,
            2405,
        );
        let before = GetTickCount64();
        let tick = ((clock(0x320) as u128 * u128::from(word(4))) >> 24) as u64;
        let after = GetTickCount64();
        require(tick + 100 >= before && tick <= after + 100, 2406);
        let mut wall = 0u64;
        GetSystemTimeAsFileTime(&mut wall);
        let shared_wall = clock(0x14);
        require(shared_wall.abs_diff(wall) < 10_000_000, 2407);
        let interrupt = clock(8);
        Sleep(40);
        require(
            clock(8) > interrupt && clock(0x14) > shared_wall && GetTickCount64() >= before + 20,
            2408,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        facts();
        let command = GetCommandLineW();
        let mut command_length = 0;
        for i in 0..1024 {
            let value = command.add(i).read();
            if value == 0 {
                break;
            }
            command_length += 1;
        }
        let child = command_length >= 7
            && (0..7)
                .all(|i| command.add(command_length - 7 + i).read() == u16::from(b"--child"[i]));
        if child {
            ExitProcess(0);
        }
        let mut image = [0u16; 512];
        let length = GetModuleFileNameW(0, image.as_mut_ptr(), 512) as usize;
        require(length > 0 && length < 480, 2409);
        let file = CreateFileW(image.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0);
        require(file != usize::MAX, 2410);
        let mut read = 0;
        require(
            ReadFile(
                file,
                (SHARED + 0x800) as *mut c_void,
                4,
                &mut read,
                ptr::null_mut(),
            ) == 0
                && GetLastError() == 998,
            2411,
        );
        require(CloseHandle(file) != 0, 2412);
        // Two independently admitted roots are retired; the parent's view must
        // remain live and continue advancing after each child has exited.
        for _ in 0..2 {
            let mut args = [0u16; 512];
            args[0] = 34;
            args[1..length + 1].copy_from_slice(&image[..length]);
            args[length + 1] = 34;
            for (at, value) in args[length + 2..].iter_mut().zip(" --child".encode_utf16()) {
                *at = value;
            }
            let mut startup: Startup = core::mem::zeroed();
            startup.size = 104;
            let mut process: Process = core::mem::zeroed();
            require(
                CreateProcessW(
                    image.as_ptr(),
                    args.as_mut_ptr(),
                    ptr::null(),
                    ptr::null(),
                    0,
                    0,
                    ptr::null(),
                    ptr::null(),
                    &startup,
                    &mut process,
                ) != 0,
                2413,
            );
            require(WaitForSingleObject(process.process, 10000) == 0, 2414);
            let mut code = 0;
            require(
                GetExitCodeProcess(process.process, &mut code) != 0 && code == 0,
                2415,
            );
            require(
                CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
                2416,
            );
            facts();
        }
        ExitProcess(0);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe {
            dst.cast::<u8>().add(i).write_volatile(value as u8);
        }
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe {
            dst.cast::<u8>()
                .add(i)
                .write_volatile(src.cast::<u8>().add(i).read_volatile());
        }
    }
    dst
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(2417) }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __CxxFrameHandler3(_: usize, _: usize, _: usize, _: usize) -> ! {
    unsafe { ExitProcess(2418) }
}
