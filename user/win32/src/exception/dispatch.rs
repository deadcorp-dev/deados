//! First-chance user dispatch and continuation through the NTDLL transport.
use super::UnhandledExceptionFilter;
use crate::ntdll::{NtContinue, NtRaiseException};
use core::{arch::naked_asm, ptr};
use deados_bindings::{Context, ExceptionPointers, ExceptionRecord};

fn terminate(status: u32) -> ! {
    unsafe { crate::ntdll::NtTerminateProcess(usize::MAX, status as i32) };
    loop {
        core::hint::spin_loop();
    }
}

fn syscall_failed(status: i32) -> ! {
    // Both services transfer control on success.
    terminate(if status < 0 {
        status as u32
    } else {
        0xc000_0001
    })
}

#[cfg(target_arch = "x86")]
#[unsafe(naked)]
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlCaptureContext(_: *mut Context) {
    naked_asm!(include_str!("capture32.S"));
}

#[cfg(target_arch = "x86")]
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlRestoreContext(
    context: *mut Context,
    record: *mut ExceptionRecord,
) -> ! {
    // Nonlocal jump and unwind consolidation require additional record data.
    if !record.is_null() && matches!(unsafe { (*record).code }, 0x8000_0026 | 0x8000_0029) {
        terminate(0xc000_00bb);
    }
    syscall_failed(unsafe { NtContinue(context, 0) });
}

#[unsafe(naked)]
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RaiseException(_: u32, _: u32, _: u32, _: *const usize) {
    // Capture the caller's continuation before a Rust prologue changes its
    // nonvolatile registers. The context remains live until the kernel copies it.
    #[cfg(target_arch = "x86")]
    naked_asm!(
        "lea esp, [esp - {size}]",
        "push esp",
        "call {capture}",
        "lea edx, [esp + {size}]",
        "mov eax, [edx]",
        "mov [esp + {ip}], eax",
        "lea eax, [edx + 20]", // Return address and four stdcall arguments.
        "mov [esp + {sp}], eax",
        "push esp",
        "push [edx + 16]",
        "push [edx + 12]",
        "push [edx + 8]",
        "push [edx + 4]",
        "call {raise}",
        size = const core::mem::size_of::<Context>(),
        ip = const core::mem::offset_of!(Context, eip),
        sp = const core::mem::offset_of!(Context, esp),
        capture = sym RtlCaptureContext,
        raise = sym raise,
    );
    #[cfg(target_arch = "x86_64")]
    naked_asm!(
        "mov [rsp + 8], rcx",
        "mov [rsp + 16], rdx",
        "mov [rsp + 24], r8",
        "mov [rsp + 32], r9",
        "lea rsp, [rsp - {frame}]",
        "lea rcx, [rsp + 48]",
        "call {capture}",
        "lea rax, [rsp + {frame}]",
        "lea r10, [rsp + 48]",
        "mov r11, [rax]",
        "mov [r10 + {ip}], r11",
        "lea r11, [rax + 8]",
        "mov [r10 + {sp}], r11",
        "mov [rsp + 32], r10",
        "mov rcx, [rax + 8]",
        "mov rdx, [rax + 16]",
        "mov r8, [rax + 24]",
        "mov r9, [rax + 32]",
        "call {raise}",
        frame = const core::mem::size_of::<Context>() + 48 + 8,
        ip = const core::mem::offset_of!(Context, rip),
        sp = const core::mem::offset_of!(Context, gpr) + 4 * 8,
        capture = sym crate::RtlCaptureContext,
        raise = sym raise,
    );
}

unsafe extern "system" fn raise(
    code: u32,
    flags: u32,
    count: u32,
    arguments: *const usize,
    context: *mut Context,
) -> ! {
    #[cfg(target_arch = "x86")]
    let address = unsafe { (*context).eip } as usize;
    #[cfg(target_arch = "x86_64")]
    let address = unsafe { (*context).rip } as usize;
    let mut record = ExceptionRecord {
        code,
        flags: flags & 1,
        next: ptr::null_mut(),
        address: address as *mut _,
        count: 0,
        information: [0; 15],
    };
    if !arguments.is_null() {
        record.count = count.min(record.information.len() as u32);
        for index in 0..record.count as usize {
            record.information[index] = unsafe { arguments.add(index).read() };
        }
    }
    syscall_failed(unsafe { NtRaiseException(&mut record, context, 1) });
}

