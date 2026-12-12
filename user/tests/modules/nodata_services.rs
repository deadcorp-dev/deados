//! Owner-drawn list without per-item storage. Pass + to display and close with K.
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

static mut MEASURED: u32 = 0;
static mut DRAWN: u32 = 0;
unsafe extern "system" fn proc(w: Handle, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match m {
            0x2c if wp == 42 => {
                let measure = &mut *(lp as *mut MeasureItem);
                require(measure.control_type == 2 && measure.control_id == 42, 11);
                measure.height = 24;
                MEASURED += 1;
                return 1;
            }
            0x2b if wp == 42 => {
                let item = &*(lp as *const DrawItem);
                require(
                    item.control_type == 2 && item.control_id == 42 && !item.dc.is_null(),
                    12,
                );
                if item.item_id < 3 {
                    DRAWN |= 1 << item.item_id;
                    require(item.rect.bottom - item.rect.top == 24, 13);
                    FillRect(
                        item.dc,
                        &item.rect,
                        GetSysColorBrush(if item.item_id == 1 { 13 } else { 5 }),
                    );
                }
                return 1;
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
        let name = wide(b"NoData\0");
        let mut class: WndClassW = core::mem::zeroed();
        class.instance = module;
        class.procedure = Some(proc);
        class.class_name = name.as_ptr();
        require(RegisterClassW(&class) != 0, 1);
        let w = CreateWindowExW(
            0,
            name.as_ptr(),
            wide(b"Owner draw\0").as_ptr(),
            0xca0000,
            40,
            58,
            224,
            164,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        require(!w.is_null(), 2);
        let list = CreateWindowExW(
            0,
            wide(b"ListBox\0").as_ptr(),
            null(),
            0x58806114,
            10,
            10,
            180,
            96,
            w,
            42 as Handle,
            module,
            null(),
        );
        require(!list.is_null(), 3);
        require(MEASURED == 1 && SendMessageW(list, 0x1a1, 0, 0) == 24, 4);
        require(
            SendMessageW(list, 0x1a7, 3, 0) == 0 && SendMessageW(list, 0x18b, 0, 0) == 3,
            5,
        );
        require(
            SendMessageW(list, 0x18f, 0, wide(b"x\0").as_ptr() as isize) == -1,
            6,
        );
        require(DRAWN == 0, 15);
        ShowWindow(w, 0);
        ShowWindow(w, 5);
        SendMessageW(list, 11, 1, 0);
        InvalidateRect(list, null(), 1);
        UpdateWindow(list);
        require(DRAWN == 7, 100 + DRAWN);
        let line = GetCommandLineW();
        if *line.add(lstrlenW(line) as usize - 1) == b'+' as u16 {
            let mut msg: Message = core::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.message == 0x100 && msg.wparam == 0x4b {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        require(SendMessageW(list, 0x18b, 0, 0) == 3, 8);
        require(
            SendMessageW(list, 0x1a7, 1, 0) == 0 && SendMessageW(list, 0x18b, 0, 0) == 1,
            14,
        );
        SendMessageW(list, 0x184, 0, 0);
        require(SendMessageW(list, 0x18b, 0, 0) == 0, 9);
        require(DestroyWindow(w) != 0 && IsWindow(list) == 0, 10);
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
