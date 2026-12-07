//! User-mode callback lane for the process owner's module transactions.
//! Ordinary imported callers never receive a module before this work finishes.
use crate::{modules::request, ntdll::NtTerminateProcess};
use core::arch::asm;
use deados_abi::{ModuleInitialization, ModuleRequest};
fn operation(operation: u32, flags: u32) -> Result<usize, u32> {
    request(ModuleRequest {
        operation,
        flags,
        ..ModuleRequest::default()
    })
}
fn reserved() -> usize {
    let peb: usize;
    unsafe {
        asm!("mov {}, gs:[0x60]",out(reg)peb,options(nostack,readonly,preserves_flags));
    }
    peb
}
fn callbacks(detach: bool) -> Result<(), u32> {
    loop {
        let mut call = ModuleInitialization::default();
        let next = request(ModuleRequest {
            operation: 6,
            flags: u32::from(detach),
            name: (&raw mut call) as u64,
            ..ModuleRequest::default()
        })?;
        if next == 0 {
            return Ok(());
        }
        let callback: unsafe extern "system" fn(usize, u32, usize) -> i32 =
            unsafe { core::mem::transmute(call.entry as usize) };
        let result = unsafe {
            callback(
                call.module as usize,
                call.reason,
                if call.static_load != 0 { reserved() } else { 0 },
            )
        };
        request(ModuleRequest {
            operation: 7,
            module: call.module,
            flags: u32::from(result != 0),
            ..ModuleRequest::default()
        })?;
        if !detach && result == 0 {
            return Err(1114);
        }
    }
}
pub(crate) fn finish_loading() -> Result<(), u32> {
    let phase = operation(10, 0)?;
    if phase == 0 {
        return Ok(());
    }
    match callbacks(false) {
        Ok(()) => {
            operation(8, 0)?;
            Ok(())
        }
        Err(error) => {
            // A failed static process attach aborts startup without a detach
            // pass. This differs from a failed dynamic LoadLibrary call.
            if phase == 1 {
                return Err(error);
            }
            operation(8, 1)?;
            callbacks(true)?;
            operation(8, 0)?;
            crate::resources::collect_stale();
            Err(error)
        }
    }
}
pub(crate) fn finish_unloading() -> Result<(), u32> {
    callbacks(true)?;
    operation(8, 0)?;
    crate::resources::collect_stale();
    Ok(())
}
pub(crate) fn shutdown() -> Result<(), u32> {
    operation(9, 0)?;
    finish_unloading()
}
fn terminate(status: u32) -> ! {
    unsafe { NtTerminateProcess(usize::MAX, status as i32) };
    loop {
        core::hint::spin_loop();
    }
}
/// Owned NTDLL bootstrap contract. This entry has no application-specific
/// dispatch and reads the executable entry from checked module metadata.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeadosProcessStart() -> ! {
    if finish_loading().is_err() {
        terminate(0xc0000142);
    }
    let result = (|| -> Result<usize, u32> {
        let module = request(ModuleRequest {
            operation: 0,
            ..ModuleRequest::default()
        })?;
        request(ModuleRequest {
            operation: 5,
            module: module as u64,
            ordinal: 17,
            ..ModuleRequest::default()
        })
    })();
    let entry = match result {
        Ok(entry) if entry != 0 => entry,
        _ => unsafe { crate::ExitProcess(0xc000007b) },
    };
    let start: unsafe extern "system" fn() -> u32 = unsafe { core::mem::transmute(entry) };
    let status = unsafe { start() };
    unsafe { crate::ExitProcess(status) }
}
