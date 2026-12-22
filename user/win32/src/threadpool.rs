//! Default-environment callback objects backed by ordinary user threads.
//! Every worker holds an object reference through its last callback. Closing
//! drops the public reference and never waits on the calling callback.
use crate::*;
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicU32, Ordering},
};
use deados_bindings::{ConditionVariable, PoolCallback, PoolWaitCallback, SrwLock};
mod registered;
mod timers;
type Opaque = *mut c_void;
const INFINITE: u32 = u32::MAX;
const TIMEOUT: u32 = 258;

#[derive(Clone, Copy)]
enum Callback {
    Simple(unsafe extern "system" fn(Opaque, Opaque)),
    LegacyWork(unsafe extern "system" fn(Opaque) -> u32),
    Work(PoolCallback),
    Timer(PoolCallback),
    LegacyTimer(timers::Function),
    Wait(PoolWaitCallback),
    Registered(registered::Registration),
}
struct Instance {
    object: *mut Object,
    long: bool,
    module: Handle,
}
#[derive(Clone, Copy)]
enum Deadline {
    Never,
    Relative(u64),
    Absolute(u64),
}
impl Deadline {
    unsafe fn from_filetime(time: *const FileTime) -> Self {
        if time.is_null() {
            return Self::Never;
        }
        let time = unsafe { time.read_unaligned() };
        let value = (u64::from(time.high) << 32 | u64::from(time.low)) as i64;
        if value < 0 {
            Self::Relative(
                unsafe { GetTickCount64() }.saturating_add(value.unsigned_abs().div_ceil(10000)),
            )
        } else {
            Self::Absolute(value as u64)
        }
    }
    fn remaining(self) -> u32 {
        let ms = match self {
            Self::Never => return INFINITE,
            Self::Relative(at) => at.saturating_sub(unsafe { GetTickCount64() }),
            Self::Absolute(at) => {
                let mut now = FileTime::default();
                unsafe { GetSystemTimeAsFileTime(&mut now) }
                at.saturating_sub((u64::from(now.high) << 32) | u64::from(now.low))
                    .div_ceil(10000)
            }
        };
        ms.min(u64::from(INFINITE - 1)) as u32
    }
}
#[derive(Clone, Copy)]
struct Arm {
    handle: Handle,
    deadline: Deadline,
    period: u32,
}
struct State {
    completion: Handle,
    closed: bool,
    pending: u32,
    active: u32,
    workers: u32,
    arm: Option<Arm>,
    revision: u64,
}
struct Object {
    callback: Callback,
    context: Opaque,
    changed: Handle,
    // A shared wait thread owns the change event of its registrations.
    owns_changed: bool,
    owners: AtomicU32,
    lock: SrwLock,
    drained: ConditionVariable,
    state: State,
}
// Borrow only the state protected by this lock. The callback and OS waits
// run outside the guard so they can reschedule, submit or close the object.
struct Guard(*mut Object);
impl Guard {
    unsafe fn take(object: *mut Object) -> Self {
        unsafe { AcquireSRWLockExclusive(&raw mut (*object).lock) }
        Self(object)
    }
    fn state(&mut self) -> &mut State {
        unsafe { &mut (*self.0).state }
    }
    fn notify(&self) {
        unsafe {
            SetEvent((*self.0).changed);
        }
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { ReleaseSRWLockExclusive(&raw mut (*self.0).lock) }
    }
}
unsafe fn release(object: *mut Object) {
    unsafe {
        if (*object).owners.fetch_sub(1, Ordering::AcqRel) == 1 {
            if (*object).owns_changed {
                CloseHandle((*object).changed);
            }
            HeapFree(GetProcessHeap(), 0, object.cast());
        }
    }
}
unsafe fn invoke_callback(object: *mut Object, status: u32) {
    let mut instance = Instance { object, long: false, module: 0 };
    let token = (&raw mut instance).cast();
    unsafe {
        let context = (*object).context;
        match (*object).callback {
            Callback::Work(f) | Callback::Timer(f) => f(token, context, object.cast()),
            Callback::Simple(f) => f(token, context),
            Callback::LegacyWork(f) => {
                f(context);
            }
            Callback::Wait(f) => f(token, context, object.cast(), status),
            Callback::LegacyTimer(f) => f(context, 1),
            Callback::Registered(r) => (r.callback)(context, u8::from(status == TIMEOUT)),
        }
        if instance.module != 0 {
            FreeLibrary(instance.module);
        }
        let mut g = Guard::take(object);
        g.state().active -= 1;
        WakeAllConditionVariable(&raw mut (*object).drained);
    }
}
unsafe extern "system" fn worker(context: Opaque) -> u32 {
    let object = context.cast::<Object>();
    unsafe {
        let changed = (*object).changed;
        loop {
            let mut guard = Guard::take(object);
            let state = guard.state();
            if state.pending != 0 {
                state.pending -= 1;
                state.active += 1;
                if state.pending != 0 || state.closed {
                    guard.notify()
                }
                drop(guard);
                invoke_callback(object, 0);
                continue;
            }
            if state.closed {
                guard.notify();
                break;
            }
            let arm = state.arm;
            let revision = state.revision;
            drop(guard);
            let Some(arm) = arm else {
                if WaitForSingleObject(changed, INFINITE) == u32::MAX {
                    break;
                }
                continue;
            };
            let timeout = arm.deadline.remaining();
            let result = if arm.handle == 0 {
                WaitForSingleObject(changed, timeout)
            } else {
                WaitForMultipleObjects(2, [changed, arm.handle].as_ptr(), 0, timeout)
            };
            if result == 0 {
                continue;
            }
            let mut guard = Guard::take(object);
            let state = guard.state();
            if state.closed || revision != state.revision {
                continue;
            }
            if result == TIMEOUT && arm.deadline.remaining() != 0 {
                continue;
            }
            if result != TIMEOUT && result != 1 {
                state.arm = None;
                continue;
            }
            state.arm = if let Callback::Registered(registration) = (*object).callback {
                registration.next()
            } else if arm.period == 0 {
                None
            } else {
                Some(Arm {
                    deadline: Deadline::Relative(
                        GetTickCount64().saturating_add(u64::from(arm.period)),
                    ),
                    ..arm
                })
            };
            state.active += 1;
            drop(guard);
            invoke_callback(object, if result == TIMEOUT { TIMEOUT } else { 0 });
        }
        if let Callback::Registered(r) = (*object).callback {
            CloseHandle(r.handle);
        }
        if matches!((*object).callback, Callback::Registered(_) | Callback::LegacyTimer(_)) {
            let completion = Guard::take(object).state().completion;
            if completion != 0 {
                SetEvent(completion);
                CloseHandle(completion);
            }
        }
        release(object);
    }
    0
}
/// Allocate an object holding its public reference. A nonzero `shared`
/// change event stays owned by the wait thread that supplied it.
unsafe fn allocate(callback: Callback, context: Opaque, shared: Handle) -> *mut Object {
    unsafe {
        let changed = if shared != 0 {
            shared
        } else {
            CreateEventW(ptr::null(), 0, 0, ptr::null())
        };
        if changed == 0 {
            return ptr::null_mut();
        }
        let object = HeapAlloc(GetProcessHeap(), 0, size_of::<Object>()).cast::<Object>();
        if object.is_null() {
            if shared == 0 {
                CloseHandle(changed);
            }
            SetLastError(8);
            return ptr::null_mut();
        }
        object.write(Object {
            callback,
            context,
            changed,
            owns_changed: shared == 0,
            owners: AtomicU32::new(1),
            lock: SrwLock { ptr: 0 },
            drained: ConditionVariable { ptr: 0 },
            state: State {
                completion: 0,
                closed: false,
                pending: 0,
                active: 0,
                workers: 0,
                arm: None,
                revision: 0,
            },
        });
        object
    }
}
unsafe fn create(
    callback: Option<Callback>,
    context: Opaque,
    environment: *const c_void,
) -> Opaque {
    unsafe {
        let Some(callback) = callback else {
            SetLastError(87);
            return ptr::null_mut();
        };
        if !environment.is_null() {
            SetLastError(50);
            return ptr::null_mut();
        }
        let object = allocate(callback, context, 0);
        if object.is_null() {
            return ptr::null_mut();
        }
        let workers = if matches!(callback, Callback::Work(_)) {
            2
        } else {
            1
        };
        for i in 0..workers {
            (*object).owners.fetch_add(1, Ordering::Relaxed);
            let thread = CreateThread(
                ptr::null(),
                0,
                Some(worker),
                object.cast(),
                0,
                ptr::null_mut(),
            );
            if thread == 0 {
                let error = GetLastError();
                release(object);
                // Throttle work to one worker if only one thread slot was available.
                if i != 0 {
                    break;
                }
                release(object);
                SetLastError(error);
                return ptr::null_mut();
            }
            Guard::take(object).state().workers += 1;
            CloseHandle(thread);
        }
        object.cast()
    }
}

