//! Public AMD64 exception/unwind ABI layouts, without startup or allocation.
use core::ffi::c_void;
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
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RuntimeFunction {
    pub begin: u32,
    pub end: u32,
    pub unwind: u32,
}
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
    pub padding: u32,
    pub information: [u64; 15],
}
#[repr(C)]
pub struct ExceptionPointers {
    pub record: *mut ExceptionRecord,
    pub context: *mut Context,
}
pub type ExceptionFilter = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;
pub type ExceptionRoutine = unsafe extern "system" fn(
    *mut ExceptionRecord,
    u64,
    *mut Context,
    *mut DispatcherContext,
) -> i32;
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
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScopeRecord {
    pub begin: u32,
    pub end: u32,
    pub handler: u32,
    pub jump: u32,
}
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
};
