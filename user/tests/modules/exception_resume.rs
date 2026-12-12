//! Run the same PE on Windows and DeadOS. Exit zero means both CPU faults and
//! a software exception reached the handler and resumed with the right state.
#![no_std]
#![no_main]

#[cfg(target_arch = "x86")]
use core::ffi::c_void;
use core::{
    arch::naked_asm,
    mem::MaybeUninit,
    sync::atomic::{AtomicU32, Ordering},
};
use deados_bindings::{
    Context, ExceptionRecord, ExitProcess, GetCommandLineW, NtContinue, RaiseException,
    RtlCaptureContext, SetErrorMode,
};
#[cfg(target_arch = "x86_64")]
use deados_bindings::{DispatcherContext, ExceptionPointers, SetUnhandledExceptionFilter};

static STEP: AtomicU32 = AtomicU32::new(0);

#[cfg(target_arch = "x86")]
#[unsafe(naked)]
unsafe extern "C" fn write_fault() -> u32 {
    naked_asm!("mov eax, 16", "mov [eax], eax", "ret");
}

#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(
    ".text",
    ".global write_fault",
    ".seh_proc write_fault",
    "write_fault:",
    "sub rsp, 40",
    ".seh_stackalloc 40",
    ".seh_handler {handler}, @except",
    ".seh_endprologue",
    "mov eax, 16",
    "mov [rax], eax",
    "add rsp, 40",
    "ret",
    ".seh_endproc",
    handler = sym table_handler,
);

#[cfg(target_arch = "x86_64")]
unsafe extern "C" {
    fn write_fault() -> u32;
}

#[unsafe(naked)]
unsafe extern "C" fn invalid_opcode() -> u32 {
    naked_asm!("ud2", "ret");
}

unsafe fn handle(record: *mut ExceptionRecord, context: *mut Context) {
    let record = unsafe { &*record };
    let step = STEP.fetch_add(1, Ordering::Relaxed);
    match (step, record.code) {
        (0, 0xc000_0005) if record.count == 2 && record.information[..2] == [1, 16] => {}
        (1, 0xc000_001d) if record.count == 0 => {}
        (2, 0x4123_4567) => {
            if record.flags & 1 != 0
                || record.count != 2
                || record.information[..2] != [0x1234, 0x5678]
            {
                unsafe { ExitProcess(24) };
            }
            return;
        }
        _ => unsafe { ExitProcess(10 + step) },
    }
    unsafe {
        #[cfg(target_arch = "x86")]
        {
            (*context).eax = 42 + step;
            (*context).eip += 2;
        }
        #[cfg(target_arch = "x86_64")]
        {
            (*context).gpr[0] = u64::from(42 + step);
            (*context).rip += 2;
        }
    }
}

#[cfg(target_arch = "x86_64")]
unsafe extern "system" fn table_handler(
    record: *mut ExceptionRecord,
    frame: u64,
    context: *mut Context,
    dispatch: *mut DispatcherContext,
) -> i32 {
    unsafe {
        if (*dispatch).control_pc != (*context).rip || (*dispatch).establisher_frame != frame {
            ExitProcess(26);
        }
        handle(record, context);
    }
    0
}

#[cfg(target_arch = "x86_64")]
unsafe extern "system" fn filter(pointers: *mut ExceptionPointers) -> i32 {
    unsafe {
        if STEP.load(Ordering::Relaxed) == 0 {
            ExitProcess(27);
        }
        handle((*pointers).record, (*pointers).context);
    }
    -1 // EXCEPTION_CONTINUE_EXECUTION from a top-level filter.
}

#[cfg(target_arch = "x86")]
unsafe extern "system" fn frame_handler(
    record: *mut ExceptionRecord,
    _: *mut c_void,
    context: *mut Context,
    _: *mut c_void,
) -> i32 {
    unsafe { handle(record, context) };
    0 // ExceptionContinueExecution from a registration callback.
}

#[cfg(target_arch = "x86")]
#[unsafe(naked)]
unsafe extern "C" fn with_registration() -> u32 {
    naked_asm!(
        "mov eax, offset {handler}",
        "push eax",
        "push fs:[0]",
        "mov fs:[0], esp",
        "call {cases}",
        "pop ecx",
        "mov fs:[0], ecx",
        "add esp, 4",
        "ret",
        handler = sym frame_handler,
        cases = sym cases,
    );
}

unsafe extern "C" fn cases() -> u32 {
    unsafe {
        if write_fault() != 42 || invalid_opcode() != 43 {
            return 20;
        }
        let arguments = [0x1234, 0x5678];
        RaiseException(0x4123_4567, 0, arguments.len() as u32, arguments.as_ptr());
        if STEP.load(Ordering::Relaxed) != 3 {
            return 21;
        }
        let mut context = MaybeUninit::<Context>::uninit();
        RtlCaptureContext(context.as_mut_ptr());
        let context = context.as_mut_ptr();
        #[cfg(target_arch = "x86")]
        let (ip, sp) = ((*context).eip as usize, (*context).esp as usize);
        #[cfg(target_arch = "x86_64")]
        let (ip, sp) = ((*context).rip as usize, (*context).gpr[4] as usize);
        if ip == 0 || sp == 0 {
            return 22;
        }
        if NtContinue(core::ptr::null_mut(), 0) as u32 != 0xc000_0005 {
            return 23;
        }
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        SetErrorMode(2);
        // The extra argument selects the unhandled last-chance path.
        let mut command = GetCommandLineW();
        while command.read() != 0 {
            if command.read() == b' ' as u16 && command.add(1).read() == b'u' as u16 {
                invalid_opcode();
                ExitProcess(25);
            }
            command = command.add(1);
        }
        #[cfg(target_arch = "x86")]
        let status = with_registration();
        #[cfg(target_arch = "x86_64")]
        let status = {
            SetUnhandledExceptionFilter(Some(filter));
            cases()
        };
        ExitProcess(status);
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
