//! Legacy registered waits. A registration whose callback runs in the wait
//! thread shares one of these threads with up to 62 others, as Windows wait
//! threads do. Other registrations keep a dedicated pool worker, so a long
//! callback cannot delay unrelated waits. The thread that waits holds a
//! duplicate of the wait target until it has left its last kernel wait.
use super::*;
type Function = unsafe extern "system" fn(Opaque, u8);
const IN_WAIT_THREAD: u32 = 4;
const ONCE: u32 = 8;
const WAIT_FAILED: u32 = u32::MAX;
// MAXIMUM_WAIT_OBJECTS less the wait thread's change event.
const SHARED: usize = 63;
const WAITERS: usize = 16;
const REGISTRATIONS: usize = 1024;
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
struct Waiter {
    changed: Handle,
    objects: [*mut Object; SHARED],
}
struct Registry {
    // Wait handle, object and wait thread index + 1 (0 for a dedicated worker).
    entries: [(Handle, usize, usize); REGISTRATIONS],
    next: Handle,
    waiters: [*mut Waiter; WAITERS],
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut REGISTRY: Registry = Registry {
    entries: [(0, 0, 0); REGISTRATIONS],
    next: 1,
    waiters: [ptr::null_mut(); WAITERS],
};
// Lock order: the registry, then an object's guard.
fn registry<T>(op: impl FnOnce(&mut Registry) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let value = op(&mut *(&raw mut REGISTRY));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        value
    }
}
fn insert(r: &mut Registry, object: *mut Object, waiter: usize) -> Option<Handle> {
    let entry = r.entries.iter_mut().find(|e| e.0 == 0)?;
    let id = r.next;
    r.next = r.next.wrapping_add(1).max(1);
    *entry = (id, object.addr(), waiter);
    Some(id)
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
unsafe fn finish(object: *mut Object) {
    unsafe {
        if let Callback::Registered(r) = (*object).callback {
            CloseHandle(r.handle);
        }
        let completion = Guard::take(object).state().completion;
        if completion != 0 {
            SetEvent(completion);
            CloseHandle(completion);
        }
        release(object);
    }
}
unsafe fn fire(object: *mut Object, revision: u64, status: u32) {
    unsafe {
        let mut guard = Guard::take(object);
        let state = guard.state();
        if state.closed || state.revision != revision {
            return;
        }
        let Callback::Registered(registration) = (*object).callback else {
            unreachable!("shared wait thread holds a registered wait");
        };
        state.arm = registration.next();
        state.active += 1;
        drop(guard);
        invoke_callback(object, status);
    }
}
unsafe fn disarm(object: *mut Object, revision: u64) {
    let mut guard = unsafe { Guard::take(object) };
    let state = guard.state();
    if state.revision == revision {
        state.arm = None;
    }
}
unsafe extern "system" fn wait_thread(context: Opaque) -> u32 {
    let waiter = context.cast::<Waiter>();
    // Rotate the scan so one busy handle cannot hide a later one.
    let mut start = 0;
    loop {
        let mut handles = [0; SHARED + 1];
        let mut targets = [(ptr::null_mut::<Object>(), 0u64); SHARED];
        let mut expired = [(ptr::null_mut::<Object>(), 0u64); SHARED];
        let mut retired = [ptr::null_mut::<Object>(); SHARED];
        let (mut count, mut late, mut done) = (0, 0, 0);
        let mut timeout = INFINITE;
        registry(|_| unsafe {
            for k in 0..SHARED {
                let slot = &mut (*waiter).objects[(start + k) % SHARED];
                if slot.is_null() {
                    continue;
                }
                let mut guard = Guard::take(*slot);
                let state = guard.state();
                // Callbacks run on this thread, so none is active here.
                if state.closed {
                    drop(guard);
                    retired[done] = core::mem::replace(slot, ptr::null_mut());
                    done += 1;
                    continue;
                }
                let Some(arm) = state.arm else {
                    continue;
                };
                let remaining = arm.deadline.remaining();
                if remaining == 0 {
                    expired[late] = (*slot, state.revision);
                    late += 1;
                    continue;
                }
                timeout = timeout.min(remaining);
                handles[count + 1] = arm.handle;
                targets[count] = (*slot, state.revision);
                count += 1;
            }
        });
        start = (start + 1) % SHARED;
        unsafe {
            for &object in &retired[..done] {
                finish(object);
            }
            if late != 0 {
                for &(object, revision) in &expired[..late] {
                    fire(object, revision, TIMEOUT);
                }
                continue;
            }
            handles[0] = (*waiter).changed;
            let result = WaitForMultipleObjects(count as u32 + 1, handles.as_ptr(), 0, timeout);
            match result {
                0 | TIMEOUT => {}
                r if (1..=count as u32).contains(&r) => {
                    let (object, revision) = targets[r as usize - 1];
                    fire(object, revision, 0);
                }
                // The dedicated worker disarms an abandoned wait as well.
                r if (0x81..=0x80 + count as u32).contains(&r) => {
                    let (object, revision) = targets[r as usize - 0x81];
                    disarm(object, revision);
                }
                _ => {
                    let mut found = false;
                    for (i, &(object, revision)) in targets[..count].iter().enumerate() {
                        if WaitForSingleObject(handles[i + 1], 0) == WAIT_FAILED {
                            disarm(object, revision);
                            found = true;
                        }
                    }
                    if !found {
                        Sleep(1);
                    }
                }
            }
        }
    }
}
unsafe fn start_waiter() -> Result<*mut Waiter, u32> {
    unsafe {
        let changed = CreateEventW(ptr::null(), 0, 0, ptr::null());
        if changed == 0 {
            return Err(GetLastError());
        }
        let waiter = HeapAlloc(GetProcessHeap(), 0, size_of::<Waiter>()).cast::<Waiter>();
        if waiter.is_null() {
            CloseHandle(changed);
            return Err(8);
        }
        waiter.write(Waiter {
            changed,
            objects: [ptr::null_mut(); SHARED],
        });
        let thread = CreateThread(
            ptr::null(),
            0,
            Some(wait_thread),
            waiter.cast(),
            0,
            ptr::null_mut(),
        );
        if thread == 0 {
            let error = GetLastError();
            CloseHandle(changed);
            HeapFree(GetProcessHeap(), 0, waiter.cast());
            return Err(error);
        }
        CloseHandle(thread);
        Ok(waiter)
    }
}
// Wait threads stay for the life of the process, as on Windows.
unsafe fn share(
    r: &mut Registry,
    wait: Registration,
    context: Opaque,
) -> Result<(Handle, *mut Object), u32> {
    unsafe {
        if r.entries.iter().all(|e| e.0 != 0) {
            return Err(8);
        }
        let free = r.waiters.iter().enumerate().find_map(|(i, &w)| {
            if w.is_null() {
                return None;
            }
            (*w).objects
                .iter()
                .position(|o| o.is_null())
                .map(|slot| (i, slot))
        });
        let (index, slot) = match free {
            Some(v) => v,
            None => {
                let i = r.waiters.iter().position(|w| w.is_null()).ok_or(8u32)?;
                r.waiters[i] = start_waiter()?;
                (i, 0)
            }
        };
        let waiter = r.waiters[index];
        let object = allocate(Callback::Registered(wait), context, (*waiter).changed);
        if object.is_null() {
            return Err(GetLastError());
        }
        // The wait thread's reference.
        (*object).owners.fetch_add(1, Ordering::Relaxed);
        (*waiter).objects[slot] = object;
        let id = insert(r, object, index + 1).expect("checked registry space");
        Ok((id, object))
    }
}
unsafe fn dedicated(wait: Registration, context: Opaque) -> Result<(Handle, *mut Object), u32> {
    let object = unsafe { create(Some(Callback::Registered(wait)), context, ptr::null()) };
    if object.is_null() {
        let error = unsafe { GetLastError() };
        unsafe { CloseHandle(wait.handle) };
        return Err(error);
    }
    let object = object.cast::<Object>();
    let Some(id) = registry(|r| insert(r, object, 0)) else {
        // The worker closes the duplicate when it leaves.
        unsafe { close(object.cast()) };
        return Err(8);
    };
    Ok((id, object))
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
    if flags & !(IN_WAIT_THREAD | ONCE | 16) != 0 {
        return fail(50);
    }
    let handle = duplicate(handle);
    if handle == 0 {
        return 0;
    }
    let wait = Registration {
        callback,
        handle,
        timeout,
        once: flags & ONCE != 0,
    };
    let placed = if flags & IN_WAIT_THREAD != 0 {
        registry(|r| unsafe { share(r, wait, context) }).inspect_err(|_| unsafe {
            CloseHandle(handle);
        })
    } else {
        unsafe { dedicated(wait, context) }
    };
    match placed {
        Ok((id, object)) => unsafe {
            output.write(id);
            arm(object.cast(), Some(wait.arm()));
            1
        },
        Err(error) => fail(error),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterWaitEx(id: Handle, event: Handle) -> i32 {
    if id == 0 {
        return fail(6);
    }
    // A shared registration with no armed wait and no running callback is in
    // no kernel wait of its thread. It retires here without a handoff.
    let idle = registry(|r| unsafe {
        let entry = r.entries.iter_mut().find(|e| e.0 == id)?;
        let (_, object, waiter) = *entry;
        let object = object as *mut Object;
        if waiter == 0 {
            return Some(None);
        }
        let mut guard = Guard::take(object);
        let state = guard.state();
        if state.arm.is_some() || state.active != 0 {
            return Some(None);
        }
        state.closed = true;
        drop(guard);
        *entry = (0, 0, 0);
        let objects = &mut (*r.waiters[waiter - 1]).objects;
        let slot = objects
            .iter_mut()
            .find(|o| **o == object)
            .expect("shared slot");
        *slot = ptr::null_mut();
        Some(Some(object))
    });
    match idle {
        None => return fail(6),
        Some(Some(object)) => unsafe {
            finish(object);
            release(object);
            if event != 0 && event != usize::MAX {
                SetEvent(event);
            }
            return 1;
        },
        Some(None) => {}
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
    let Some(object) = registry(|r| {
        let entry = r.entries.iter_mut().find(|e| e.0 == id)?;
        Some(core::mem::take(entry).1 as *mut Object)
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
