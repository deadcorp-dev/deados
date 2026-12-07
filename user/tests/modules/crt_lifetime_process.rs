//! Dynamic CRT lifecycle and Win32 environment snapshot contract, no CRT imports.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr, slice};
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetCommandLineW() -> *const u16;
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn FreeLibrary(module: usize) -> i32;
    fn GetProcAddress(module: usize, name: *const u8) -> *const c_void;
    fn GetEnvironmentStringsW() -> *mut u16;
    fn FreeEnvironmentStringsW(block: *mut u16) -> i32;
    fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, output: *mut u16, count: u32) -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn WriteFile(
        file: *mut c_void,
        data: *const c_void,
        bytes: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn FlushFileBuffers(file: *mut c_void) -> i32;
    fn CloseHandle(file: *mut c_void) -> i32;
}
type AtExit = unsafe extern "C" fn(Option<unsafe extern "C" fn()>) -> i32;
type Args =
    unsafe extern "C" fn(*mut i32, *mut *mut *mut u16, *mut *mut *mut u16, i32, *const i32) -> i32;
static mut CALLBACKS: u64 = 0;
unsafe extern "C" fn callback() {
    unsafe {
        CALLBACKS += 1;
    }
}
fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut result = [0; N];
    for (out, byte) in result.iter_mut().zip(text.bytes()) {
        *out = byte as u16;
    }
    result
}
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe {
            ExitProcess(code);
        }
    }
}
unsafe fn units<'a>(s: *const u16) -> &'a [u16] {
    unsafe {
        require(!s.is_null(), 1670);
        let mut n = 0;
        while *s.add(n) != 0 {
            n += 1;
            require(n <= 32766, 1671);
        }
        slice::from_raw_parts(s, n)
    }
}
unsafe fn sample(block: *const u16) -> bool {
    let key = wide::<15>("DEADOS_SAMPLE=");
    let mut p = block;
    unsafe {
        while *p != 0 {
            let row = units(p);
            if row.starts_with(&key[..14]) {
                return row[14..].iter().copied().eq("original".encode_utf16());
            }
            p = p.add(row.len() + 1);
        }
    }
    false
}
unsafe fn symbol<T: Copy>(module: usize, name: &core::ffi::CStr) -> T {
    let value = unsafe { GetProcAddress(module, name.as_ptr().cast()) };
    unsafe {
        require(!value.is_null(), 1672);
        core::mem::transmute_copy(&value)
    }
}
unsafe fn memory_contracts(module: usize) {
    unsafe {
        type Copy = unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> *mut c_void;
        type Fill = unsafe extern "C" fn(*mut c_void, i32, usize) -> *mut c_void;
        type Compare = unsafe extern "C" fn(*const c_void, *const c_void, usize) -> i32;
        type Length = unsafe extern "C" fn(*const c_void) -> usize;
        let move_bytes: Copy = symbol(module, c"memmove");
        let copy_bytes: Copy = symbol(module, c"memcpy");
        let fill: Fill = symbol(module, c"memset");
        let compare: Compare = symbol(module, c"memcmp");
        let mut bytes = [0u8, 1, 2, 3, 4, 5, 6, 7];
        let address = bytes.as_mut_ptr();
        require(
            move_bytes(address.add(2).cast(), address.cast(), 6) == address.add(2).cast()
                && bytes == [0, 1, 0, 1, 2, 3, 4, 5],
            1691,
        );
        require(
            move_bytes(address.cast(), address.add(2).cast(), 6) == address.cast()
                && bytes == [0, 1, 2, 3, 4, 5, 4, 5],
            1692,
        );
        let source = [9u8, 10, 11, 12];
        require(
            copy_bytes(address.cast(), source.as_ptr().cast(), 4) == address.cast(),
            1693,
        );
        require(
            compare(address.cast(), source.as_ptr().cast(), 4) == 0,
            1694,
        );
        require(
            fill(address.add(1).cast(), 0x1ab, 2) == address.add(1).cast()
                && bytes[..4] == [9, 0xab, 0xab, 12],
            1695,
        );
        require(
            compare(address.cast(), source.as_ptr().cast(), 4) > 0
                && compare(source.as_ptr().cast(), address.cast(), 4) < 0,
            1696,
        );
        let narrow: Length = symbol(module, c"strlen");
        let wide: Length = symbol(module, c"wcslen");
        let text = [0x80u8, 65, 66, 0];
        let unicode = [0xd83du16, 0xde00, 65, 0];
        require(
            narrow(text.as_ptr().cast()) == 3 && wide(unicode.as_ptr().cast()) == 3,
            1697,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        let name = wide::<11>("msvcrt.dll");
        require(GetModuleHandleW(name.as_ptr()) == 0, 1673);
        let key = wide::<14>("DEADOS_SAMPLE");
        let original = wide::<9>("original");
        let changed = wide::<8>("changed");
        require(
            SetEnvironmentVariableW(key.as_ptr(), original.as_ptr()) != 0,
            1674,
        );
        let first = GetEnvironmentStringsW();
        require(!first.is_null() && sample(first), 1675);
        require(
            SetEnvironmentVariableW(key.as_ptr(), changed.as_ptr()) != 0,
            1676,
        );
        let second = GetEnvironmentStringsW();
        require(
            !second.is_null() && first != second && sample(first) && !sample(second),
            1677,
        );
        require(
            FreeEnvironmentStringsW(first) != 0 && FreeEnvironmentStringsW(second) != 0,
            1678,
        );
        for i in 0..2u64 {
            let module = LoadLibraryExW(name.as_ptr(), 0, 0x800);
            require(module != 0, 1679);
            memory_contracts(module);
            let errno: unsafe extern "C" fn() -> *mut i32 = symbol(module, c"_errno");
            require(errno().read() == 0, 1698);
            errno().write(123);
            let fmode: *mut i32 = symbol(module, c"_fmode");
            require(fmode.read() == 0, 1680);
            fmode.write(0x8000);
            let command: *mut *mut u16 = symbol(module, c"_wcmdln");
            require(units(command.read()) == units(GetCommandLineW()), 1681);
            let register: AtExit = symbol(module, c"atexit");
            require(register(Some(callback)) == 0, 1682);
            let args: Args = symbol(module, c"__wgetmainargs");
            let mut argc = 0;
            let mut argv = ptr::null_mut();
            let mut env = ptr::null_mut();
            require(
                args(&mut argc, &mut argv, &mut env, 0, &0) == 0
                    && argc > 0
                    && !env.is_null()
                    && !argv.is_null(),
                1683,
            );
            let again = LoadLibraryExW(name.as_ptr(), 0, 0x800);
            require(
                again == module
                    && FreeLibrary(again) != 0
                    && CALLBACKS == i
                    && fmode.read() == 0x8000,
                1684,
            );
            require(FreeLibrary(module) != 0 && CALLBACKS == i + 1, 1685);
            require(GetModuleHandleW(name.as_ptr()) == 0, 1686);
        }
        let variable = wide::<22>("DEADOS_LIFETIME_TRACE");
        let mut path = [0u16; 260];
        let n = GetEnvironmentVariableW(variable.as_ptr(), path.as_mut_ptr(), 260);
        require(n > 0 && n < 260, 1687);
        let file = CreateFileW(
            path.as_ptr(),
            0x40000000,
            7,
            ptr::null(),
            2,
            0x80,
            ptr::null_mut(),
        );
        require(file as usize != usize::MAX, 1688);
        let values = [0x4c494645u64, CALLBACKS, 2, 2];
        let mut written = 0;
        require(
            WriteFile(
                file,
                values.as_ptr().cast(),
                32,
                &mut written,
                ptr::null_mut(),
            ) != 0
                && written == 32
                && FlushFileBuffers(file) != 0
                && CloseHandle(file) != 0,
            1689,
        );
        ExitProcess(0);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, n: usize) -> *mut c_void {
    for i in 0..n {
        unsafe {
            dst.cast::<u8>().add(i).write_volatile(value as u8);
        }
    }
    dst
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(1690) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    for i in 0..n {
        unsafe {
            let a = a.cast::<u8>().add(i).read_volatile();
            let b = b.cast::<u8>().add(i).read_volatile();
            if a != b {
                return i32::from(a) - i32::from(b);
            }
        }
    }
    0
}
