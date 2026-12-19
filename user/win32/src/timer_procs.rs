//! TIMERPROC callbacks of SetTimer, by window and timer ID. The session
//! queues WM_TIMER without them; retrieval puts the callback in lParam and
//! DispatchMessage calls only a callback some timer of this process uses.
use crate::*;
use deados_bindings::SrwLock;

const SLOTS: usize = 128;
#[derive(Clone, Copy)]
struct Entry {
    window: usize,
    id: usize,
    callback: usize,
}
static mut ENTRIES: [Option<Entry>; SLOTS] = [None; SLOTS];
static mut LOCK: SrwLock = SrwLock { ptr: 0 };

fn with<T>(f: impl FnOnce(&mut [Option<Entry>; SLOTS]) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let value = f(&mut *(&raw mut ENTRIES));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        value
    }
}

/// Records or, with no callback, forgets the callback of a timer. Fails
/// only when every slot holds a timer of a live window or of a thread.
pub(crate) fn set(window: usize, id: usize, callback: usize) -> bool {
    if store(window, id, callback) {
        return true;
    }
    // Timers of destroyed windows are gone from the session.
    let windows = with(|entries| entries.map(|e| e.map_or(0, |e| e.window)));
    let dead = windows.map(|w| w != 0 && unsafe { IsWindow(w as Handle) } == 0);
    with(|entries| {
        for ((entry, window), dead) in entries.iter_mut().zip(windows).zip(dead) {
            if dead && entry.is_some_and(|e| e.window == window) {
                *entry = None;
            }
        }
    });
    store(window, id, callback)
}
fn store(window: usize, id: usize, callback: usize) -> bool {
    with(|entries| {
        let entry = (callback != 0).then_some(Entry {
            window,
            id,
            callback,
        });
        if let Some(slot) = entries
            .iter_mut()
            .find(|e| e.is_some_and(|e| e.window == window && e.id == id))
        {
            *slot = entry;
            return true;
        }
        if entry.is_none() {
            return true;
        }
        match entries.iter_mut().find(|e| e.is_none()) {
            Some(slot) => {
                *slot = entry;
                true
            }
            None => false,
        }
    })
}

pub(crate) fn get(window: usize, id: usize) -> usize {
    with(|entries| {
        entries
            .iter()
            .flatten()
            .find(|e| e.window == window && e.id == id)
            .map_or(0, |e| e.callback)
    })
}

pub(crate) fn registered(callback: usize) -> bool {
    callback != 0 && with(|entries| entries.iter().flatten().any(|e| e.callback == callback))
}
