//! Out-of-context accessibility events for the local USER queue.
//! Restrict subscriptions to the calling queue's thread. No DLL loading.
use crate::{GetCurrentProcessId, GetCurrentThreadId, GetTickCount64, Handle, SetLastError, queue};
use alloc::collections::VecDeque;

type Callback = unsafe extern "system" fn(Handle, u32, Handle, i32, i32, u32, u32);
#[derive(Clone, Copy)]
struct Hook {
    id: Handle,
    first: u32,
    last: u32,
    callback: Callback,
}
struct Event {
    hook: Handle,
    code: u32,
    hwnd: Handle,
    object: i32,
    child: i32,
    time: u32,
}
struct State {
    next: Handle,
    hooks: [Option<Hook>; 16],
    events: VecDeque<Event>,
}
static mut STATE: State = State {
    next: 0x66000000,
    hooks: [None; 16],
    events: VecDeque::new(),
};

fn local() -> bool {
    unsafe { GetCurrentThreadId() == queue::thread() }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWinEventHook(
    first: u32,
    last: u32,
    module: Handle,
    callback: Option<Callback>,
    process: u32,
    thread: u32,
    flags: u32,
) -> Handle {
    let Some(callback) = callback.filter(|_| first <= last) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    if !local()
        || thread != unsafe { GetCurrentThreadId() }
        || (process != 0 && process != unsafe { GetCurrentProcessId() })
        || module != 0
        || flags != 0
    {
        unsafe { SetLastError(50) };
        return 0;
    }
    let state = unsafe { &mut *(&raw mut STATE) };
    let Some(slot) = state.hooks.iter_mut().find(|h| h.is_none()) else {
        unsafe { SetLastError(8) };
        return 0;
    };
    if state.next >= 0x67000000 {
        unsafe { SetLastError(8) };
        return 0;
    }
    let id = state.next;
    state.next += 1;
    *slot = Some(Hook {
        id,
        first,
        last,
        callback,
    });
    id
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnhookWinEvent(id: Handle) -> i32 {
    if !local() {
        return 0;
    }
    let state = unsafe { &mut *(&raw mut STATE) };
    let Some(slot) = state
        .hooks
        .iter_mut()
        .find(|h| h.is_some_and(|h| h.id == id))
    else {
        unsafe { SetLastError(6) };
        return 0;
    };
    *slot = None;
    state.events.retain(|e| e.hook != id);
    1
}
impl Hook {
    fn accepts(self, code: u32) -> bool {
        (self.first..=self.last).contains(&code)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsWinEventHookInstalled(code: u32) -> i32 {
    i32::from(
        local()
            && unsafe {
                (&*(&raw const STATE))
                    .hooks
                    .iter()
                    .flatten()
                    .any(|h| h.accepts(code))
            },
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NotifyWinEvent(code: u32, hwnd: Handle, object: i32, child: i32) {
    if !local() {
        return;
    }
    let state = unsafe { &mut *(&raw mut STATE) };
    for hook in state.hooks.iter().flatten().filter(|h| h.accepts(code)) {
        if state.events.len() >= 256 || state.events.try_reserve(1).is_err() {
            unsafe { SetLastError(8) };
            return;
        }
        state.events.push_back(Event {
            hook: hook.id,
            code,
            hwnd,
            object,
            child,
            time: unsafe { GetTickCount64() } as u32,
        });
    }
}
pub(crate) fn pump() {
    if !local() {
        return;
    }
    let tid = unsafe { GetCurrentThreadId() };
    for _ in 0..256 {
        let (e, callback) = {
            let state = unsafe { &mut *(&raw mut STATE) };
            let Some(e) = state.events.pop_front() else {
                return;
            };
            let Some(hook) = state.hooks.iter().flatten().find(|h| h.id == e.hook) else {
                continue;
            };
            (e, hook.callback)
        };
        unsafe { callback(e.hook, e.code, e.hwnd, e.object, e.child, tid, e.time) };
    }
}
pub(crate) fn detach() {
    let state = unsafe { &mut *(&raw mut STATE) };
    state.events.clear();
    state.hooks.fill(None);
}
