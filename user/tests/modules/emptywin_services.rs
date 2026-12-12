//! Bare overlapped frame and borderless child growing from and returning to zero size.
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

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let module = GetModuleHandleW(null());
        let name = wide(b"EmptyChild\0");
        let mut class: WndClassW = core::mem::zeroed();
        class.instance = module;
        class.procedure = Some(DefWindowProcW);
        class.class_name = name.as_ptr();
        require(RegisterClassW(&class) != 0, 1);
        let w = CreateWindowExW(
            0,
            name.as_ptr(),
            wide(b"Frame\0").as_ptr(),
            0,
            50,
            62,
            0,
            0,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        require(!w.is_null(), 2);
        require(GetWindowLongW(w, -16) & 0xc00000 == 0xc00000, 3);
        let mut r = Rect::default();
        require(
            GetWindowRect(w, &mut r) != 0
                && r.right - r.left == GetSystemMetrics(34)
                && r.bottom - r.top == GetSystemMetrics(35),
            4,
        );
        let child = CreateWindowExW(
            0,
            name.as_ptr(),
            null(),
            0x40000000,
            0,
            0,
            0,
            0,
            w,
            null_mut(),
            module,
            null(),
        );
        require(!child.is_null(), 5);
        require(GetClientRect(child, &mut r) != 0 && r == Rect::default(), 6);
        require(
            MoveWindow(child, 1, 1, 60, 24, 1) != 0
                && GetClientRect(child, &mut r) != 0
                && r.right == 60
                && r.bottom == 24,
            7,
        );
        let line = GetCommandLineW();
        if *line.add(lstrlenW(line) as usize - 1) == b'+' as u16 {
            ShowWindow(child, 5);
            ShowWindow(w, 5);
            let mut msg: Message = core::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.message == 0x100 && msg.wparam == 0x4b {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        require(
            MoveWindow(child, 0, 0, 0, 0, 1) != 0
                && GetClientRect(child, &mut r) != 0
                && r == Rect::default(),
            8,
        );
        require(DestroyWindow(w) != 0 && IsWindow(child) == 0, 9);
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
