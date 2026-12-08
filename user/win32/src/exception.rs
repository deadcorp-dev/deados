//! Process error modes and top-level exception filters over genuine shared UI.
//! General CPU-fault dispatch and debugger attachment are separate, unsupported
//! facilities. These public helpers act on the caller's supplied exception.
use core::{
    arch::asm,
    sync::atomic::{AtomicUsize, Ordering},
};
use deados_bindings::{ExceptionFilter, ExceptionPointers};
static FILTER: AtomicUsize = AtomicUsize::new(0);
fn mode(operation: u64, value: u64) -> u64 {
    let result: u64;
    unsafe {
        asm!("syscall",inlateout("rax")deados_abi::ERROR_MODE_SERVICE=>result,in("r10")operation,in("rdx")value,
        lateout("rcx")_,lateout("r11")_,options(nostack));
    }
    result
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetErrorMode() -> u32 {
    mode(0, 0) as u32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetErrorMode(value: u32) -> u32 {
    if value & !0x8007 != 0 {
        unsafe { crate::SetLastError(87) };
        return unsafe { GetErrorMode() };
    }
    // The documented flag is architecture-dependent; this x64 profile ignores
    // SEM_NOALIGNMENTFAULTEXCEPT. It does not promise to repair alignment faults.
    mode(1, u64::from(value & !4)) as u32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThreadErrorMode() -> u32 {
    unsafe { crate::ntdll::invoke(deados_abi::THREAD_SERVICE, 3, 0, 0, 0, 0, 0) as u32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadErrorMode(value: u32, old: *mut u32) -> i32 {
    let status = unsafe {
        crate::ntdll::invoke(
            deados_abi::THREAD_SERVICE,
            4,
            u64::from(value),
            old as u64,
            0,
            0,
            0,
        )
    };
    if status < 0 {
        unsafe {
            crate::SetLastError(crate::files::status_error(status));
        }
        0
    } else {
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetUnhandledExceptionFilter(
    filter: Option<ExceptionFilter>,
) -> Option<ExceptionFilter> {
    let previous = FILTER.swap(
        filter.map_or(0, |callback| callback as usize),
        Ordering::AcqRel,
    );
    if previous == 0 {
        None
    } else {
        Some(unsafe { core::mem::transmute::<usize, ExceptionFilter>(previous) })
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnhandledExceptionFilter(exception: *mut ExceptionPointers) -> i32 {
    unsafe {
        if exception.is_null() || (*exception).record.is_null() || (*exception).context.is_null() {
            crate::SetLastError(87);
            return 0;
        }
        let peb: u64;
        asm!("mov {},gs:[0x60]",out(reg)peb,options(nostack,readonly,preserves_flags));
        if ((peb + 2) as *const u8).read() != 0 {
            return 0;
        }
        let callback = FILTER.load(Ordering::Acquire);
        if callback != 0 {
            let callback: ExceptionFilter = core::mem::transmute(callback);
            match callback(exception) {
                -1 => return -1,
                1 => return 1,
                0 => {}
                _ => {
                    crate::ntdll::NtTerminateProcess(usize::MAX, 0xc0000026u32 as i32);
                    loop {
                        core::hint::spin_loop();
                    }
                }
            }
        }
        if (GetErrorMode() | GetThreadErrorMode()) & 2 == 0 {
            let mut text = crate::text::Text::<160>::new();
            text.push("An unhandled exception (0x");
            let digits = b"0123456789ABCDEF";
            let code = (*(*exception).record).code;
            for shift in (0..8).rev() {
                let digit = usize::from(((code >> (shift * 4)) & 15) as u8);
                text.push(core::str::from_utf8(&digits[digit..digit + 1]).unwrap());
            }
            text.push(") occurred in this application.");
            let mut message = [0u16; 161];
            let units = text.as_units();
            message[..units.len()].copy_from_slice(units);
            let caption = crate::text::wide::<18>("Application Error\0");
            crate::MessageBoxW(0, message.as_ptr(), caption.as_ptr(), 0x10);
        }
        1
    }
}
