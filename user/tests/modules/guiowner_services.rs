//! Create and pump a window on a worker, retire it, then create one on the original thread.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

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

static NAME: [u16; 10] = wide(b"WorkerWnd\0");
static mut LAST: Handle = null_mut();
unsafe extern "system" fn worker(_: *mut c_void) -> u32 {
    unsafe {
        let w = CreateWindowExW(
            0,
            NAME.as_ptr(),
            wide(b"Worker\0").as_ptr(),
            0xca0000,
            80,
            62,
            220,
            125,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if w.is_null() {
            return 2;
        }
        LAST = w;
        let mut pid = 0;
        require(
            GetWindowThreadProcessId(w, &mut pid) == GetCurrentThreadId()
                && pid == GetCurrentProcessId(),
            3,
        );
        require(PostMessageW(w, 0x8001, 9, 0) != 0, 4);
        let mut msg: Message = core::mem::zeroed();
        require(
            GetMessageW(&mut msg, w, 0x8001, 0x8001) == 1 && msg.wparam == 9,
            5,
        );
        let line = GetCommandLineW();
        if *line.add(lstrlenW(line) as usize - 1) == b'+' as u16 {
            ShowWindow(w, 5);
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.message == 0x100 && msg.wparam == 0x4b {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        0
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let module = GetModuleHandleW(null());
        let mut class: WndClassW = core::mem::zeroed();
        class.instance = module;
        class.procedure = Some(DefWindowProcW);
        class.class_name = NAME.as_ptr();
        require(RegisterClassW(&class) != 0, 1);
        let thread = CreateThread(null(), 0, Some(worker), null_mut(), 0, null_mut());
        require(
            !thread.is_null() && WaitForSingleObject(thread, 20000) == 0,
            6,
        );
        let mut code = 0;
        require(
            GetExitCodeThread(thread, &mut code) != 0 && CloseHandle(thread) != 0,
            7,
        );
        require(code == 0, code);
        require(IsWindow(LAST) == 0, 8);
        let other = CreateWindowExW(
            0,
            NAME.as_ptr(),
            null(),
            0xca0000,
            80,
            62,
            220,
            125,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        require(
            !other.is_null() && GetWindowThreadProcessId(other, null_mut()) == GetCurrentThreadId(),
            9,
        );
        require(DestroyWindow(other) != 0, 10);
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
