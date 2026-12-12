//! Static and dynamic API set binding and release.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
type Handle = *mut c_void;
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(target_arch = "x86_64", link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn ExitProcess(status: u32) -> !;
    fn LoadLibraryA(name: *const u8) -> Handle;
    fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, symbol: *const u8) -> *const c_void;
    fn FreeLibrary(module: Handle) -> i32;
}

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

const fn wide<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut a = [0; N];
    let mut i = 0;
    while i < N {
        a[i] = s[i] as u16;
        i += 1;
    }
    a
}
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "api-ms-win-core-heap-l1-1-0",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(
    target_arch = "x86_64",
    link(name = "api-ms-win-core-heap-l1-1-0", kind = "raw-dylib")
)]
unsafe extern "system" {
    #[link_name = "GetProcessHeap"]
    fn contract_heap() -> Handle;
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let heap = contract_heap();
        require(!heap.is_null(), 1);
        let contract = wide(b"API-MS-Win-Core-Heap-L1-1-0.dll\0");
        for _ in 0..2 {
            let h = LoadLibraryA(c"api-ms-win-core-heap-l1-1-0.dll".as_ptr().cast());
            require(!h.is_null(), 2);
            let proc = GetProcAddress(h, c"GetProcessHeap".as_ptr().cast());
            require(!proc.is_null(), 3);
            let get: unsafe extern "system" fn() -> Handle = core::mem::transmute(proc);
            require(get() == heap, 4);
            let second = LoadLibraryExW(contract.as_ptr(), null_mut(), 0);
            require(
                second == h && FreeLibrary(second) != 0 && FreeLibrary(h) != 0,
                5,
            );
            require(
                !GetModuleHandleW(null()).is_null() && contract_heap() == heap,
                6,
            );
        }
        require(
            LoadLibraryA(c"api-ms-win-core-heap-l9-9-9.dll".as_ptr().cast()).is_null(),
            7,
        );
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
