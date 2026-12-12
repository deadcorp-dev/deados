//! USER dialog, formatter and accelerator comparison. Pass k for guest keyboard input.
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
static mut INITIAL: isize = 0;
static mut COMMAND: usize = 0;

unsafe extern "system" fn dialog(w: Handle, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if m == 0x110 {
            INITIAL = lp;
            if lp == 789 {
                EndDialog(w, 654);
            }
            return 1;
        }
        if m == 0x111 {
            COMMAND = wp;
            return 1;
        }
        0
    }
}
unsafe extern "system" fn callback(_: Handle, m: u32, wp: usize, lp: isize) -> isize {
    if m == 0x8040 {
        return (wp as isize).wrapping_add(lp);
    }
    0
}
unsafe fn format_test() {
    unsafe {
        let mut out = [0xaaaa; 100];
        let expected = wide(b"Ab cd -0012 00FE 4294967295 % 4567891111\0");
        let n = wsprintfW(
            out.as_mut_ptr(),
            wide(b"%s %S %05d %04X %u %% %I64d\0").as_ptr(),
            wide(b"Ab\0").as_ptr(),
            b"cd\0".as_ptr(),
            -12i32,
            254u32,
            u32::MAX,
            4567891111i64,
        );
        require(
            n == expected.len() as i32 - 1
                && out[..expected.len()] == expected
                && out[expected.len()] == 0xaaaa,
            10,
        );
        let n = wsprintfW(
            out.as_mut_ptr(),
            wide(b"%5.3s/%-4d/%c/%#x\0").as_ptr(),
            wide(b"ABCDE\0").as_ptr(),
            4i32,
            65u32,
            31u32,
        );
        let expected = wide(b"  ABC/4   /A/0x1f\0");
        require(
            n == expected.len() as i32 - 1 && out[..expected.len()] == expected,
            11,
        );
    }
}
unsafe fn verify(w: Handle, instance: Handle, interactive: bool) {
    unsafe {
        require(!w.is_null() && INITIAL == 123, 20);
        #[cfg(target_arch = "x86")]
        let proc = GetWindowLongW(w, 4) as usize;
        #[cfg(target_arch = "x86_64")]
        let proc = GetWindowLongPtrW(w, 8) as usize;
        require(proc == dialog as *const () as usize, 21);
        let first = GetDlgItem(w, 101);
        let second = GetDlgItem(w, 102);
        require(!first.is_null() && !second.is_null(), 22);
        require(
            GetNextDlgTabItem(w, first, 0) == second && GetNextDlgTabItem(w, first, 1) == second,
            23,
        );
        EnableWindow(second, 0);
        require(GetNextDlgTabItem(w, first, 0) == first, 24);
        EnableWindow(second, 1);
        let mut r = Rect {
            left: 0,
            top: 0,
            right: 180,
            bottom: 78,
        };
        let mut client = Rect::default();
        require(
            MapDialogRect(w, &mut r) != 0 && GetClientRect(w, &mut client) != 0 && client == r,
            25,
        );
        let title = wide(b"deadOS.dialog-probe.912\0");
        require(
            FindWindowW(null(), title.as_ptr()) == w
                && FindWindowExW(
                    w,
                    null_mut(),
                    wide(b"button\0").as_ptr(),
                    wide(b"SECOND\0").as_ptr(),
                ) == second,
            26,
        );
        require(
            FindWindowExW(w, first, wide(b"Button\0").as_ptr(), null()) == second
                && FindWindowExW(w, second, null(), null()).is_null(),
            27,
        );
        require(
            CallWindowProcA(Some(callback), w, 0x8040, 99, -31) == 68,
            28,
        );
        let mut bytes = [0xaa; 10];
        require(
            DefWindowProcA(w, 12, 0, b"Caf\xe9\0".as_ptr() as isize) != 0
                && DefWindowProcA(w, 13, 5, bytes.as_mut_ptr() as isize) == 4
                && &bytes[..6] == b"Caf\xe9\0\xaa",
            29,
        );
        SetWindowTextW(w, wide(b"Keyboard shortcuts\0").as_ptr());
        let keys = LoadAcceleratorsW(instance, 92usize as _);
        let named = LoadAcceleratorsA(instance, b"extra\0".as_ptr());
        require(
            !keys.is_null()
                && !named.is_null()
                && LoadAcceleratorsW(instance, 254usize as _).is_null(),
            30,
        );
        let mut msg = Message::new();
        msg.window = w;
        msg.message = 0x100;
        msg.wparam = 0x74;
        require(
            TranslateAcceleratorW(w, keys, &mut msg) == 0 && COMMAND == 0,
            31,
        );
        require(
            TranslateAcceleratorW(w, named, &mut msg) != 0 && COMMAND == 0x10000 | 73,
            32,
        );
        msg.wparam = 0x73;
        require(
            TranslateAcceleratorW(w, keys, &mut msg) != 0 && COMMAND == 0x10000 | 72,
            33,
        );
        if interactive {
            COMMAND = 0;
            ShowWindow(w, 5);
            SetFocus(first);
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if TranslateAcceleratorW(w, keys, &mut msg) != 0 && COMMAND == 0x10000 | 72 {
                    break;
                }
                if IsDialogMessageW(w, &mut msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            let body = wide(b"Shortcut received\0");
            let title = wide(b"Keyboard shortcuts\0");
            let params = MsgBoxParamsW {
                size: size_of::<MsgBoxParamsW>() as u32,
                owner: w,
                instance,
                text: body.as_ptr(),
                caption: title.as_ptr(),
                ..Default::default()
            };
            require(MessageBoxIndirectW(&params) == 1, 34);
        }
        require(DestroyWindow(w) != 0 && IsWindow(first) == 0, 35);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        format_test();
        let mut work = Rect::default();
        require(
            SystemParametersInfoW(0x30, 0, (&raw mut work).cast(), 0) != 0
                && work.bottom > work.top
                && work.right > work.left,
            12,
        );
        let instance = GetModuleHandleW(null());
        let mut end = GetCommandLineW();
        while end.read_volatile() != 0 {
            end = end.add(1)
        }
        let interactive = *end.sub(1) == 107;
        require(
            DialogBoxParamA(instance, 91usize as _, null_mut(), Some(dialog), 789) == 654,
            13,
        );
        for _ in 0..10 {
            let w = CreateDialogParamA(instance, 91usize as _, null_mut(), Some(dialog), 456);
            require(!w.is_null() && INITIAL == 456 && DestroyWindow(w) != 0, 14);
        }
        require(
            CreateDialogParamW(instance, 234usize as _, null_mut(), Some(dialog), 0).is_null(),
            15,
        );
        let w = CreateDialogParamW(instance, 91usize as _, null_mut(), Some(dialog), 123);
        verify(w, instance, interactive);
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
