//! Thread-local GUI hooks. Only the process GUI thread enters the chain.
//! Each invocation copies its link before calling out, so callbacks may
//! remove themselves or install a new hook while the old chain runs.
use crate::*;
use deados_bindings::HookProc;

#[derive(Clone, Copy)]
struct Hook {
    id: Handle,
    kind: i32,
    callback: HookProc,
}
const CAPACITY: usize = 32;
static mut HOOKS: [Option<Hook>; CAPACITY] = [None; CAPACITY];
static mut NEXT: Handle = 0x5c000000;
static mut CURRENT: Option<Hook> = None;

fn gui_thread() -> bool {
    unsafe { GetCurrentThreadId() == super::queue::thread() }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowsHookExW(
    kind: i32,
    callback: Option<deados_bindings::HookProc>,
    module: Handle,
    thread: u32,
) -> Handle {
    let Some(callback) = callback else {
        unsafe { SetLastError(1427) };
        return 0;
    };
    if thread == 0 || thread != super::queue::thread() || !gui_thread() {
        unsafe { SetLastError(50) };
        return 0;
    }
    if !matches!(kind, -1 | 3) {
        unsafe { SetLastError(50) };
        return 0;
    }
    // Same-process callbacks are already mapped. No module is injected.
    let _ = module;
    unsafe {
        for i in 0..CAPACITY {
            if HOOKS[i].is_none() {
                let id = NEXT;
                if id == 0x5d000000 {
                    break;
                }
                NEXT += 1;
                HOOKS[i] = Some(Hook { id, kind, callback });
                return id;
            }
        }
        SetLastError(8);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnhookWindowsHookEx(hook: Handle) -> i32 {
    if gui_thread() {
        unsafe {
            for i in 0..CAPACITY {
                if HOOKS[i].is_some_and(|h| h.id == hook) {
                    HOOKS[i] = None;
                    return 1;
                }
            }
        }
    }
    unsafe { SetLastError(1404) };
    0
}
unsafe fn invoke_chain(kind: i32, before: Handle, code: i32, wp: usize, lp: isize) -> isize {
    let mut selected: Option<Hook> = None;
    for i in 0..CAPACITY {
        if let Some(h) = unsafe { HOOKS[i] } {
            if h.kind == kind && h.id < before && selected.is_none_or(|old| old.id < h.id) {
                selected = Some(h);
            }
        }
    }
    let Some(h) = selected else { return 0 };
    unsafe {
        let saved = CURRENT;
        CURRENT = Some(h);
        let result = (h.callback)(code, wp, lp);
        CURRENT = saved;
        result
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CallNextHookEx(
    hook: Handle,
    code: i32,
    wp: usize,
    lp: isize,
) -> isize {
    let _ = hook;
    if !gui_thread() {
        return 0;
    }
    let Some(active) = (unsafe { CURRENT }) else {
        return 0;
    };
    unsafe { invoke_chain(active.kind, active.id, code, wp, lp) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CallMsgFilterW(message: *mut Message, code: i32) -> i32 {
    if message.is_null() || !gui_thread() {
        unsafe { SetLastError(87) };
        return 0;
    }
    // Windows 26100 presents a captured MSG to the filter chain.
    let mut copy = unsafe { message.read() };
    i32::from(unsafe { invoke_chain(-1, usize::MAX, code, 0, (&raw mut copy) as isize) } != 0)
}
pub(super) unsafe fn retrieved(message: *mut Message, remove: bool) {
    if gui_thread() {
        unsafe {
            invoke_chain(3, usize::MAX, 0, usize::from(remove), message as isize);
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowsHookExA(
    kind: i32,
    callback: Option<deados_bindings::HookProc>,
    module: Handle,
    thread: u32,
) -> Handle {
    unsafe { SetWindowsHookExW(kind, callback, module, thread) }
}
