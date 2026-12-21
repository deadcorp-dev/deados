//! Cooperative stack switching. The caller must serialize use of a fiber,
//! including deletion, as required by SwitchToFiber.
use super::{Callback, active, attach, destroy, with_table};
use crate::{
    arch::{
        offsets::{TEB_FLS_DATA, TEB_STACK_BASE, TEB_STACK_LIMIT},
        teb_word,
    },
    *,
};
use core::{
    arch::{asm, naked_asm},
    ffi::c_void,
    ptr,
};

const WORD: usize = size_of::<usize>();
// NT_TIB.FiberData follows ExceptionList, StackBase, StackLimit and SubSystemTib.
const DATA: usize = 4 * WORD;

#[repr(C, align(16))]
struct Fiber {
    parameter: *mut c_void, // GetFiberData dereferences the first word
    sp: usize,
    base: usize,
    limit: usize,
    exception: usize,
    stack: *mut c_void,
    start: Option<Callback>,
    previous: usize,
    fp: Fx,
}
#[repr(align(16))]
struct Fx {
    _state: [u8; 512],
}
const _: () = assert!(core::mem::offset_of!(Fiber, parameter) == 0);

pub(super) fn write_tib(offset: usize, value: usize) {
    unsafe {
        #[cfg(target_arch = "x86_64")]
        asm!("mov gs:[{}], {}", in(reg) offset, in(reg) value, options(nostack,preserves_flags));
        #[cfg(target_arch = "x86")]
        asm!("mov fs:[{}], {}", in(reg) offset, in(reg) value, options(nostack,preserves_flags));
    }
}

pub(super) fn current() -> usize {
    let row = active();
    if row.is_null() {
        return 0;
    }
    with_table(|_| unsafe { (*row).fiber })
}

fn error(code: u32) -> *mut c_void {
    unsafe { SetLastError(code) };
    ptr::null_mut()
}

unsafe fn allocate(parameter: *mut c_void, start: Option<Callback>, size: usize) -> *mut c_void {
    unsafe {
        // VirtualAlloc supplies zeroed, page-aligned context and stack storage.
        let f = VirtualAlloc(ptr::null_mut(), size_of::<Fiber>(), 0x3000, 4).cast::<Fiber>();
        if f.is_null() {
            return ptr::null_mut();
        }
        (*f).parameter = parameter;
        (*f).start = start;
        let tid = if start.is_some() {
            let stack = VirtualAlloc(ptr::null_mut(), size, 0x3000, 4);
            if stack.is_null() {
                VirtualFree(f.cast(), 0, 0x8000);
                return error(8);
            }
            (*f).stack = stack;
            (*f).limit = stack as usize;
            (*f).base = stack as usize + size;
            (*f).exception = usize::MAX;
            // Build the frame consumed by swap. After RET the entry has a
            // dummy return address and (on AMD64) 32 bytes of home space.
            #[cfg(target_arch = "x86_64")]
            let (saved, home) = (8, 4);
            #[cfg(target_arch = "x86")]
            let (saved, home) = (4, 0);
            let ret = ((*f).base as *mut usize).sub(home + 2);
            ret.write(enter as *const () as usize);
            (*f).sp = ret.sub(saved) as usize;
            asm!("fxsave [{}]", in(reg) &raw mut (*f).fp, options(nostack));
            0
        } else {
            (*f).previous = teb_word(DATA);
            GetCurrentThreadId()
        };
        // A converted thread keeps its existing FLS values.
        let row = if tid == 0 { ptr::null_mut() } else { active() };
        if row.is_null() {
            let row = attach(tid, f as usize);
            if row.is_null() {
                release(f as usize, false);
                return error(8);
            }
            if tid != 0 {
                write_tib(TEB_FLS_DATA, row as usize);
            }
        } else {
            with_table(|_| (*row).fiber = f as usize);
        }
        if tid != 0 {
            write_tib(DATA, f as usize);
        }
        f.cast()
    }
}

pub(super) unsafe fn release_active(id: usize) {
    unsafe {
        write_tib(DATA, (*(id as *mut Fiber)).previous);
        release(id, true);
    }
}