/// Private entry from the kernel. No return address is supplied.
#[unsafe(naked)]
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn KiUserExceptionDispatcher() -> ! {
    #[cfg(target_arch = "x86")]
    naked_asm!("call {dispatch}", dispatch = sym dispatch);
    // The unwind codes adapt Wine's KiUserExceptionDispatcher
    // (dlls/ntdll/signal_x86_64.c, commit 4e9b98f157d13c5a8c86a0eeaf239e1f25553018,
    // Copyright 1999, 2005 Alexandre Julliard; LGPL-2.1-or-later, GPL-3.0-or-later
    // election, see licenses/wine/NOTICE.md). DeadOS also restores XMM6-15.
    // A handler's targeted unwind passes this frame: nonvolatile registers come
    // from the CONTEXT and Rip/Rsp from the kernel's machine frame, so the walk
    // resumes at the interrupted frame. The CONTEXT home slots are the callee's
    // shadow space, and int3 keeps the return address inside this function.
    #[cfg(target_arch = "x86_64")]
    naked_asm!(
        ".seh_proc {this}",
        ".seh_pushframe",
        ".seh_stackalloc {machine}",
        ".seh_savereg rbx, {gpr} + 3 * 8",
        ".seh_savereg rbp, {gpr} + 5 * 8",
        ".seh_savereg rsi, {gpr} + 6 * 8",
        ".seh_savereg rdi, {gpr} + 7 * 8",
        ".seh_savereg r12, {gpr} + 12 * 8",
        ".seh_savereg r13, {gpr} + 13 * 8",
        ".seh_savereg r14, {gpr} + 14 * 8",
        ".seh_savereg r15, {gpr} + 15 * 8",
        ".seh_savexmm xmm6, {xmm}",
        ".seh_savexmm xmm7, {xmm} + 16",
        ".seh_savexmm xmm8, {xmm} + 32",
        ".seh_savexmm xmm9, {xmm} + 48",
        ".seh_savexmm xmm10, {xmm} + 64",
        ".seh_savexmm xmm11, {xmm} + 80",
        ".seh_savexmm xmm12, {xmm} + 96",
        ".seh_savexmm xmm13, {xmm} + 112",
        ".seh_savexmm xmm14, {xmm} + 128",
        ".seh_savexmm xmm15, {xmm} + 144",
        ".seh_endprologue",
        "lea rcx, [rsp + {record}]",
        "mov rdx, rsp",
        "call {dispatch}",
        "int3",
        ".seh_endproc",
        this = sym KiUserExceptionDispatcher,
        machine = const deados_abi::NATIVE_EXCEPTION_MACHINE_FRAME_OFFSET,
        gpr = const core::mem::offset_of!(Context, gpr),
        xmm = const core::mem::offset_of!(Context, float) + 160 + 6 * 16,
        record = const deados_abi::NATIVE_EXCEPTION_RECORD_OFFSET,
        dispatch = sym dispatch,
    );
}

unsafe extern "system" fn dispatch(record: *mut ExceptionRecord, context: *mut Context) -> ! {
    let low = crate::arch::teb_word(crate::arch::offsets::TEB_STACK_LIMIT);
    let high = crate::arch::teb_word(crate::arch::offsets::TEB_STACK_BASE);
    let mut pointers = ExceptionPointers { record, context };
    let handled = unsafe { super::vectored::dispatch(&mut pointers) || search(record, context, low, high) };
    if handled || unsafe { UnhandledExceptionFilter(&mut pointers) } == -1 {
        if unsafe { (*record).flags } & 1 != 0 {
            terminate(0xc000_0025); // STATUS_NONCONTINUABLE_EXCEPTION
        }
        syscall_failed(unsafe { NtContinue(context, 0) });
    }
    syscall_failed(unsafe { NtRaiseException(record, context, 0) });
}

