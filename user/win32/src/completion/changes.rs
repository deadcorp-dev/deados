//! A waitable manual-reset event fronts a directory and an outstanding
//! OVERLAPPED request. Keep the kernel's output addresses stable on rearm.
use super::{CancelIoEx, Overlapped, ReadDirectoryChangesW, fail};
use crate::*;
use core::ptr;
use deados_bindings::SrwLock;
struct Watch {
    directory: Handle,
    tree: i32,
    filter: u32,
    io: Overlapped,
    buffer: [u32; 256],
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut WATCHES: [Option<Watch>; 32] = [const { None }; 32];
fn locked<T>(f: impl FnOnce(&mut [Option<Watch>]) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut WATCHES));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}
impl Watch {
    fn begin(&mut self) -> i32 {
        unsafe {
            if ResetEvent(self.io.event as usize) == 0 {
                return 0;
            }
            ReadDirectoryChangesW(
                self.directory,
                self.buffer.as_mut_ptr().cast(),
                size_of_val(&self.buffer) as u32,
                self.tree,
                self.filter,
                ptr::null_mut(),
                &raw mut self.io,
                ptr::null(),
            )
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindFirstChangeNotificationA(
    path: *const u8,
    tree: i32,
    filter: u32,
) -> Handle {
    match unsafe { ansi::wide(path) } {
        Ok(name) => unsafe { FindFirstChangeNotificationW(ansi::optional(&name), tree, filter) },
        Err(e) => {
            fail(e);
            Handle::MAX
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindFirstChangeNotificationW(
    path: *const u16,
    tree: i32,
    filter: u32,
) -> Handle {
    if path.is_null() || filter == 0 {
        fail(87);
        return Handle::MAX;
    }
    unsafe {
        let dir = CreateFileW(path, 1, 7, ptr::null(), 3, 0x42000000, 0);
        if dir == Handle::MAX {
            return dir;
        }
        let event = CreateEventW(ptr::null(), 1, 0, ptr::null());
        let result = if event == 0 {
            Err(GetLastError())
        } else {
            locked(|slots| {
                let slot = slots.iter_mut().find(|s| s.is_none()).ok_or(8u32)?;
                let watch = slot.insert(Watch {
                    directory: dir,
                    tree,
                    filter,
                    io: Overlapped {
                        event: event as *mut _,
                        ..Default::default()
                    },
                    buffer: [0; 256],
                });
                if watch.begin() == 0 {
                    *slot = None;
                    return Err(GetLastError());
                }
                Ok(event)
            })
        };
        result.unwrap_or_else(|e| {
            if event != 0 {
                CloseHandle(event);
            }
            CloseHandle(dir);
            fail(e);
            Handle::MAX
        })
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindNextChangeNotification(event: Handle) -> i32 {
    locked(|slots| {
        let Some(w) = slots
            .iter_mut()
            .flatten()
            .find(|w| w.io.event as usize == event)
        else {
            return fail(6);
        };
        if unsafe { WaitForSingleObject(event, 0) } != 0 {
            return fail(996);
        }
        w.begin()
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindCloseChangeNotification(event: Handle) -> i32 {
    locked(|slots| {
        let Some(slot) = slots
            .iter_mut()
            .find(|s| s.as_ref().is_some_and(|w| w.io.event as usize == event))
        else {
            return fail(6);
        };
        let w = slot.as_mut().unwrap();
        unsafe {
            // The completion service finishes cancellation before returning.
            if CancelIoEx(w.directory, &raw mut w.io) == 0 && GetLastError() != 1168 {
                return 0;
            }
            if CloseHandle(w.directory) == 0 {
                return 0;
            }
            *slot = None;
            CloseHandle(event)
        }
    })
}
