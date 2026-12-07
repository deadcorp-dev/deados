//! Targeted x64 unwinding using public metadata and real language handlers.
// RtlUnwindEx adapts the targeted-unwind flow from Wine signal_x86_64.c,
// commit 4e9b98f157d13c5a8c86a0eeaf239e1f25553018.
// Copyright 1999, 2005 Alexandre Julliard. Original LGPL-2.1-or-later;
// GPL-3.0-or-later election under section 3. See licenses/wine/NOTICE.md.
// DeadOS changes: bounded walk over the existing public PE unwind provider,
// direct language callbacks, checked stack bounds, explicit unsupported cases.
// RtlRestoreContext's validation and restore.S are existing DeadOS code.
use super::{RtlCaptureContext, RtlLookupFunctionEntry, RtlVirtualUnwind};
use core::{ffi::c_void, ptr};
use deados_bindings::{Context, DispatcherContext, ExceptionRecord, ExceptionRoutine};
fn fail(status: u32) -> ! {
    unsafe {
        crate::ntdll::NtTerminateProcess(usize::MAX, status as i32);
    }
    loop {
        core::hint::spin_loop();
    }
}
#[unsafe(naked)]
unsafe extern "system" fn restore(_: *mut Context) -> ! {
    core::arch::naked_asm!(include_str!("restore.S"));
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlRestoreContext(
    context: *mut Context,
    record: *mut ExceptionRecord,
) -> ! {
    unsafe {
        if context.is_null() || context as usize & 15 != 0 {
            fail(0xc000000d);
        }
        // Partial contexts, longjmp and C++ unwind consolidation are separate
        // contracts; do not silently restore an incomplete or special record.
        if (*context).flags != 0x10000b {
            fail(0xc00000bb);
        }
        let cs: u16;
        let ss: u16;
        core::arch::asm!("mov {0:x}, cs", out(reg) cs, options(nostack, nomem, preserves_flags));
        core::arch::asm!("mov {0:x}, ss", out(reg) ss, options(nostack, nomem, preserves_flags));
        if (*context).segments[0] != cs || (*context).segments[5] != ss {
            fail(0xc00000bb);
        }
        if !record.is_null() && matches!((*record).code, 0x80000026 | 0x80000029) {
            fail(0xc00000bb);
        }
        restore(context)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlUnwindEx(
    target_frame: *mut c_void,
    target_ip: *mut c_void,
    record: *mut ExceptionRecord,
    return_value: *mut c_void,
    context: *mut Context,
    history: *mut c_void,
) -> ! {
    unsafe {
        if context.is_null() || context as usize & 15 != 0 {
            fail(0xc000000d);
        }
        // The admitted profile supports targeted AMD64 unwinds. Wine's
        // TIB-linked builtin handlers and collided/exit unwinds are not used.
        if target_frame.is_null() {
            fail(0xc00000bb);
        }
        let target = target_frame as u64;
        let low: u64;
        let high: u64;
        core::arch::asm!("mov {}, gs:[0x10]", out(reg) low, options(nostack, readonly, preserves_flags));
        core::arch::asm!("mov {}, gs:[0x08]", out(reg) high, options(nostack, readonly, preserves_flags));
        RtlCaptureContext(context);
        let mut next = *context;
        let mut fallback: ExceptionRecord = core::mem::zeroed();
        fallback.code = 0xc0000027;
        fallback.address = (*context).rip as *mut c_void;
        let record = if record.is_null() { &raw mut fallback } else { record };
        let original_flags = (*record).flags;
        (*record).flags |= 2; // EXCEPTION_UNWINDING

        let mut dispatch = DispatcherContext {
            control_pc: 0,
            image_base: 0,
            function_entry: ptr::null_mut(),
            establisher_frame: next.gpr[4],
            target_ip: target_ip as u64,
            context_record: context,
            language_handler: None,
            handler_data: ptr::null_mut(),
            history_table: history,
            scope_index: 0,
            padding: 0,
        };
        for _ in 0..1024 {
            let stack = next.gpr[4];
            if stack < low || stack >= high || target < stack || target >= high {
                fail(0xc0000029);
            }
            dispatch.control_pc = next.rip;
            dispatch.function_entry = RtlLookupFunctionEntry(next.rip, &mut dispatch.image_base, history);
            dispatch.establisher_frame = stack;
            dispatch.handler_data = ptr::null_mut();
            dispatch.scope_index = 0;
            let handler = if dispatch.function_entry.is_null() {
                next.rip = (stack as *const u64).read_unaligned();
                next.gpr[4] = stack.checked_add(8).unwrap_or_else(|| fail(0xc0000028));
                ptr::null_mut()
            } else {
                RtlVirtualUnwind(
                    2,
                    dispatch.image_base,
                    dispatch.control_pc,
                    dispatch.function_entry,
                    &mut next,
                    &mut dispatch.handler_data,
                    &mut dispatch.establisher_frame,
                    ptr::null_mut(),
                )
            };
            let frame = dispatch.establisher_frame;
            if frame < low || frame >= high || frame > target {
                fail(0xc0000029);
            }
            if frame == target {
                (*record).flags |= 0x20;
            }
            dispatch.language_handler = if handler.is_null() {
                None
            } else {
                Some(core::mem::transmute::<*mut c_void, ExceptionRoutine>(handler))
            };
            if let Some(callback) = dispatch.language_handler {
                match callback(record, frame, context, &mut dispatch) {
                    1 => (*record).flags &= !0x40,
                    _ => fail(0xc0000026),
                }
            }
            if frame == target {
                (*record).flags = original_flags & !0x22;
                (*context).gpr[0] = return_value as u64;
                (*context).rip = target_ip as u64;
                RtlRestoreContext(context, record);
            }
            if next.gpr[4] <= stack {
                fail(0xc0000028);
            }
            *context = next;
        }
        fail(0xc0000028)
    }
}