fn valid_frame(address: usize, bytes: usize, low: usize, high: usize) -> bool {
    address >= low && address.checked_add(bytes).is_some_and(|end| end <= high)
}

fn disposition(value: i32) -> bool {
    match value {
        0 => true,                   // ExceptionContinueExecution
        1 => false,                  // ExceptionContinueSearch
        _ => terminate(0xc000_0026), // STATUS_INVALID_DISPOSITION
    }
}

#[cfg(target_arch = "x86")]
unsafe fn search(
    record: *mut ExceptionRecord,
    context: *mut Context,
    low: usize,
    high: usize,
) -> bool {
    use deados_bindings::ExceptionRegistration;
    let mut low = low;
    let mut frame = crate::arch::teb_word(0);
    while frame != usize::MAX {
        let bytes = core::mem::size_of::<ExceptionRegistration>();
        if frame & 3 != 0 || !valid_frame(frame, bytes, low, high) {
            unsafe { (*record).flags |= 8 }; // EXCEPTION_STACK_INVALID
            break;
        }
        let registration = frame as *mut ExceptionRegistration;
        let mut dispatcher_frame = ptr::null_mut::<ExceptionRegistration>();
        let handler = unsafe { (*registration).handler };
        if disposition(unsafe {
            call_handler(
                handler,
                record,
                registration,
                context,
                &mut dispatcher_frame,
            )
        }) {
            return true;
        }
        low = frame + bytes;
        frame = unsafe { (*registration).next } as usize;
    }
    false
}

/// The published callback uses NTAPI. x86 compiler-generated frame handlers
/// also use cdecl, so restore our stack independently of argument cleanup.
#[cfg(target_arch = "x86")]
#[unsafe(naked)]
unsafe extern "C" fn call_handler(
    _: usize,
    _: *mut ExceptionRecord,
    _: *mut deados_bindings::ExceptionRegistration,
    _: *mut Context,
    _: *mut *mut deados_bindings::ExceptionRegistration,
) -> i32 {
    naked_asm!(
        "push ebp",
        "mov ebp, esp",
        "push [ebp + 24]",
        "push [ebp + 20]",
        "push [ebp + 16]",
        "push [ebp + 12]",
        "call [ebp + 8]",
        "leave",
        "ret",
    );
}

#[cfg(target_arch = "x86_64")]
unsafe fn search(
    record: *mut ExceptionRecord,
    context: *mut Context,
    low: usize,
    high: usize,
) -> bool {
    use deados_bindings::{DispatcherContext, ExceptionRoutine};
    let mut walk = unsafe { *context };
    while walk.rip != 0 {
        let sp = walk.gpr[4] as usize;
        if !valid_frame(sp, 8, low, high) {
            break;
        }
        let control_pc = walk.rip;
        let mut image_base = 0;
        let function =
            unsafe { crate::RtlLookupFunctionEntry(control_pc, &mut image_base, ptr::null_mut()) };
        if function.is_null() {
            walk.rip = unsafe { (sp as *const u64).read_unaligned() };
            walk.gpr[4] += 8;
            continue;
        }
        let mut handler_data = ptr::null_mut();
        let mut frame = 0;
        let handler = unsafe {
            crate::RtlVirtualUnwind(
                1,
                image_base,
                control_pc,
                function,
                &mut walk,
                &mut handler_data,
                &mut frame,
                ptr::null_mut(),
            )
        };
        if !valid_frame(frame as usize, 8, low, high) || walk.gpr[4] <= sp as u64 {
            break;
        }
        if !handler.is_null() {
            let handler = unsafe {
                core::mem::transmute::<*mut core::ffi::c_void, ExceptionRoutine>(handler)
            };
            let mut dispatch = DispatcherContext {
                control_pc,
                image_base,
                function_entry: function,
                establisher_frame: frame,
                target_ip: 0,
                context_record: &mut walk,
                language_handler: Some(handler),
                handler_data,
                history_table: ptr::null_mut(),
                scope_index: 0,
                padding: 0,
            };
            if disposition(unsafe { handler(record, frame, context, &mut dispatch) }) {
                return true;
            }
        }
    }
    false
}

