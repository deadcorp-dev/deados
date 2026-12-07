//! CRT-owned application/error/math policy with real observable consumers.
use core::{
    arch::asm,
    ptr,
    sync::atomic::{AtomicI32, AtomicUsize, Ordering},
};
use deados_bindings::*;
static APP_TYPE: AtomicI32 = AtomicI32::new(0);
static ERROR_MODE: AtomicI32 = AtomicI32::new(0);
static MATH_HANDLER: AtomicUsize = AtomicUsize::new(0);
static TERMINATE_HANDLER: AtomicUsize = AtomicUsize::new(0);
#[repr(C)]
pub struct MathException {
    pub kind: i32,
    pub name: *const u8,
    pub arg1: f64,
    pub arg2: f64,
    pub result: f64,
}
pub type MathHandler = unsafe extern "C" fn(*mut MathException) -> i32;
pub type TerminateHandler = unsafe extern "C" fn();
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn __set_app_type(kind: i32) {
    APP_TYPE.store(kind, Ordering::Release);
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn _set_error_mode(mode: i32) -> i32 {
    match mode {
        0..=2 => ERROR_MODE.swap(mode, Ordering::AcqRel),
        3 => ERROR_MODE.load(Ordering::Acquire),
        _ => {
            unsafe { crate::_errno().write(22) };
            -1
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn __setusermatherr(callback: Option<MathHandler>) {
    MATH_HANDLER.store(callback.map_or(0, |f| f as usize), Ordering::Release);
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn sqrt(value: f64) -> f64 {
    let mut result = value;
    unsafe {
        asm!("sqrtsd xmm0,xmm0",inlateout("xmm0")result,options(nostack,nomem));
    }
    if value < 0.0 {
        let mut exception = MathException {
            kind: 1,
            name: c"sqrt".as_ptr().cast(),
            arg1: value,
            arg2: 0.0,
            result,
        };
        let callback = MATH_HANDLER.load(Ordering::Acquire);
        let handled = if callback == 0 {
            0
        } else {
            let callback: MathHandler = unsafe { core::mem::transmute(callback) };
            unsafe { callback(&mut exception) }
        };
        if handled == 0 {
            unsafe { crate::_errno().write(33) };
        }
        result = exception.result;
    }
    result
}
unsafe fn emit(number: i32) {
    // Numeric diagnostics are authored text; UI and IO remain with their DLLs.
    let mut message = [0u8; 96];
    let prefix = b"C runtime error R";
    message[..prefix.len()].copy_from_slice(prefix);
    let mut used = prefix.len();
    let mut digits = [0u8; 10];
    let mut count = 0;
    let mut value = 6000u32.saturating_add(number.max(0) as u32);
    loop {
        digits[count] = 48 + (value % 10) as u8;
        count += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    for digit in digits[..count].iter().rev() {
        message[used] = *digit;
        used += 1;
    }
    let suffix = b": the application cannot continue.\r\n";
    message[used..used + suffix.len()].copy_from_slice(suffix);
    used += suffix.len();
    let mode = ERROR_MODE.load(Ordering::Acquire);
    // Native legacy msvcrt chooses the default sink from the PE subsystem,
    // independently of the obsolete __set_app_type startup-state setter.
    let gui = mode == 2 || mode == 0 && unsafe { image_is_gui() };
    unsafe {
        if gui {
            let name = [117, 115, 101, 114, 51, 50, 46, 100, 108, 108, 0];
            let module = LoadLibraryExW(name.as_ptr(), ptr::null_mut(), 0);
            if !module.is_null() {
                let address = GetProcAddress(module, c"MessageBoxW".as_ptr().cast());
                if !address.is_null() {
                    let show: unsafe extern "system" fn(
                        Handle,
                        *const u16,
                        *const u16,
                        u32,
                    ) -> i32 = core::mem::transmute(address);
                    let mut wide = [0u16; 97];
                    for (out, byte) in wide.iter_mut().zip(message[..used].iter()) {
                        *out = u16::from(*byte);
                    }
                    let title = [
                        67, 32, 82, 117, 110, 116, 105, 109, 101, 32, 69, 114, 114, 111, 114, 0,
                    ];
                    show(ptr::null_mut(), wide.as_ptr(), title.as_ptr(), 0x10);
                }
                FreeLibrary(module);
            }
        } else {
            let stderr = GetStdHandle((-12i32) as u32);
            let mut written = 0;
            if !stderr.is_null() && stderr as usize != usize::MAX {
                WriteFile(
                    stderr,
                    message.as_ptr().cast(),
                    used as u32,
                    &mut written,
                    ptr::null_mut(),
                );
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn _amsg_exit(number: i32) -> ! {
    unsafe {
        emit(number);
        crate::_exit(255)
    }
}
#[cfg_attr(
    feature = "exports",
    unsafe(export_name = "?set_terminate@@YAP6AXXZP6AXXZ@Z")
)]
pub unsafe extern "C" fn set_terminate(
    callback: Option<TerminateHandler>,
) -> Option<TerminateHandler> {
    let previous = TERMINATE_HANDLER.swap(callback.map_or(0, |f| f as usize), Ordering::AcqRel);
    if previous == 0 {
        None
    } else {
        Some(unsafe { core::mem::transmute::<usize, TerminateHandler>(previous) })
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn abort() -> ! {
    unsafe {
        crate::signals::abort_signal();
        emit(10);
        crate::_exit(3)
    }
}
unsafe fn image_is_gui() -> bool {
    unsafe {
        let image = GetModuleHandleW(ptr::null()).cast::<u8>();
        if image.is_null() || image.cast::<u16>().read_unaligned() != 0x5a4d {
            return false;
        }
        let nt = image.add(0x3c).cast::<u32>().read_unaligned() as usize;
        if nt > 0x100000 || image.add(nt).cast::<u32>().read_unaligned() != 0x4550 {
            return false;
        }
        image.add(nt + 24 + 68).cast::<u16>().read_unaligned() == 2
    }
}
#[cfg_attr(feature = "exports", unsafe(export_name = "?terminate@@YAXXZ"))]
pub unsafe extern "C" fn terminate() -> ! {
    let handler = TERMINATE_HANDLER.load(Ordering::Acquire);
    if handler != 0 {
        let callback: TerminateHandler = unsafe { core::mem::transmute(handler) };
        unsafe { callback() };
    }
    unsafe { abort() }
}
