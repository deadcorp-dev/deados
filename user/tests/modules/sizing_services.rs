//! Minimum tracking dimensions during creation. Pass + to display and close with K.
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

static mut PHASE: u32 = 0;
static mut CUSTOM: bool = false;
static mut MINIMUM: Point = Point { x: 0, y: 0 };
unsafe extern "system" fn proc(w: Handle, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match m {
            WM_GETMINMAXINFO => {
                let limits = &mut *(lp as *mut MinMaxInfo);
                if PHASE == 0 {
                    PHASE = 1;
                    MINIMUM = limits.minimum_track_size;
                }
                if CUSTOM {
                    limits.minimum_track_size = Point { x: 246, y: 104 };
                }
                return 0;
            }
            0x81 => {
                if PHASE == 1 {
                    PHASE = 2;
                }
            }
            1 => {
                if PHASE == 2 {
                    PHASE = 3;
                }
            }
            _ => {}
        }
        DefWindowProcW(w, m, wp, lp)
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let module = GetModuleHandleW(null());
        let name = wide(b"InitialSize\0");
        let mut class: WndClassW = core::mem::zeroed();
        class.instance = module;
        class.procedure = Some(proc);
        class.class_name = name.as_ptr();
        class.style = 8;
        require(RegisterClassW(&class) != 0, 1);
        for custom in [false, true] {
            CUSTOM = custom;
            PHASE = 0;
            let w = CreateWindowExW(
                16,
                name.as_ptr(),
                wide(b"Initial window size\0").as_ptr(),
                0xca0000,
                40,
                58,
                0,
                0,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            require(!w.is_null(), 2);
            let mut r = Rect::default();
            require(GetWindowRect(w, &mut r) != 0, 3);
            require(PHASE == 3, 4);
            require(
                MINIMUM.x == GetSystemMetrics(34) && MINIMUM.y == GetSystemMetrics(35),
                5,
            );
            let expected = if custom {
                (246, 104)
            } else {
                (MINIMUM.x, MINIMUM.y)
            };
            let actual = (r.right - r.left, r.bottom - r.top);
            require(actual == expected, 6);
            require(IsWindowVisible(w) == 0, 7);
            let line = GetCommandLineW();
            if custom && *line.add(lstrlenW(line) as usize - 1) == b'+' as u16 {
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
            require(DestroyWindow(w) != 0 && IsWindow(w) == 0, 8);
        }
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