/// The AMD64 provider already owns targeted table-based unwinding.
#[cfg(target_arch = "x86_64")]
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlUnwind(
    target: *mut core::ffi::c_void,
    ip: *mut core::ffi::c_void,
    record: *mut ExceptionRecord,
    value: *mut core::ffi::c_void,
) -> ! {
    let mut context: Context = unsafe { core::mem::zeroed() };
    unsafe { crate::RtlUnwindEx(target, ip, record, value, &mut context, ptr::null_mut()) }
}

/// On I386 build 26100 resumes at the call's return address, even with a
/// distinct TargetIp. Capture it before constructing a Rust stack frame.
#[cfg(target_arch = "x86")]
#[unsafe(naked)]
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlUnwind(
    _: *mut core::ffi::c_void,
    _: *mut core::ffi::c_void,
    _: *mut ExceptionRecord,
    _: *mut core::ffi::c_void,
) {
    naked_asm!(
        "lea esp, [esp - {size}]",
        "push esp",
        "call {capture}",
        "lea edx, [esp + {size}]",
        "mov eax, [edx]",
        "mov [esp + {ip}], eax",
        "lea eax, [edx + 20]", // Return address and four stdcall arguments.
        "mov [esp + {sp}], eax",
        "push esp",
        "push [edx + 16]",
        "push [edx + 12]",
        "push [edx + 8]",
        "push [edx + 4]",
        "call {unwind32}",
        size = const core::mem::size_of::<Context>(),
        ip = const core::mem::offset_of!(Context, eip),
        sp = const core::mem::offset_of!(Context, esp),
        capture = sym RtlCaptureContext,
        unwind32 = sym unwind32,
    );
}

#[cfg(target_arch = "x86")]
unsafe extern "system" fn unwind32(
    target: usize,
    _ip: usize,
    record: *mut ExceptionRecord,
    value: usize,
    context: *mut Context,
) -> ! {
    use deados_bindings::ExceptionRegistration;
    let mut fallback: ExceptionRecord = unsafe { core::mem::zeroed() };
    fallback.code = 0xc0000027;
    fallback.address = unsafe { (*context).eip } as *mut _;
    let record = if record.is_null() {
        &raw mut fallback
    } else {
        record
    };
    unsafe {
        (*record).flags |= if target == 0 { 6 } else { 2 };
    }
    let mut low = crate::arch::teb_word(crate::arch::offsets::TEB_STACK_LIMIT);
    let high = crate::arch::teb_word(crate::arch::offsets::TEB_STACK_BASE);
    let mut frame = crate::arch::teb_word(0);
    let bytes = size_of::<ExceptionRegistration>();
    while frame != usize::MAX {
        if frame & 3 != 0 || !valid_frame(frame, bytes, low, high) {
            terminate(0xc0000028);
        }
        if frame == target {
            unsafe {
                (*context).eax = value as u32;
            }
            syscall_failed(unsafe { NtContinue(context, 0) });
        }
        if target != 0 && frame > target {
            terminate(0xc0000029);
        }
        let registration = frame as *mut ExceptionRegistration;
        let mut dispatcher = ptr::null_mut();
        let handler = unsafe { (*registration).handler };
        if unsafe { call_handler(handler, record, registration, context, &mut dispatcher) } != 1 {
            // Collided unwinds require a nested dispatcher.
            terminate(0xc0000026);
        }
        low = frame + bytes;
        frame = unsafe { (*registration).next } as usize;
        crate::arch::set_teb_u32(0, frame as u32);
    }
    if target != 0 {
        terminate(0xc0000029);
    }
    syscall_failed(unsafe { NtRaiseException(record, context, 0) })
}

// No debugger or WER handoff. Fail-fast skips all user exception filters.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RaiseFailFastException(
    record: *const ExceptionRecord,
    _context: *const Context,
    _flags: u32,
) -> ! {
    let code = if record.is_null() {
        0xc0000602
    } else {
        unsafe { (*record).code }
    };
    terminate(code)
}
