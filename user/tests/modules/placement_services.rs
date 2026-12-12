//! Compare class metadata and deferred positioning. Pass k for guest input.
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
const BASIC: u32 = 0x14;
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let instance = GetModuleHandleW(null());
        let name = wide(b"Placement test\0");
        let class = WndClassW {
            class_name: name.as_ptr(),
            instance,
            procedure: Some(DefWindowProcW),
            background: 6usize as Handle,
            window_extra: 12,
            ..Default::default()
        };
        let atom = RegisterClassW(&class);
        require(atom != 0, 2);
        let mut result = WndClassW::default();
        let mut ex: WindowClass = core::mem::zeroed();
        ex.size = size_of::<WindowClass>() as u32;
        require(
            GetClassInfoW(instance, name.as_ptr(), &mut result) != 0
                && result.instance == instance
                && result.window_extra == 12
                && result.procedure.is_some(),
            3,
        );
        require(
            GetClassInfoExW(instance, atom as usize as _, &mut ex) != 0
                && ex.size == size_of::<WindowClass>() as u32
                && ex.window_extra == 12
                && ex.instance == instance,
            4,
        );
        require(
            GetClassInfoW(instance, wide(b"NoSuchClass.4271\0").as_ptr(), &mut result) == 0
                && GetLastError() == 1411,
            5,
        );
        let w = CreateWindowExW(
            0,
            name.as_ptr(),
            name.as_ptr(),
            0xcf0000,
            80,
            80,
            330,
            180,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!w.is_null(), 6);
        require(
            GetClassLongW(w, -32) == atom as u32 && GetClassLongW(w, -18) == 12,
            7,
        );
        SetLastError(0);
        require(
            SetClassLongW(w, -26, 8) == 0
                && GetLastError() == 0
                && GetClassLongW(w, -26) == 8
                && SetClassLongW(w, -26, 0) == 8,
            8,
        );
        require(BeginDeferWindowPos(-1).is_null() && GetLastError() == 87, 9);
        let empty = BeginDeferWindowPos(0);
        require(
            !empty.is_null()
                && EndDeferWindowPos(empty) != 0
                && EndDeferWindowPos(empty) == 0
                && GetLastError() == 1405,
            10,
        );
        let mut child = [null_mut(); 2];
        for (i, s) in [wide(b"First\0"), wide(b"Other\0")].iter().enumerate() {
            child[i] = CreateWindowExW(
                0,
                wide(b"Button\0").as_ptr(),
                s.as_ptr(),
                0x50000000,
                10,
                10 + i as i32 * 40,
                80,
                24,
                w,
                (i + 10) as Handle,
                instance,
                null(),
            );
            require(!child[i].is_null(), 11);
        }
        let [a, b] = child;
        let mut before = Rect::default();
        let mut r = Rect::default();
        require(GetWindowRect(a, &mut before) != 0, 12);
        let mut batch = BeginDeferWindowPos(1);
        batch = DeferWindowPos(batch, a, null_mut(), 20, 40, 112, 32, BASIC);
        require(!batch.is_null(), 13);
        batch = DeferWindowPos(batch, b, null_mut(), 160, 40, 112, 32, BASIC);
        require(
            !batch.is_null() && GetWindowRect(a, &mut r) != 0 && r == before,
            14,
        );
        require(EndDeferWindowPos(batch) != 0, 15);
        require(
            GetWindowRect(a, &mut r) != 0
                && r.left == before.left + 10
                && r.top == before.top + 30
                && r.right - r.left == 112
                && r.bottom - r.top == 32,
            16,
        );
        require(
            GetWindowRect(b, &mut before) != 0
                && before.top == r.top
                && before.left == r.left + 140,
            17,
        );
        require(
            SetWindowPos(w, null_mut(), 130, 100, 0, 0, BASIC | 1) != 0
                && GetWindowRect(w, &mut r) != 0
                && r.left == 130
                && r.top == 100
                && r.right - r.left == 330,
            18,
        );
        require(
            SetWindowPos(a, null_mut(), 0, 0, 118, 32, BASIC | 2) != 0
                && GetWindowRect(a, &mut r) != 0
                && r.right - r.left == 118,
            19,
        );
        let bad = BeginDeferWindowPos(1);
        require(
            DeferWindowPos(bad, null_mut(), null_mut(), 1, 1, 1, 1, BASIC).is_null()
                && GetLastError() == 1400,
            20,
        );
        let mut end = GetCommandLineW();
        while end.read_volatile() != 0 {
            end = end.add(1)
        }
        if *end.sub(1) == 107 {
            ShowWindow(w, 5);
            SetFocus(w);
            let mut msg = Message::new();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.message == 0x100 && msg.wparam == 75 {
                    break;
                }
                DispatchMessageW(&msg);
            }
        }
        require(DestroyWindow(w) != 0, 21);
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
