//! User-mode callback lane for the process owner's module transactions.
//! Ordinary imported callers never receive a module before this work finishes.
use crate::{modules::request, ntdll::NtTerminateProcess};
use deados_abi::{ModuleInitialization, ModuleRequest, ModuleTls};
fn operation(operation: u32, flags: u32) -> Result<usize, u32> {
    request(ModuleRequest {
        operation,
        flags,
        ..ModuleRequest::default()
    })
}
fn reserved() -> usize {
    crate::arch::peb() as usize
}
fn tls_vector() -> *mut usize {
    crate::arch::teb_word(crate::arch::offsets::TEB_TLS_POINTER) as *mut usize
}
fn tls_module(ordinal: u32, module: u64) -> Result<Option<ModuleTls>, u32> {
    let mut tls = ModuleTls::default();
    request(ModuleRequest {
        operation: 13,
        ordinal,
        module,
        name: (&raw mut tls) as u64,
        ..ModuleRequest::default()
    }).map(|available| (available != 0).then_some(tls))
}
fn initialize_tls(primary: bool) -> Result<u32, u32> {
    let vector = tls_vector();
    if vector.is_null() {
        return Ok(0);
    }
    let mut index = 0;
    while let Some(tls) = tls_module(index, 0)? {
        let module = tls.module as usize;
        // Unloading a DLL leaves a hole. Later modules keep their indexes.
        if module == 0 {
            index += 1;
            continue;
        }
        // The layout is checked before mapping. The block is private to the
        // current thread, and its tail was zeroed by the VM owner.
        unsafe {
            let block = vector.cast::<u8>().add(tls.block_offset as usize);
            if tls.initialized != 0 {
                core::ptr::copy_nonoverlapping(
                    (module + tls.template_rva as usize) as *const u8,
                    block,
                    tls.initialized as usize,
                );
            }
            if primary {
                ((module + tls.index_rva as usize) as *mut u32).write_unaligned(index);
            }
            vector.add(index as usize).write(block as usize);
        }
        index += 1;
    }
    Ok(index)
}
fn tls_callbacks(tls: ModuleTls, reason: u32) {
    let module = tls.module as usize;
    let table = (module + tls.callbacks_rva as usize) as *const usize;
    for index in 0..tls.callback_count as usize {
        unsafe {
            let entry = table.add(index).read_unaligned();
            if entry == 0 {
                break;
            }
            let callback: unsafe extern "system" fn(usize, u32, usize) = core::mem::transmute(entry);
            callback(module, reason, 0);
        }
    }
}
/// New-thread initialization under the process loader: static TLS blocks,
/// then TLS callbacks and DLL_THREAD_ATTACH in load order, the executable's
/// TLS callbacks last. A thread created by a process-attach callback waits
/// here until the owner finishes.
pub(crate) fn attach_thread() -> Result<(), u32> {
    let due = operation(14, 0)? != 0;
    if !due {
        // No static TLS module is present. The kernel did not acquire the
        // loader transaction, so a concurrent load owns any new blocks.
        return Ok(());
    }
    let result = initialize_tls(false).and_then(|_| callbacks(false));
    operation(8, 0)?;
    result
}
/// ExitThread: TLS callbacks and DLL_THREAD_DETACH in reverse
/// initialization order, the executable's TLS callbacks last.
pub(crate) fn detach_thread() {
    crate::fls::detach();
    crate::winsock::detach();
    crate::ole::detach();
    // Exit inside the caller's own loader transaction skips the pass.
    if operation(14, 1) == Ok(1) {
        let _ = callbacks(true);
        let _ = operation(8, 0);
    }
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
        // The executable's initial TLS callback observes an unowned
        // loader critical section on AMD64 Windows build 26100.
        let initial_exe = call.reason == 1 && call.static_load != 0
            && call.module as usize == unsafe {
                crate::arch::peb().add(crate::arch::offsets::PEB_IMAGE_BASE).cast::<usize>().read()
            };
        let _lock = (!initial_exe).then(crate::loader_lists::enter);
        if !tls_vector().is_null() {
            if let Some(tls) = tls_module(0, call.module)? {
                tls_callbacks(tls, call.reason);
            }
        }
        let result = if call.entry == 0 {
            1
        } else {
            let callback: unsafe extern "system" fn(usize, u32, usize) -> i32 =
                unsafe { core::mem::transmute(call.entry as usize) };
            unsafe {
                callback(
                    call.module as usize,
                    call.reason,
                    if call.static_load != 0 { reserved() } else { 0 },
                )
            }
        };
        request(ModuleRequest {
            operation: 7,
            module: call.module,
            flags: u32::from(result != 0),
            ..ModuleRequest::default()
        })?;
        // Only DLL_PROCESS_ATTACH can fail; thread results are ignored.
        if call.reason == 1 && result == 0 {
            return Err(1114);
        }
    }
}
pub(crate) fn finish_loading() -> Result<(), u32> {
    let phase = operation(10, 0)?;
    if phase == 0 {
        return Ok(());
    }
    match crate::loader_lists::refresh().and_then(|_| callbacks(false)) {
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
            let _ = crate::loader_lists::refresh();
            crate::resources::collect_stale();
            Err(error)
        }
    }
}
pub(crate) fn finish_unloading() -> Result<(), u32> {
    callbacks(true)?;
    operation(8, 0)?;
    let _ = crate::loader_lists::refresh();
    crate::resources::collect_stale();
    Ok(())
}
pub(crate) fn shutdown() -> Result<(), u32> {
    crate::fls::detach();
    crate::winsock::detach();
    crate::ole::detach();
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
    crate::loader_lists::initialize_lock();
    crate::console::inherit();
    if initialize_tls(true).is_err() || finish_loading().is_err() {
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

// No side-by-side manifest resolver or activation stack yet. Never
// fabricate a context handle or cookie for an unresolved assembly.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateActCtxW(source: *const core::ffi::c_void) -> usize {
    unsafe { crate::SetLastError(if source.is_null() { 87 } else { 50 }) };
    usize::MAX
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ActivateActCtx(_ctx: usize, cookie: *mut usize) -> i32 {
    unsafe { crate::SetLastError(if cookie.is_null() { 87 } else { 50 }) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeactivateActCtx(flags: u32, _cookie: usize) -> i32 {
    unsafe { crate::SetLastError(if flags & !1 != 0 { 87 } else { 50 }) };
    0
}
