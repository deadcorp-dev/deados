//! Loader references, per-process pointer encoding and caller stack capture.
use crate::*;
#[cfg(target_arch = "x86_64")]
use core::ptr;
use core::{
    ffi::c_void,
    sync::atomic::{AtomicUsize, Ordering},
};

fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetModuleHandleExW(
    flags: u32,
    name: *const u16,
    result: *mut Handle,
) -> i32 {
    if result.is_null() || flags & !7 != 0 || flags & 3 == 3 {
        return fail(87);
    }
    let units = if flags & 4 != 0 || name.is_null() {
        0
    } else {
        let Some(text) = (unsafe { process::units(name, 512) }) else {
            return fail(206);
        };
        text.len() as u32
    };
    match modules::request(deados_abi::ModuleRequest {
        operation: 17,
        flags,
        name: name as u64,
        units,
        ..Default::default()
    }) {
        Ok(base) => {
            unsafe { result.write(base) };
            1
        }
        Err(error) => {
            unsafe { result.write(0) };
            fail(error)
        }
    }
}

/// Both operations execute in the resident runtime. Control never returns
/// through the caller's potentially unmapped image.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeLibraryAndExitThread(module: Handle, code: u32) -> ! {
    unsafe {
        FreeLibrary(module);
        ExitThread(code)
    }
}

fn key() -> usize {
    static KEY: AtomicUsize = AtomicUsize::new(0);
    let saved = KEY.load(Ordering::Acquire);
    if saved != 0 {
        return saved;
    }
    let mut bytes = [0u8; size_of::<usize>()];
    let candidate = if random::fill(&mut bytes) {
        usize::from_ne_bytes(bytes)
    } else {
        // The API is infallible. On CPUs without RDRAND this is only obfuscation.
        let mut time = 0;
        unsafe {
            QueryPerformanceCounter(&mut time);
            (time as usize).rotate_left(11)
                ^ GetCurrentProcessId() as usize
                ^ (&raw const time as usize)
        }
    };
    let candidate = candidate | 1;
    KEY.compare_exchange(0, candidate, Ordering::AcqRel, Ordering::Acquire)
        .map_or_else(|other| other, |_| candidate)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EncodePointer(value: *mut c_void) -> *mut c_void {
    let k = key();
    ((value as usize ^ k).rotate_right(k as u32)) as *mut c_void
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DecodePointer(value: *mut c_void) -> *mut c_void {
    let k = key();
    ((value as usize).rotate_left(k as u32) ^ k) as *mut c_void
}

struct Trace {
    skip: u32,
    left: u32,
    frames: *mut *mut c_void,
    written: u16,
    sum: u32,
}
impl Trace {
    fn new(skip: u32, count: u32, frames: *mut *mut c_void) -> Self {
        Self {
            skip,
            left: count.min(u16::MAX as u32),
            frames,
            written: 0,
            sum: 0,
        }
    }
    unsafe fn visit(&mut self, pc: usize) -> bool {
        if pc == 0 || self.left == 0 {
            return false;
        }
        if self.skip != 0 {
            self.skip -= 1;
            return true;
        }
        unsafe {
            self.frames
                .add(self.written as usize)
                .write(pc as *mut c_void)
        };
        self.sum = self.sum.wrapping_add(pc as u32);
        self.written += 1;
        self.left -= 1;
        self.left != 0
    }
    unsafe fn finish(self, hash: *mut u32) -> u16 {
        if !hash.is_null() {
            unsafe { hash.write(self.sum) }
        }
        self.written
    }
}

#[cfg(target_arch = "x86")]
#[unsafe(naked)]
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlCaptureStackBackTrace(
    skip: u32,
    count: u32,
    frames: *mut *mut c_void,
    hash: *mut u32,
) -> u16 {
    core::arch::naked_asm!(
 "mov eax, esp","push ebp","push eax",
 "push [eax+16]","push [eax+12]","push [eax+8]","push [eax+4]",
 "call {walk}","ret 16", walk=sym walk32)
}

#[cfg(target_arch = "x86")]
unsafe extern "system" fn walk32(
    skip: u32,
    count: u32,
    frames: *mut *mut c_void,
    hash: *mut u32,
    entry: *const usize,
    mut frame: usize,
) -> u16 {
    let mut trace = Trace::new(skip, count, frames);
    let mut low = (entry as usize) + 4;
    let high = arch::teb_word(arch::offsets::TEB_STACK_BASE);
    let mut pc = unsafe { entry.read() };
    while unsafe { trace.visit(pc) }
        && frame >= low
        && frame <= high.saturating_sub(8)
        && frame & 3 == 0
    {
        low = frame + 8;
        let p = frame as *const usize;
        unsafe {
            pc = p.add(1).read();
            frame = p.read();
        }
    }
    unsafe { trace.finish(hash) }
}

#[cfg(target_arch = "x86_64")]
#[inline(never)]
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlCaptureStackBackTrace(
    skip: u32,
    count: u32,
    frames: *mut *mut c_void,
    hash: *mut u32,
) -> u16 {
    let mut trace = Trace::new(skip, count, frames);
    let low = arch::teb_word(arch::offsets::TEB_STACK_LIMIT);
    let high = arch::teb_word(arch::offsets::TEB_STACK_BASE);
    let mut ctx: deados_bindings::Context = unsafe { core::mem::zeroed() };
    unsafe { RtlCaptureContext(&mut ctx) };
    while ctx.rip != 0 {
        let sp = ctx.gpr[4] as usize;
        if sp < low || sp > high.saturating_sub(8) {
            break;
        }
        let mut base = 0;
        let entry = unsafe { RtlLookupFunctionEntry(ctx.rip, &mut base, ptr::null_mut()) };
        if entry.is_null() {
            ctx.rip = unsafe { (sp as *const u64).read_unaligned() };
            ctx.gpr[4] += 8;
        } else {
            let mut data = ptr::null_mut();
            let mut frame = 0;
            unsafe {
                RtlVirtualUnwind(
                    0,
                    base,
                    ctx.rip,
                    entry,
                    &mut ctx,
                    &mut data,
                    &mut frame,
                    ptr::null_mut(),
                );
            }
        }
        if ctx.gpr[4] <= sp as u64
            || ctx.gpr[4] > high as u64
            || !unsafe { trace.visit(ctx.rip as usize) }
        {
            break;
        }
    }
    unsafe { trace.finish(hash) }
}
