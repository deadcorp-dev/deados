//! A queue wait gates later jobs. A null event instead asks for a
//! blocking CPU wait. Only the latter may sleep outside the scheduler.
use super::*;

struct Event(Handle);
impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            crate::CloseHandle(self.0);
        }
    }
}

#[repr(C)]
pub(super) struct Fence {
    header: Header,
    pub(super) value: u64,
    events: Vec<(u64, Event)>,
}

pub(super) unsafe extern "system" fn create(
    d: *mut Device,
    initial: u64,
    flags: u32,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if flags != 0 {
        return UNSUPPORTED;
    }
    let _guard = lock();
    unsafe {
        let hr = validate(d, FENCE, iid, out);
        if hr != 0 {
            return hr;
        }
        if (*d).fences.try_reserve(1).is_err() {
            return MEMORY;
        }
        let hr = publish(
            Fence {
                header: Header::new(d, FENCE, &FENCE_TABLE),
                value: initial,
                events: Vec::new(),
            },
            out,
        );
        if hr == 0 {
            (*d).fences.push(out.read().cast());
        }
        hr
    }
}
pub(super) unsafe extern "system" fn value(f: *mut Fence) -> u64 {
    let _guard = lock();
    unsafe { (*f).value }
}

pub(super) unsafe fn complete(f: *mut Fence, n: u64) {
    unsafe {
        // A CPU signal can rewind a fence. Already fired events are
        // one-shot and must not fire again on the next crossing.
        (*f).value = n;
        (*f).events.retain(|(threshold, event)| {
            if *threshold > n {
                return true;
            }
            crate::SetEvent(event.0);
            false
        });
    }
}
pub(super) unsafe extern "system" fn signal(f: *mut Fence, n: u64) -> i32 {
    let _guard = lock();
    unsafe {
        let d = (*f).header.owner;
        if (*d).failure != 0 {
            return REMOVED;
        }
        complete(f, n);
        commands::drain(d)
    }
}

pub(super) unsafe extern "system" fn on_completion(f: *mut Fence, n: u64, handle: Handle) -> i32 {
    let wait;
    {
        let _guard = lock();
        unsafe {
            if (*f).value >= n {
                return if handle == 0 || crate::SetEvent(handle) != 0 {
                    0
                } else {
                    ARG
                };
            }
            if (*f).events.try_reserve(1).is_err() {
                return MEMORY;
            }
            wait = if handle == 0 {
                let h = crate::CreateEventW(ptr::null(), 0, 0, ptr::null());
                if h == 0 {
                    return MEMORY;
                }
                Some(Event(h))
            } else {
                None
            };
            // Retain a handle to the object rather than a numeric value
            // that can be closed and reused before the signal arrives.
            let h = wait.as_ref().map_or(handle, |e| e.0);
            let process = crate::GetCurrentProcess();
            let mut owned = 0;
            if crate::DuplicateHandle(process, h, process, &mut owned, 0, 0, 2) == 0 {
                return ARG;
            }
            (*f).events.push((n, Event(owned)));
        }
    }
    if let Some(e) = wait
        && unsafe { crate::WaitForSingleObject(e.0, u32::MAX) } != 0
    {
        return FAIL;
    }
    0
}
