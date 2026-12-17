//! Legacy timer handles are opaque cookies. The pool worker owns its last
//! reference until any in-flight call returns, including self-deletion.
use super::*;
pub(super) type Function = unsafe extern "system" fn(Opaque, u8);
#[derive(Clone, Copy, Default)]
struct Timer {
    id: Handle,
    queue: Handle,
    object: usize,
}
struct Registry {
    next: usize,
    queues: [Handle; 32],
    timers: [Timer; 64],
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut REGISTRY: Registry = Registry {
    next: 0x10000,
    queues: [0; 32],
    timers: [Timer {
        id: 0,
        queue: 0,
        object: 0,
    }; 64],
};
fn locked<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut REGISTRY));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}
fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}
fn schedule(due: u32, period: u32) -> Option<Arm> {
    (due != INFINITE).then(|| Arm {
        handle: 0,
        deadline: Deadline::Relative(unsafe { GetTickCount64() }.saturating_add(u64::from(due))),
        period,
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateTimerQueue() -> Handle {
    locked(|r| {
        let Some(slot) = r.queues.iter_mut().find(|q| **q == 0) else {
            fail(8);
            return 0;
        };
        r.next = r.next.wrapping_add(1).max(0x10000);
        *slot = r.next;
        r.next
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateTimerQueueTimer(
    out: *mut Handle,
    queue: Handle,
    callback: Option<Function>,
    context: Opaque,
    due: u32,
    period: u32,
    flags: u32,
) -> i32 {
    let Some(f) = callback else { return fail(87) };
    if out.is_null() || flags & 8 != 0 && period != 0 {
        return fail(87);
    }
    if flags & !(8 | 16 | 32 | 128) != 0 {
        return fail(50);
    }
    let object = unsafe { create(Some(Callback::LegacyTimer(f)), context, ptr::null()) };
    if object.is_null() {
        return 0;
    }
    let result = locked(|r| {
        if queue != 0 && !r.queues.contains(&queue) {
            return Err(6);
        }
        let slot = r.timers.iter_mut().find(|t| t.id == 0).ok_or(8u32)?;
        r.next = r.next.wrapping_add(1).max(0x10000);
        *slot = Timer {
            id: r.next,
            queue,
            object: object.addr(),
        };
        unsafe {
            out.write(slot.id);
            arm(object, schedule(due, period))
        };
        Ok(())
    });
    if let Err(e) = result {
        unsafe { close(object) };
        return fail(e);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChangeTimerQueueTimer(
    queue: Handle,
    id: Handle,
    due: u32,
    period: u32,
) -> i32 {
    locked(|r| {
        let Some(t) = r
            .timers
            .iter()
            .find(|t| id != 0 && t.id == id && t.queue == queue)
        else {
            return fail(6);
        };
        unsafe { arm(t.object as Opaque, schedule(due, period)) };
        1
    })
}
// Remove the timer from the registry before waiting. A callback can
// change or delete a different timer without contending for the lock.
fn retire(timer: Timer, wait: bool, completion: Handle) -> bool {
    let object = timer.object as *mut Object;
    unsafe {
        let mut guard = Guard::take(object);
        let pending = guard.state().active != 0;
        guard.state().completion = completion;
        guard.state().closed = true;
        guard.state().arm = None;
        guard.notify();
        drop(guard);
        if wait {
            drain(object.cast(), 1)
        }
        release(object);
        pending
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteTimerQueueTimer(
    queue: Handle,
    id: Handle,
    event: Handle,
) -> i32 {
    let wait = event == usize::MAX;
    let completion = if event != 0 && !wait {
        let c = registered::duplicate(event);
        if c == 0 {
            return 0;
        }
        c
    } else {
        0
    };
    let Some(t) = locked(|r| {
        r.timers
            .iter_mut()
            .find(|t| id != 0 && t.id == id && t.queue == queue)
            .map(core::mem::take)
    }) else {
        if completion != 0 {
            unsafe {
                CloseHandle(completion);
            }
        }
        return fail(6);
    };
    if retire(t, wait, completion) && !wait {
        return fail(997);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteTimerQueueEx(queue: Handle, event: Handle) -> i32 {
    if event != 0 && event != usize::MAX {
        return fail(50);
    }
    let mut list = [Timer::default(); 64];
    if !locked(|r| {
        let Some(slot) = r.queues.iter_mut().find(|q| queue != 0 && **q == queue) else {
            return false;
        };
        *slot = 0;
        for (dst, t) in list
            .iter_mut()
            .zip(r.timers.iter_mut().filter(|t| t.queue == queue))
        {
            *dst = core::mem::take(t);
        }
        true
    }) {
        return fail(6);
    }
    let mut pending = false;
    for t in list.into_iter().take_while(|t| t.id != 0) {
        pending |= retire(t, event != 0, 0);
    }
    if pending && event == 0 {
        return fail(997);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteTimerQueue(queue: Handle) -> i32 {
    unsafe { DeleteTimerQueueEx(queue, 0) }
}
