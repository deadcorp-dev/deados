//! Authored public x64 C-handler, real targeted-unwind and context-restore tests.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr};
#[path = "../../bindings/src/exception.rs"]
#[allow(dead_code)]
mod types;
use types::{
    Context, DispatcherContext, ExceptionPointers, ExceptionRecord, RuntimeFunction, ScopeRecord,
};
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
core::arch::global_asm!(include_str!("seh_services.S"));
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn GetStdHandle(kind: u32) -> usize;
    fn WriteFile(
        file: usize,
        data: *const c_void,
        bytes: u32,
        written: *mut u32,
        overlap: *mut c_void,
    ) -> i32;
}
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    #[allow(dead_code)]
    fn RtlCaptureContext(context: *mut Context);
    fn RtlLookupFunctionEntry(
        pc: u64,
        base: *mut u64,
        history: *mut c_void,
    ) -> *mut RuntimeFunction;
    #[allow(dead_code)]
    fn RtlRestoreContext(context: *mut Context, record: *mut ExceptionRecord) -> !;
}
#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "system" {
    fn __C_specific_handler(
        record: *mut ExceptionRecord,
        frame: u64,
        context: *mut Context,
        dispatcher: *mut DispatcherContext,
    ) -> i32;
}
unsafe extern "system" {
    fn SehFrame() -> u32;
    fn RestoreProbe();
    static RestoreAfter: u8;
}
#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;
#[repr(C, align(16))]
pub struct Results {
    gpr: [u64; 16],
    flags: u64,
    padding: u64,
    float: [u8; 512],
}
#[unsafe(no_mangle)]
pub static mut restore_results: Results = Results {
    gpr: [0; 16],
    flags: 0,
    padding: 0,
    float: [0; 512],
};
static mut RESTORE_STACK: u64 = 0;
static mut FRAME: u64 = 0;
static mut EVENTS: [u32; 8] = [0; 8];
static mut COUNT: usize = 0;
static mut ANSWER: i32 = 0;
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn event(value: u32) {
    unsafe {
        require(COUNT < 8, 2251);
        EVENTS[COUNT] = value;
        COUNT += 1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn prepare_restore(context: *mut Context) {
    unsafe {
        let c = &mut *context;
        RESTORE_STACK = c.gpr[4];
        c.rip = &raw const RestoreAfter as u64;
        for at in 0..16 {
            if at != 4 {
                c.gpr[at] = 0x1234567800000000 + at as u64;
            }
        }
        c.eflags = (c.eflags | 1) & !0x500;
        c.mxcsr = 0x3f80;
        c.float[0..2].copy_from_slice(&0x077fu16.to_le_bytes());
        c.float[24..28].copy_from_slice(&0x3f80u32.to_le_bytes());
        for at in 0..16 {
            c.float[160 + at * 16..176 + at * 16].fill(0x40 + at as u8);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn seh_language(
    r: *mut ExceptionRecord,
    f: u64,
    c: *mut Context,
    d: *mut DispatcherContext,
) -> i32 {
    unsafe { __C_specific_handler(r, f, c, d) }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn seh_filter(ep: *mut ExceptionPointers, frame: u64) -> i32 {
    unsafe {
        require((*(*ep).record).code == 0xe0420042 && frame == FRAME, 2252);
        event(1);
        ANSWER
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn seh_finally(abnormal: u8, frame: u64) {
    unsafe {
        require(abnormal == 1 && frame == FRAME, 2253);
        event(2);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn seh_trigger(frame: u64, pc: u64, data: *mut c_void) -> ! {
    unsafe {
        FRAME = frame;
        ANSWER = 1;
        COUNT = 0;
        let mut context: Context = core::mem::zeroed();
        let mut record: ExceptionRecord = core::mem::zeroed();
        record.code = 0xe0420042;
        record.address = pc as *mut c_void;
        let mut base = 0;
        let function = RtlLookupFunctionEntry(pc, &mut base, ptr::null_mut());
        require(!function.is_null(), 2254);
        let mut d = DispatcherContext {
            control_pc: pc,
            image_base: base,
            function_entry: function,
            establisher_frame: frame,
            target_ip: 0,
            context_record: &mut context,
            language_handler: Some(seh_language),
            handler_data: data,
            history_table: ptr::null_mut(),
            scope_index: 0,
            padding: 0,
        };
        __C_specific_handler(&mut record, frame, &mut context, &mut d);
        ExitProcess(2255)
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn seh_landed(frame: u64, value: u64, reg: u64, local: u64) -> u32 {
    unsafe {
        let observed = [frame, FRAME, value, reg, local];
        let mut written = 0;
        WriteFile(
            GetStdHandle(-11i32 as u32),
            observed.as_ptr().cast(),
            40,
            &mut written,
            ptr::null_mut(),
        );
        require(frame == FRAME, 2256);
        require(value == 0xffffffffe0420042, 2280);
        require(reg == 0x778899aabbccddee, 2281);
        require(local == reg, 2282);
        require(COUNT == 2 && EVENTS[0] == 1 && EVENTS[1] == 2, 2257);
        0
    }
}
#[repr(C)]
struct Table {
    count: u32,
    rows: [ScopeRecord; 2],
}
unsafe fn direct() {
    unsafe {
        let base = GetModuleHandleW(ptr::null()) as u64;
        FRAME = 0x123400;
        let mut context: Context = core::mem::zeroed();
        let mut record: ExceptionRecord = core::mem::zeroed();
        record.code = 0xe0420042;
        let mut table = Table {
            count: 2,
            rows: [
                ScopeRecord {
                    begin: 0x100,
                    end: 0x200,
                    handler: (seh_finally as *const () as u64 - base) as u32,
                    jump: 0,
                },
                ScopeRecord {
                    begin: 0x100,
                    end: 0x200,
                    handler: (seh_filter as *const () as u64 - base) as u32,
                    jump: 0x300,
                },
            ],
        };
        let mut d = DispatcherContext {
            control_pc: base + 0x100,
            image_base: base,
            function_entry: ptr::null_mut(),
            establisher_frame: FRAME,
            target_ip: 0,
            context_record: &mut context,
            language_handler: Some(seh_language),
            handler_data: (&raw mut table).cast(),
            history_table: ptr::null_mut(),
            scope_index: 0,
            padding: 0,
        };
        for (flags, pc, target, index, answer, expected, calls, last) in [
            (0, 0x100, 0, 0, 0, 1, 1, 0),
            (0, 0x1ff, 0, 0, -1, 0, 1, 0),
            (0, 0x200, 0, 0, -1, 1, 0, 0),
            (0, 0x150, 0, 1, 0, 1, 1, 1),
            (2, 0x150, 0, 0, 0, 1, 1, 1),
            (6, 0x150, 0, 0, 0, 1, 1, 1),
            (0x22, 0x150, 0x160, 0, 0, 1, 0, 0),
            (0x22, 0x150, 0x300, 0, 0, 1, 1, 1),
            (2, 0x150, 0, 1, 0, 1, 0, 1),
        ] {
            COUNT = 0;
            ANSWER = answer;
            record.flags = flags;
            d.control_pc = base + pc;
            d.target_ip = if target == 0 { 0 } else { base + target };
            d.scope_index = index;
            let actual = __C_specific_handler(&mut record, FRAME, &mut context, &mut d);
            require(
                actual == expected && COUNT == calls && d.scope_index == last,
                2258,
            );
            if COUNT != 0 {
                require(EVENTS[0] == if flags == 0 { 1 } else { 2 }, 2259);
            }
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        direct();
        RestoreProbe();
        let result = &*(&raw const restore_results);
        for at in 0..16 {
            require(
                result.gpr[at]
                    == if at == 4 {
                        RESTORE_STACK
                    } else {
                        0x1234567800000000 + at as u64
                    },
                2260 + at as u32,
            );
        }
        require(
            result.flags & 1 != 0
                && u16::from_le_bytes(result.float[..2].try_into().unwrap_unchecked()) == 0x077f
                && u32::from_le_bytes(result.float[24..28].try_into().unwrap_unchecked()) == 0x3f80,
            2276,
        );
        for at in 0..16 {
            require(
                result.float[160 + at * 16..176 + at * 16]
                    .iter()
                    .all(|v| *v == 0x40 + at as u8),
                2277,
            );
        }
        require(SehFrame() == 0, 2278);
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe { dst.cast::<u8>().add(i).write_volatile(value as u8) }
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe {
            dst.cast::<u8>()
                .add(i)
                .write_volatile(src.cast::<u8>().add(i).read_volatile())
        }
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, count: usize) -> i32 {
    for i in 0..count {
        let x = unsafe { a.cast::<u8>().add(i).read_volatile() };
        let y = unsafe { b.cast::<u8>().add(i).read_volatile() };
        if x != y {
            return i32::from(x) - i32::from(y);
        }
    }
    0
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(2279) }
}
