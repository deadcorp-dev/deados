//! Public exception ABI layouts (winnt.h), without startup or allocation.
//! CONTEXT differs per architecture; the unwind records are AMD64 only.
use core::ffi::c_void;
#[cfg(target_arch = "x86_64")]
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Context {
    pub home: [u64; 6],
    pub flags: u32,
    pub mxcsr: u32,
    pub segments: [u16; 6], // CS, DS, ES, FS, GS, SS
    pub eflags: u32,
    pub debug: [u64; 6], // DR0..3, DR6, DR7
    pub gpr: [u64; 16],  // RAX, RCX, RDX, RBX, RSP, RBP, RSI, RDI, R8..15
    pub rip: u64,
    pub float: [u8; 512], // XMM_SAVE_AREA32; XMM0 starts at offset 160
    pub vectors: [[u8; 16]; 26],
    pub vector_control: u64,
    pub debug_control: u64,
    pub last_branch_to: u64,
    pub last_branch_from: u64,
    pub last_exception_to: u64,
    pub last_exception_from: u64,
}
/// i386 CONTEXT: FLOATING_SAVE_AREA, then integer and control registers and
/// the FXSAVE image in ExtendedRegisters.
#[cfg(target_arch = "x86")]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Context {
    pub flags: u32,
    pub debug: [u32; 6], // DR0..3, DR6, DR7
    pub float: FloatingSaveArea,
    pub seg_gs: u32,
    pub seg_fs: u32,
    pub seg_es: u32,
    pub seg_ds: u32,
    pub edi: u32,
    pub esi: u32,
    pub ebx: u32,
    pub edx: u32,
    pub ecx: u32,
    pub eax: u32,
    pub ebp: u32,
    pub eip: u32,
    pub seg_cs: u32,
    pub eflags: u32,
    pub esp: u32,
    pub seg_ss: u32,
    pub extended: [u8; 512],
}
#[cfg(target_arch = "x86")]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FloatingSaveArea {
    pub control: u32,
    pub status: u32,
    pub tag: u32,
    pub error_offset: u32,
    pub error_selector: u32,
    pub data_offset: u32,
    pub data_selector: u32,
    pub registers: [u8; 80],
    pub cr0_npx_state: u32,
}
/// i386 EXCEPTION_REGISTRATION_RECORD, the FS:[0] chain element.
#[cfg(target_arch = "x86")]
#[repr(C)]
pub struct ExceptionRegistration {
    pub next: *mut ExceptionRegistration,
    pub handler: usize,
}
#[cfg(target_arch = "x86_64")]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RuntimeFunction {
    pub begin: u32,
    pub end: u32,
    pub unwind: u32,
}
#[cfg(target_arch = "x86_64")]
#[repr(C)]
pub struct NonvolatileContextPointers {
    pub float: [*mut u8; 16],
    pub integer: [*mut u64; 16],
}
#[repr(C)]
pub struct ExceptionRecord {
    pub code: u32,
    pub flags: u32,
    pub next: *mut ExceptionRecord,
    pub address: *mut c_void,
    pub count: u32,
    pub information: [usize; 15],
}
#[repr(C)]
pub struct ExceptionPointers {
    pub record: *mut ExceptionRecord,
    pub context: *mut Context,
}
pub type ExceptionFilter = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;
#[cfg(target_arch = "x86_64")]
pub type ExceptionRoutine = unsafe extern "system" fn(
    *mut ExceptionRecord,
    u64,
    *mut Context,
    *mut DispatcherContext,
) -> i32;
#[cfg(target_arch = "x86_64")]
#[repr(C)]
pub struct DispatcherContext {
    pub control_pc: u64,
    pub image_base: u64,
    pub function_entry: *mut RuntimeFunction,
    pub establisher_frame: u64,
    pub target_ip: u64,
    pub context_record: *mut Context,
    pub language_handler: Option<ExceptionRoutine>,
    pub handler_data: *mut c_void,
    pub history_table: *mut c_void,
    pub scope_index: u32,
    pub padding: u32,
}
/// AMD64 setjmp.h _JUMP_BUFFER, named by a STATUS_LONGJUMP unwind record.
#[cfg(target_arch = "x86_64")]
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct JumpBuffer {
    pub frame: u64,
    pub rbx: u64,
    pub rsp: u64,
    pub rbp: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rip: u64,
    pub mxcsr: u32,
    pub fpcsr: u16,
    pub spare: u16,
    pub xmm: [[u8; 16]; 10], // XMM6..XMM15
}
#[cfg(target_arch = "x86_64")]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScopeRecord {
    pub begin: u32,
    pub end: u32,
    pub handler: u32,
    pub jump: u32,
}
#[cfg(target_arch = "x86")]
const _: () = {
    assert!(core::mem::size_of::<Context>() == 716);
    assert!(core::mem::offset_of!(Context, float) == 28);
    assert!(core::mem::offset_of!(Context, seg_gs) == 140);
    assert!(core::mem::offset_of!(Context, eip) == 184);
    assert!(core::mem::offset_of!(Context, esp) == 196);
    assert!(core::mem::offset_of!(Context, extended) == 204);
    assert!(core::mem::size_of::<ExceptionRecord>() == 80);
    assert!(core::mem::offset_of!(ExceptionRecord, information) == 20);
};
#[cfg(target_arch = "x86_64")]
const _: () = {
    assert!(core::mem::size_of::<Context>() == 1232);
    assert!(core::mem::align_of::<Context>() == 16);
    assert!(core::mem::offset_of!(Context, flags) == 48);
    assert!(core::mem::offset_of!(Context, gpr) == 120);
    assert!(core::mem::offset_of!(Context, rip) == 248);
    assert!(core::mem::offset_of!(Context, float) == 256);
    assert!(core::mem::offset_of!(Context, vectors) == 768);
    assert!(core::mem::size_of::<RuntimeFunction>() == 12);
    assert!(core::mem::size_of::<NonvolatileContextPointers>() == 256);
    assert!(core::mem::size_of::<ExceptionRecord>() == 152);
    assert!(core::mem::size_of::<DispatcherContext>() == 80);
    assert!(core::mem::size_of::<ScopeRecord>() == 16);
    assert!(core::mem::size_of::<JumpBuffer>() == 256);
    assert!(core::mem::align_of::<JumpBuffer>() == 16);
    assert!(core::mem::offset_of!(JumpBuffer, rip) == 80);
    assert!(core::mem::offset_of!(JumpBuffer, mxcsr) == 88);
    assert!(core::mem::offset_of!(JumpBuffer, fpcsr) == 92);
    assert!(core::mem::offset_of!(JumpBuffer, xmm) == 96);
};
