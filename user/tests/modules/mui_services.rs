//! Original PE clients: redirected MUI resources, data-only mappings/lifetime.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr};
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetModuleFileNameW(module: usize, buffer: *mut u16, size: u32) -> u32;
    fn LoadLibraryExW(path: *const u16, file: usize, flags: u32) -> usize;
    fn FreeLibrary(module: usize) -> i32;
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
    fn FindResourceExW(module: usize, kind: *const u16, name: *const u16, language: u16) -> usize;
    fn LoadResource(module: usize, resource: usize) -> usize;
    fn SizeofResource(module: usize, resource: usize) -> u32;
    fn LockResource(resource: usize) -> *const c_void;
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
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
    fn CloseHandle(file: usize) -> i32;
    fn VirtualAlloc(address: *mut c_void, bytes: usize, kind: u32, protection: u32) -> *mut c_void;
    fn VirtualFree(address: *mut c_void, bytes: usize, kind: u32) -> i32;
}
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadStringW(module: usize, id: u32, buffer: *mut u16, size: i32) -> i32;
}
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn wide(text: &str) -> [u16; 512] {
    let mut result = [0u16; 512];
    for (out, unit) in result.iter_mut().zip(text.encode_utf16()) {
        *out = unit;
    }
    result
}
unsafe fn path(name: &str) -> [u16; 512] {
    unsafe {
        let mut result = [0u16; 512];
        let count = GetModuleFileNameW(0, result.as_mut_ptr(), 512) as usize;
        require(count > 0 && count < 400, 2300);
        let split = match result[..count].iter().rposition(|v| *v == 92) {
            Some(at) => at + 1,
            None => ExitProcess(2301),
        };
        result[split..].fill(0);
        for (out, unit) in result[split..].iter_mut().zip(name.encode_utf16()) {
            *out = unit;
        }
        result
    }
}
unsafe fn string(module: usize) {
    unsafe {
        let mut text = [0xccccu16; 64];
        require(
            LoadStringW(module, 7, text.as_mut_ptr(), 64) == 18
                && text[..19]
                    .iter()
                    .copied()
                    .eq("Satellite contract\0".encode_utf16()),
            2302,
        );
        let mut pointer = ptr::null::<u16>();
        require(
            LoadStringW(module, 17, (&raw mut pointer).cast(), 0) == 22 && !pointer.is_null(),
            2303,
        );
        require(
            core::slice::from_raw_parts(pointer, 22)
                .iter()
                .copied()
                .eq("Second satellite block".encode_utf16()),
            2304,
        );
        let resource = FindResourceExW(module, 6usize as *const u16, 1usize as *const u16, 0);
        require(
            resource != 0 && SizeofResource(module, resource) == 68,
            2305,
        );
        let data = LoadResource(module, resource);
        require(data != 0 && LockResource(data) as usize == data, 2306);
        let expected = path("en-US\\mui-main.dll.mui");
        let file = CreateFileW(expected.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0);
        require(file != usize::MAX, 2307);
        let mut read = 0;
        require(
            ReadFile(
                file,
                pointer.cast_mut().cast(),
                2,
                &mut read,
                ptr::null_mut(),
            ) == 0
                && GetLastError() == 998,
            2308,
        );
        require(CloseHandle(file) != 0, 2309);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        let memory = VirtualAlloc(ptr::null_mut(), 4097, 0x3000, 4).cast::<u8>();
        require(
            !memory.is_null() && memory.read() == 0 && memory.add(4096).read() == 0,
            2332,
        );
        memory.add(4096).write_volatile(0x5a);
        SetLastError(0);
        require(
            VirtualFree(memory.cast(), 4096, 0x8000) == 0
                && GetLastError() == 87
                && memory.add(4096).read_volatile() == 0x5a,
            2333,
        );
        require(VirtualFree(memory.cast(), 0, 0x8000) != 0, 2334);
        let main = path("mui-main.dll");
        let satellite = path("en-US\\mui-main.dll.mui");
        let leaf = wide("mui-main.dll");
        let mut short = [0xccccu16; 3];
        SetLastError(0);
        require(
            GetModuleFileNameW(0, short.as_mut_ptr(), 2) == 2
                && short[1] == 0
                && short[2] == 0xcccc
                && GetLastError() == 122,
            2310,
        );
        for _ in 0..3 {
            let module = LoadLibraryExW(main.as_ptr(), 0, 0);
            if module == 0 {
                ExitProcess(0x10000 | GetLastError());
            }
            require(module & 3 == 0, 2311);
            let mut actual = [0u16; 512];
            let length = GetModuleFileNameW(module, actual.as_mut_ptr(), 512) as usize;
            require(
                length > 0 && actual[..length + 1] == main[..length + 1],
                2312,
            );
            string(module);
            require(
                FindResourceExW(module, 6usize as *const u16, 1usize as *const u16, 0x409) != 0,
                2313,
            );
            SetLastError(0);
            require(
                FindResourceExW(module, 6usize as *const u16, 1usize as *const u16, 0x40c) == 0
                    && GetLastError() == 15100,
                2314,
            );
            require(
                FreeLibrary(module) != 0 && GetModuleHandleW(leaf.as_ptr()) == 0,
                2315,
            );
        }
        for flags in [0x40, 0x60] {
            let a = LoadLibraryExW(satellite.as_ptr(), 0, flags);
            let b = LoadLibraryExW(satellite.as_ptr(), 0, flags);
            require(
                a != 0 && b != 0 && a != b && a & 3 == if flags == 0x40 { 1 } else { 2 },
                2316,
            );
            string(a);
            require(FreeLibrary(a) != 0, 2317);
            string(b);
            let mut actual = [0u16; 32];
            SetLastError(0);
            require(
                GetModuleFileNameW(b, actual.as_mut_ptr(), 32) == 0 && GetLastError() == 126,
                2318,
            );
            require(FreeLibrary(b) != 0, 2319);
        }
        // This DLL's real entry fails initialization; resource loading must never
        // call it or initialize its import dependencies.
        let fail = path("init_fail.dll");
        let data = LoadLibraryExW(fail.as_ptr(), 0, 0x60);
        require(data != 0 && data & 3 == 2, 2320);
        require(
            GetProcAddress(data, b"Anything\0".as_ptr()) == 0
                && GetModuleHandleW(wide("init_back.dll").as_ptr()) == 0
                && GetModuleHandleW(wide("init_fail.dll").as_ptr()) == 0,
            2321,
        );
        require(FreeLibrary(data) != 0, 2322);
        // A resource DLL without fixups may move; the explicit STRIPPED flag
        // instead requires its preferred base. Keep that base occupied.
        let held = VirtualAlloc(0x180000000usize as *mut c_void, 65536, 0x2000, 4);
        if held.is_null() {
            require(GetLastError() == 487, 2329);
        }
        SetLastError(0);
        require(
            LoadLibraryExW(path("mui-fixed.dll").as_ptr(), 0, 0) == 0 && GetLastError() == 487,
            2330,
        );
        if !held.is_null() {
            require(VirtualFree(held, 0, 0x8000) != 0, 2331);
        }
        for (name, valid) in [
            ("mui-bad.dll", false),
            ("mui-service.dll", true),
            ("mui-missing.dll", false),
        ] {
            let module = LoadLibraryExW(path(name).as_ptr(), 0, 0);
            require(module != 0, 2323);
            let mut text = [0u16; 64];
            SetLastError(0);
            let n = LoadStringW(module, 7, text.as_mut_ptr(), 64);
            require(
                if valid {
                    n == 18
                } else {
                    n == 0 && GetLastError() == 15100
                },
                2324,
            );
            if !valid {
                SetLastError(0);
                require(
                    LoadStringW(module, 7, text.as_mut_ptr(), 64) == 0 && GetLastError() == 15105,
                    2325,
                );
            }
            require(FreeLibrary(module) != 0, 2326);
        }
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe { dst.cast::<u8>().add(i).write_volatile(value as u8) }
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe {
            dst.cast::<u8>()
                .add(i)
                .write_volatile(src.cast::<u8>().add(i).read_volatile())
        }
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, count: usize) -> i32 {
    for i in 0..count {
        let x = unsafe { a.cast::<u8>().add(i).read_volatile() };
        let y = unsafe { b.cast::<u8>().add(i).read_volatile() };
        if x != y {
            return i32::from(x) - i32::from(y);
        }
    }
    0
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(2327) }
}
// Some prebuilt Rust core code carries this compiler personality even in an
// abort-only fixture. C++ unwinding is not admitted; reaching it fails this
// authored test rather than claiming to handle an exception.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __CxxFrameHandler3(_: usize, _: usize, _: usize, _: usize) -> ! {
    unsafe { ExitProcess(2328) }
}
