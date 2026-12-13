//! Process-local restart settings. DeadOS has no automatic relaunch service.
use crate::{AcquireSRWLockExclusive, Handle, ReleaseSRWLockExclusive};
use deados_bindings::SrwLock;

const INVALID: i32 = 0x80070057u32 as i32;
const MAX_COMMAND: usize = 1024;
#[derive(Clone, Copy)]
struct Settings {
    command: [u16; MAX_COMMAND],
    size: u32,
    flags: u32,
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut SETTINGS: Option<Settings> = None;

fn replace(value: Option<Settings>) {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        SETTINGS = value;
        ReleaseSRWLockExclusive(&raw mut LOCK);
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterApplicationRestart(command: *const u16, flags: u32) -> i32 {
    let mut entry = Settings {
        command: [0; MAX_COMMAND],
        size: 1,
        flags,
    };
    if !command.is_null() {
        for i in 0..MAX_COMMAND {
            let ch = unsafe { command.add(i).read() };
            entry.command[i] = ch;
            if ch == 0 {
                entry.size = (i + 1) as u32;
                break;
            }
        }
        if entry.command[MAX_COMMAND - 1] != 0 {
            return INVALID;
        }
    }
    replace(Some(entry));
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterApplicationRestart() -> i32 {
    replace(None);
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetApplicationRestartSettings(
    process: Handle,
    command: *mut u16,
    size: *mut u32,
    flags: *mut u32,
) -> i32 {
    if size.is_null() || process == 0 {
        return INVALID;
    }
    if process != Handle::MAX {
        return 0x80070032u32 as i32;
    }
    let capacity = unsafe { size.read() };
    if command.is_null() && capacity != 0 {
        return INVALID;
    }
    let snapshot = unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let value = SETTINGS;
        ReleaseSRWLockExclusive(&raw mut LOCK);
        value
    };
    let Some(settings) = snapshot else {
        return 0x80070490u32 as i32;
    };
    unsafe {
        size.write(settings.size);
        if !flags.is_null() {
            flags.write(settings.flags);
        }
        if !command.is_null() {
            if capacity < settings.size {
                if capacity > 0 {
                    command.write(0);
                }
                return 0x8007007au32 as i32;
            }
            command.copy_from_nonoverlapping(settings.command.as_ptr(), settings.size as usize);
        }
    }
    0
}