unsafe fn arm(object: Opaque, arm: Option<Arm>) {
    let mut guard = unsafe { Guard::take(object.cast()) };
    let state = guard.state();
    state.revision = state.revision.wrapping_add(1);
    state.arm = arm;
    guard.notify()
}
unsafe fn close(pointer: Opaque) {
    let object = pointer.cast::<Object>();
    unsafe {
        let mut guard = Guard::take(object);
        guard.state().closed = true;
        guard.state().arm = None;
        guard.notify();
        drop(guard);
        release(object)
    }
}
unsafe fn drain(pointer: Opaque, cancel: i32) {
    let object = pointer.cast::<Object>();
    unsafe {
        let mut guard = Guard::take(object);
        if cancel != 0 {
            guard.state().pending = 0;
            WakeAllConditionVariable(&raw mut (*object).drained);
        }
        while guard.state().active != 0 || guard.state().pending != 0 {
            SleepConditionVariableSRW(
                &raw mut (*object).drained,
                &raw mut (*object).lock,
                INFINITE,
                0,
            );
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateThreadpoolWork(
    callback: Option<PoolCallback>,
    context: *mut c_void,
    environment: *const c_void,
) -> *mut c_void {
    unsafe { create(callback.map(Callback::Work), context, environment) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateThreadpoolWait(
    callback: Option<PoolWaitCallback>,
    context: *mut c_void,
    environment: *const c_void,
) -> *mut c_void {
    unsafe { create(callback.map(Callback::Wait), context, environment) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateThreadpoolTimer(
    callback: Option<PoolCallback>,
    context: *mut c_void,
    environment: *const c_void,
) -> *mut c_void {
    unsafe { create(callback.map(Callback::Timer), context, environment) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SubmitThreadpoolWork(work: *mut c_void) {
    let mut guard = unsafe { Guard::take(work.cast()) };
    let state = guard.state();
    if let Some(n) = state.pending.checked_add(1) {
        state.pending = n;
        guard.notify()
    } else {
        unsafe { SetLastError(8) }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadpoolWait(
    wait: *mut c_void,
    handle: Handle,
    timeout: *const FileTime,
) {
    unsafe {
        arm(
            wait,
            if handle == 0 {
                None
            } else {
                Some(Arm {
                    handle,
                    deadline: Deadline::from_filetime(timeout),
                    period: 0,
                })
            },
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadpoolTimer(
    timer: *mut c_void,
    due: *const FileTime,
    period: u32,
    window: u32,
) {
    // The permitted coalescing interval need not be used.
    let _ = window;
    unsafe {
        arm(
            timer,
            if due.is_null() {
                None
            } else {
                Some(Arm {
                    handle: 0,
                    deadline: Deadline::from_filetime(due),
                    period,
                })
            },
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseThreadpoolWork(work: *mut c_void) {
    unsafe { close(work) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseThreadpoolWait(wait: *mut c_void) {
    unsafe { close(wait) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseThreadpoolTimer(timer: *mut c_void) {
    unsafe { close(timer) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WaitForThreadpoolWaitCallbacks(wait: *mut c_void, cancel: i32) {
    unsafe { drain(wait, cancel) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WaitForThreadpoolWorkCallbacks(work: *mut c_void, cancel: i32) {
    unsafe { drain(work, cancel) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WaitForThreadpoolTimerCallbacks(timer: *mut c_void, cancel: i32) {
    unsafe { drain(timer, cancel) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeLibraryWhenCallbackReturns(
    instance: *mut c_void,
    module: Handle,
) {
    if instance.is_null() || module == 0 {
        unsafe { SetLastError(87) };
        return;
    }
    let instance = unsafe { &mut *instance.cast::<Instance>() };
    if instance.module != 0 {
        unsafe { SetLastError(87) };
        return;
    }
    instance.module = module;
}

// Work objects own dedicated workers. A callback can occupy one
// indefinitely only if another worker remains available on this object.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CallbackMayRunLong(token: Opaque) -> i32 {
    let Some(instance) = (unsafe { token.cast::<Instance>().as_mut() }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    if instance.long {
        unsafe { SetLastError(87) };
        return 0;
    }
    instance.long = true;
    let mut guard = unsafe { Guard::take(instance.object) };
    let state = guard.state();
    i32::from(!state.closed && state.active < state.workers)
}
// The default environment is the only supported scheduler. Never
// publish a pool handle when callbacks cannot be assigned to that pool.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateThreadpool(reserved: Opaque) -> Opaque {
    unsafe { SetLastError(if reserved.is_null() { 50 } else { 87 }) };
    ptr::null_mut()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseThreadpool(_pool: Opaque) {
    unsafe { SetLastError(6) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadpoolThreadMinimum(_pool: Opaque, _count: u32) -> i32 {
    unsafe { SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadpoolThreadMaximum(_pool: Opaque, _count: u32) {
    unsafe { SetLastError(6) }
}

// One pending invocation. Closing drops the public reference immediately.
// The worker drains the invocation and releases its own reference on exit.
unsafe fn once(callback: Option<Callback>, context: Opaque, environment: *const c_void) -> i32 {
    unsafe {
        let work = create(callback, context, environment);
        if work.is_null() {
            return 0;
        }
        SubmitThreadpoolWork(work);
        close(work);
        1
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TrySubmitThreadpoolCallback(
    callback: Option<unsafe extern "system" fn(Opaque, Opaque)>,
    context: Opaque,
    environment: *const c_void,
) -> i32 {
    unsafe { once(callback.map(Callback::Simple), context, environment) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueueUserWorkItem(
    callback: Option<unsafe extern "system" fn(Opaque) -> u32>,
    context: Opaque,
    flags: u32,
) -> i32 {
    // These callbacks already have a dedicated thread, including long-running work.
    if flags & !0x10 != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    unsafe { once(callback.map(Callback::LegacyWork), context, ptr::null()) }
}
