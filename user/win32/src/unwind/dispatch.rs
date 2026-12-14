//! Targeted x64 unwinding using public metadata and real language handlers.
// RtlUnwindEx adapts the targeted-unwind flow from Wine signal_x86_64.c,
// commit 4e9b98f157d13c5a8c86a0eeaf239e1f25553018.
// Copyright 1999, 2005 Alexandre Julliard. Original LGPL-2.1-or-later;
// GPL-3.0-or-later election under section 3. See licenses/wine/NOTICE.md.
// DeadOS changes: bounded walk over the existing public PE unwind provider,
// direct language callbacks, checked stack bounds, explicit unsupported cases.
// RtlRestoreContext's STATUS_LONGJUMP and STATUS_UNWIND_CONSOLIDATE handling
// and consolidate.S adapt RtlRestoreContext and call_consolidate_callback from
// the same file; consolidate.S uses SEH unwind codes only, without Wine's CFI.
// RtlRestoreContext's validation and restore.S are existing DeadOS code.
use super::{RtlCaptureContext, RtlLookupFunctionEntry, RtlVirtualUnwind};
use core::{ffi::c_void, ptr};
use deados_bindings::{Context, DispatcherContext, ExceptionRecord, ExceptionRoutine, JumpBuffer};
const STATUS_LONGJUMP: u32 = 0x8000_0026;
const STATUS_UNWIND_CONSOLIDATE: u32 = 0x8000_0029;
core::arch::global_asm!(
    include_str!("consolidate.S"),
    rip = const core::mem::offset_of!(Context, rip),
    gpr = const core::mem::offset_of!(Context, gpr),
    xmm = const core::mem::offset_of!(Context, float) + 160 + 6 * 16,
);
unsafe extern "system" {
    fn deados_consolidate(
        context: *mut Context,
        callback: unsafe extern "system" fn(*mut ExceptionRecord) -> u64,
        record: *mut ExceptionRecord,
    ) -> u64;
}
/// Load the nonvolatile state that setjmp saved, as the target of longjmp.
unsafe fn jump(context: &mut Context, buffer: *const JumpBuffer) {
    let buffer = unsafe { buffer.read_unaligned() };
    for (register, value) in [
        (3, buffer.rbx),
        (4, buffer.rsp),
        (5, buffer.rbp),
        (6, buffer.rsi),
        (7, buffer.rdi),
        (12, buffer.r12),
        (13, buffer.r13),
        (14, buffer.r14),
        (15, buffer.r15),
    ] {
        context.gpr[register] = value;
    }
    context.rip = buffer.rip;
    context.mxcsr = buffer.mxcsr;
    context.float[24..28].copy_from_slice(&buffer.mxcsr.to_le_bytes());
    context.float[0..2].copy_from_slice(&buffer.fpcsr.to_le_bytes());
    for (index, value) in buffer.xmm.iter().enumerate() {
        let at = 160 + (6 + index) * 16;
        context.float[at..at + 16].copy_from_slice(value);
    }
}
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
        // Partial contexts are a separate contract; do not silently restore an
        // incomplete record.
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
        if !record.is_null() && (*record).count >= 1 {
            match (*record).code {
                // longjmp: ExceptionInformation[0] is the setjmp jump buffer.
                STATUS_LONGJUMP => jump(&mut *context, (*record).information[0] as *const JumpBuffer),
                // C++ catch blocks: ExceptionInformation[0] is a callback that
                // runs on the current stack and returns the continuation address.
                STATUS_UNWIND_CONSOLIDATE => {
                    let callback = core::mem::transmute::<
                        usize,
                        unsafe extern "system" fn(*mut ExceptionRecord) -> u64,
                    >((*record).information[0]);
                    (*context).rip = deados_consolidate(context, callback, record);
                }
                _ => {}
            }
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
                // A consolidation callback supplies the continuation instead.
                if (*record).code != STATUS_UNWIND_CONSOLIDATE {
                    (*context).rip = target_ip as u64;
                }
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
