//! DbgHelp sessions own a path, never the caller's process handle. Only
//! local loaded images have symbols. No symbol server or PDB reader.
use super::{Handle, SetLastError, c_void};
use crate::{AcquireSRWLockExclusive, ReleaseSRWLockExclusive, modules, process};
use alloc::vec::Vec;
use core::{
    ptr,
    sync::atomic::{AtomicU32, Ordering},
};
use deados_bindings::SrwLock;
mod exports;
mod walk;

struct Session {
    key: Handle,
    path: Vec<u16>,
    images: bool,
}
static mut SESSIONS: [Option<Session>; 8] = [const { None }; 8];
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static OPTIONS: AtomicU32 = AtomicU32::new(0);

fn fail(e: u32) -> i32 {
    unsafe { SetLastError(e) };
    0
}
fn sessions<R>(f: impl FnOnce(&mut [Option<Session>]) -> R) -> R {
    // No loader operations or caller callbacks while the table is borrowed.
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let r = f(&mut *(&raw mut SESSIONS));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        r
    }
}
fn session<R>(key: Handle, f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    sessions(|all| all.iter_mut().flatten().find(|s| s.key == key).map(f))
}
fn local(h: Handle) -> bool {
    if h == usize::MAX {
        return true;
    }
    let pid = unsafe { crate::process_images::GetProcessId(h) };
    pid != 0 && pid == unsafe { crate::GetCurrentProcessId() }
}
fn module(h: Handle, pc: u64) -> Option<usize> {
    if session(h, |s| s.images) != Some(true) || !local(h) || usize::try_from(pc).is_err() {
        return None;
    }
    modules::request(deados_abi::ModuleRequest {
        operation: 11,
        name: pc,
        ..Default::default()
    })
    .ok()
    .filter(|&b| b != 0)
}
fn default_path() -> Result<Vec<u16>, u32> {
    let mut data = Vec::new();
    data.try_reserve_exact(32768).map_err(|_| 8u32)?;
    data.resize(32768, 0);
    let n = unsafe { process::GetCurrentDirectoryW(32768, data.as_mut_ptr()) } as usize;
    if n == 0 || n >= data.len() {
        return Err(206);
    }
    data.truncate(n + 1);
    Ok(data)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymInitialize(h: Handle, search: *const u8, invade: i32) -> i32 {
    if h == 0 || (invade != 0 && !local(h)) {
        return fail(6);
    }
    let path = if search.is_null() {
        default_path()
    } else {
        unsafe { crate::ansi::wide(search) }
    };
    let path = match path {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    sessions(|all| {
        if all.iter().flatten().any(|s| s.key == h) {
            return fail(87);
        }
        let Some(slot) = all.iter_mut().find(|s| s.is_none()) else {
            return fail(8);
        };
        *slot = Some(Session {
            key: h,
            path,
            images: invade != 0,
        });
        1
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymCleanup(h: Handle) -> i32 {
    let old = sessions(|all| {
        all.iter_mut()
            .find(|s| s.as_ref().is_some_and(|s| s.key == h))
            .and_then(Option::take)
    });
    if old.is_some() { 1 } else { fail(6) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymSetOptions(flags: u32) -> u32 {
    OPTIONS.store(flags, Ordering::Relaxed);
    flags
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymGetOptions() -> u32 {
    OPTIONS.load(Ordering::Relaxed)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymSetSearchPathW(h: Handle, path: *const u16) -> i32 {
    let next = if path.is_null() {
        match default_path() {
            Ok(v) => v,
            Err(e) => return fail(e),
        }
    } else {
        let Some(s) = (unsafe { process::units(path, 32767) }) else {
            return fail(206);
        };
        let mut next = Vec::new();
        if next.try_reserve_exact(s.len() + 1).is_err() {
            return fail(8);
        }
        next.extend_from_slice(s);
        next.push(0);
        next
    };
    if session(h, |s| core::mem::replace(&mut s.path, next)).is_some() {
        1
    } else {
        fail(6)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymGetSearchPathW(h: Handle, out: *mut u16, n: u32) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    session(h, |s| {
        if (n as usize) < s.path.len() {
            return fail(122);
        }
        unsafe { ptr::copy_nonoverlapping(s.path.as_ptr(), out, s.path.len()) };
        1
    })
    .unwrap_or_else(|| fail(6))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymGetModuleBase64(h: Handle, pc: u64) -> u64 {
    module(h, pc).map_or_else(|| fail(126) as u64, |b| b as u64)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymFunctionTableAccess64(h: Handle, pc: u64) -> *mut c_void {
    if module(h, pc).is_none() {
        return ptr::null_mut();
    }
    #[cfg(target_arch = "x86_64")]
    {
        unsafe {
            crate::unwind::RtlLookupFunctionEntry(pc, ptr::null_mut(), ptr::null_mut()).cast()
        }
    }
    #[cfg(target_arch = "x86")]
    {
        ptr::null_mut()
    } // No FPO metadata provider.
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymGetLineFromAddr64(
    h: Handle,
    _pc: u64,
    _delta: *mut u32,
    _line: *mut c_void,
) -> i32 {
    if session(h, |_| ()).is_none() {
        return fail(6);
    }
    fail(1168)
}

// Callback paths come from an owned module record. Do not retain loader
// references or the DbgHelp session lock across application callbacks.
type LoadedCallback = unsafe extern "system" fn(*const u16, u64, u32, *mut c_void) -> i32;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumerateLoadedModulesW64(
    h: Handle,
    callback: Option<LoadedCallback>,
    context: *mut c_void,
) -> i32 {
    let Some(call) = callback else {
        return fail(87);
    };
    if !local(h) {
        return fail(6);
    }
    let mut bases = [0usize; deados_abi::PROCESS_MODULE_CAPACITY];
    let mut needed = 0;
    if unsafe {
        crate::process_images::K32EnumProcessModules(
            h,
            bases.as_mut_ptr(),
            core::mem::size_of_val(&bases) as u32,
            &mut needed,
        )
    } == 0
    {
        return 0;
    }
    let Some(list) = bases.get(..needed as usize / size_of::<Handle>()) else {
        return fail(299);
    };
    for &base in list {
        let entry = match crate::process_images::image(15, crate::arch::signed(h), base) {
            Ok(v) => v,
            Err(e) => return fail(e),
        };
        if !entry.path.contains(&0) {
            return fail(206);
        }
        if unsafe { call(entry.path.as_ptr(), entry.base, entry.bytes, context) } == 0 {
            break;
        }
    }
    1
}

// The symbol reader has no file certificate table editor.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageAddCertificate(
    _file: Handle,
    _certificate: *const c_void,
    _index: *mut u32,
) -> i32 {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageRemoveCertificate(_file: Handle, _index: u32) -> i32 {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageEnumerateCertificates(
    _file: Handle,
    _filter: u16,
    _count: *mut u32,
    _indices: *mut u32,
    _capacity: u32,
) -> i32 {
    unsafe { SetLastError(50) };
    0
}
