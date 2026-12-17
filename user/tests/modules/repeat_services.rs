//! Repeating a geometry-only request must not issue another change or size callback.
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

#[repr(C)]
struct Position {
    window: Handle,
    after: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: u32,
}

static mut NOTICES: u32 = 0;
static mut VISIBILITY: u32 = 0;
unsafe extern "system" fn client(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == 0x47 && lp != 0 {
        unsafe {
            let p = &*(lp as *const Position);
            if p.flags & 0xc0 != 0 {
                let mut r = Rect::default();
                require(p.window == w && GetWindowRect(w, &mut r) != 0, 10);
                require(
                    (p.x, p.y, p.width, p.height) == (r.left, r.top, r.right - r.left, r.bottom - r.top),
                    11,
                );
                let flag = if IsWindowVisible(w) != 0 { 0x40 } else { 0x80 };
                require(p.flags & 0xc3 == flag | 3, 12);
                VISIBILITY = VISIBILITY * 256 + flag;
            }
        }
    }
    if matches!(msg, 0x47 | 3 | 5) {
        unsafe {
            NOTICES |= match msg {
                0x47 => 1,
                3 => 2,
                _ => 4,
            }
        }
    }
    if msg == 0x83 && wp != 0 {
        return 0xf0;
    }
    unsafe { DefWindowProcW(w, msg, wp, lp) }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let module = GetModuleHandleW(null());
        let name = wide(b"RepeatMove\0");
        let mut class: WndClassW = core::mem::zeroed();
        class.instance = module;
        class.procedure = Some(client);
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
        let batch = DeferWindowPos(
            BeginDeferWindowPos(1),
            w,
            (-2isize) as _,
            40,
            48,
            240,
            128,
            16,
        );
        require(
            !batch.is_null()
                && EndDeferWindowPos(batch) != 0
                && GetWindowRect(w, &mut r) != 0
                && r.right - r.left == 240
                && r.bottom - r.top == 128,
            4,
        );
        require(
            GetClientRect(w, &mut r) != 0 && r.right == 240 && r.bottom == 128,
            5,
        );
        require(
            SetWindowPos(w, null_mut(), 40, 48, 252, 131, 0x114) != 0
                && GetClientRect(w, &mut r) != 0
                && r.right == 252
                && r.bottom == 131,
            6,
        );
        NOTICES = 0;
        require(SetWindowPos(w, null_mut(), 40, 48, 252, 131, 0x14) != 0, 9);
        require(NOTICES == 0, 7);
        // Visibility changes are synchronous even with unchanged geometry.
        // A repeated call must not announce a second transition.
        for mode in [4, 1, 5] {
            VISIBILITY = 0;
            require(ShowWindow(w, mode) == 0 && VISIBILITY == 0x40, 13);
            require(ShowWindow(w, mode) != 0 && VISIBILITY == 0x40, 14);
            require(ShowWindow(w, 0) != 0 && VISIBILITY == 0x4080, 15);
            require(ShowWindow(w, 0) == 0 && VISIBILITY == 0x4080, 16);
        }
        let line = GetCommandLineW();
        if *line.add(lstrlenW(line) as usize - 1) == b'+' as u16 {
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
        require(DestroyWindow(w) != 0, 8);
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
