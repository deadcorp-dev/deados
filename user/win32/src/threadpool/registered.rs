//! Legacy registered waits share the pool worker, but hold a duplicate
//! of the wait target until the worker has left its last kernel wait.
use super::*;
type Function = unsafe extern "system" fn(Opaque, u8);
#[derive(Clone, Copy)]
pub(super) struct Registration {
    pub callback: Function,
    pub handle: Handle,
    timeout: u32,
    once: bool,
}
impl Registration {
    fn arm(self) -> Arm {
        let deadline = if self.timeout == INFINITE {
            Deadline::Never
        } else {
            Deadline::Relative(unsafe { GetTickCount64() }.saturating_add(u64::from(self.timeout)))
        };
        Arm {
            handle: self.handle,
            deadline,
            period: 0,
        }
    }
    pub(super) fn next(self) -> Option<Arm> {
        (!self.once).then(|| self.arm())
    }
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut SLOTS: [(Handle, usize); 64] = [(0, 0); 64];
static mut NEXT: Handle = 1;
fn registry<T>(op: impl FnOnce(&mut [(Handle, usize)], &mut Handle) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let value = op(&mut *(&raw mut SLOTS), &mut *(&raw mut NEXT));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        value
    }
}
fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}
pub(super) fn duplicate(h: Handle) -> Handle {
    let mut copy = 0;
    if unsafe { DuplicateHandle(usize::MAX, h, usize::MAX, &mut copy, 0, 0, 2) } == 0 {
        0
    } else {
        copy
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterWaitForSingleObject(
    output: *mut Handle,
    handle: Handle,
    callback: Option<Function>,
    context: Opaque,
    timeout: u32,
    flags: u32,
) -> i32 {
    let Some(callback) = callback else {
        return fail(87);
    };
    if output.is_null() {
        return fail(87);
    }
    if flags & !(4 | 8 | 16) != 0 {
        return fail(50);
    }
    let handle = duplicate(handle);
    if handle == 0 {
        return 0;
    }
    let r = Registration {
        callback,
        handle,
        timeout,
        once: flags & 8 != 0,
    };
    let obj = unsafe { create(Some(Callback::Registered(r)), context, ptr::null()) };
    if obj.is_null() {
        let err = unsafe { GetLastError() };
        unsafe { CloseHandle(handle) };
        return fail(err);
    }
    let Some(id) = registry(|items, next| {
        let slot = items.iter_mut().find(|p| p.0 == 0)?;
        let id = *next;
        *next = next.wrapping_add(1).max(1);
        *slot = (id, obj.addr());
        Some(id)
    }) else {
        unsafe { close(obj) };
        return fail(8);
    };
    unsafe {
        output.write(id);
        arm(obj, Some(r.arm()))
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterWaitEx(id: Handle, event: Handle) -> i32 {
    if id == 0 {
        return fail(6);
    }
    let wait = event == usize::MAX;
    let local = if wait {
        unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) }
    } else {
        event
    };
    if wait && local == 0 {
        return 0;
    }
    let completion = if local != 0 { duplicate(local) } else { 0 };
    if local != 0 && completion == 0 {
        if wait {
            unsafe { CloseHandle(local) };
        }
        return 0;
    }
    let Some(object) = registry(|items, _| {
        let slot = items.iter_mut().find(|v| v.0 == id)?;
        Some(core::mem::take(slot).1 as *mut Object)
    }) else {
        if completion != 0 {
            unsafe { CloseHandle(completion) };
        }
        if wait {
            unsafe { CloseHandle(local) };
        }
        return fail(6);
    };
    unsafe {
        let mut guard = Guard::take(object);
        let state = guard.state();
        let pending = state.active != 0;
        state.completion = completion;
        state.closed = true;
        state.arm = None;
        guard.notify();
        drop(guard);
        release(object);
        if wait {
            let result = WaitForSingleObject(local, INFINITE);
            CloseHandle(local);
            return i32::from(result == 0);
        }
        if pending {
            return fail(997);
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterWait(id: Handle) -> i32 {
    unsafe { UnregisterWaitEx(id, 0) }
}