unsafe fn release(id: usize, active: bool) {
    unsafe {
        let f = id as *mut Fiber;
        // Never unmap the stack on which we are running. Active stacks at
        // thread termination stay mapped until address space teardown.
        if !active && !(*f).stack.is_null() {
            VirtualFree((*f).stack, 0, 0x8000);
        }
        VirtualFree(f.cast(), 0, 0x8000);
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertThreadToFiber(data: *mut c_void) -> *mut c_void {
    unsafe { ConvertThreadToFiberEx(data, 0) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertThreadToFiberEx(data: *mut c_void, flags: u32) -> *mut c_void {
    if flags & !1 != 0 {
        return error(87);
    }
    if current() != 0 {
        return error(1280);
    }
    unsafe { allocate(data, None, 0) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertFiberToThread() -> i32 {
    let id = current();
    if id == 0 {
        error(1281);
        return 0;
    }
    let row = active();
    with_table(|_| unsafe { (*row).fiber = 0 });
    unsafe { release_active(id) };
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateFiber(
    commit: usize,
    start: Option<Callback>,
    data: *mut c_void,
) -> *mut c_void {
    unsafe { CreateFiberEx(commit, 0, 0, start, data) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateFiberEx(
    commit: usize,
    reserve: usize,
    flags: u32,
    start: Option<Callback>,
    data: *mut c_void,
) -> *mut c_void {
    if flags & !1 != 0 || start.is_none() {
        return error(87);
    }
    // No demand-grown guard stacks yet. Commit the entire reservation.
    let reserve = if reserve == 0 { 1 << 20 } else { reserve };
    let Some(size) = commit.max(reserve).checked_add(65535) else {
        return error(8);
    };
    unsafe { allocate(data, start, size & !65535) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteFiber(fiber: *mut c_void) {
    let id = fiber as usize;
    if id == 0 {
        return;
    }
    if current() == id {
        unsafe { ExitThread(1) }
    }
    // Cleanup callbacks run with the lock released. Disallow re-entry
    // through DeleteFiber or SwitchToFiber until the row is retired.
    let row = with_table(|s| {
        let row = s.rows().find(|r| r.fiber == id && r.tid == 0)?;
        (!core::mem::replace(&mut row.deleting, true)).then_some(ptr::from_mut(row))
    });
    if let Some(row) = row {
        unsafe {
            destroy(row, false);
            release(id, false)
        }
    }
}

unsafe extern "C" fn enter() -> ! {
    unsafe {
        let f = teb_word(DATA) as *mut Fiber;
        if let Some(run) = (*f).start {
            run((*f).parameter)
        }
        ExitThread(0)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SwitchToFiber(fiber: *mut c_void) {
    let old = current();
    let new = fiber as usize;
    if old == 0 || new == 0 || old == new {
        return;
    }
    let current = active();
    let Some(next) = with_table(|s| {
        let next = s
            .rows()
            .find(|r| r.fiber == new && r.tid == 0 && !r.deleting)?;
        next.tid = core::mem::take(unsafe { &mut (*current).tid });
        Some(ptr::from_mut(next))
    }) else {
        return;
    };
    write_tib(TEB_FLS_DATA, next as usize);
    unsafe {
        let a = old as *mut Fiber;
        let b = new as *mut Fiber;
        (*a).base = teb_word(TEB_STACK_BASE);
        (*a).limit = teb_word(TEB_STACK_LIMIT);
        (*a).exception = teb_word(0);
        write_tib(TEB_STACK_BASE, (*b).base);
        write_tib(TEB_STACK_LIMIT, (*b).limit);
        write_tib(0, (*b).exception);
        write_tib(DATA, new);
        swap(
            &raw mut (*a).sp,
            (*b).sp,
            &raw mut (*a).fp,
            &raw const (*b).fp,
        );
    }
}

// Save the nonvolatile general registers in the suspended stack frame.
// FXSAVE covers the x87 control state, MXCSR and nonvolatile XMM lanes.
#[unsafe(naked)]
unsafe extern "C" fn swap(old: *mut usize, new: usize, save: *mut Fx, restore: *const Fx) {
    #[cfg(target_arch = "x86_64")]
    naked_asm!(
        "push rbp",
        "push rbx",
        "push rsi",
        "push rdi",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "fxsave64 [r8]",
        "fxrstor64 [r9]",
        "mov [rcx], rsp",
        "mov rsp, rdx",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rdi",
        "pop rsi",
        "pop rbx",
        "pop rbp",
        "ret"
    );
    #[cfg(target_arch = "x86")]
    naked_asm!(
        "mov eax,[esp+12]",
        "fxsave [eax]",
        "mov eax,[esp+16]",
        "fxrstor [eax]",
        "mov eax,[esp+4]",
        "mov edx,[esp+8]",
        "push ebp",
        "push ebx",
        "push esi",
        "push edi",
        "mov [eax], esp",
        "mov esp,edx",
        "pop edi",
        "pop esi",
        "pop ebx",
        "pop ebp",
        "ret"
    );
}
