//! Selected Win32 process APIs over actual per-process PEB/TEB and parameters.
use crate::arch::{ProcessParameters, parameters};
use crate::{ProcessInformation, SetLastError, StartupInfo, native};
use core::{ffi::c_void, mem::offset_of, ptr, slice};
use deados_parameters::environment::{Block, View};
// Publish a single process-lifetime ANSI view. Concurrent first callers
// release their losing allocations before returning the published pointer.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCommandLineA() -> *mut u8 {
    use core::sync::atomic::{AtomicPtr, Ordering};
    static COMMAND: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());
    let existing = COMMAND.load(Ordering::Acquire);
    if !existing.is_null() {
        return existing;
    }
    unsafe {
        let source = GetCommandLineW();
        let convert = |out, len| {
            crate::WideCharToMultiByte(0, 0, source, -1, out, len, ptr::null(), ptr::null_mut())
        };
        let length = convert(ptr::null_mut(), 0);
        if length <= 0 {
            return ptr::null_mut();
        }
        let heap = crate::GetProcessHeap();
        let text = crate::HeapAlloc(heap, 0, length as usize).cast::<u8>();
        if text.is_null() {
            SetLastError(8);
            return text;
        }
        if convert(text, length) != length {
            crate::HeapFree(heap, 0, text.cast());
            return ptr::null_mut();
        }
        match COMMAND.compare_exchange(ptr::null_mut(), text, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => text,
            Err(other) => {
                crate::HeapFree(heap, 0, text.cast());
                other
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AreFileApisANSI() -> i32 {
    1
}

fn standard_offset(kind: u32) -> Option<usize> {
    match kind as i32 {
        -10 => Some(offset_of!(ProcessParameters, input)),
        -11 => Some(offset_of!(ProcessParameters, output)),
        -12 => Some(offset_of!(ProcessParameters, error)),
        _ => None,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetStdHandle(kind: u32) -> crate::Handle {
    let Some(offset) = standard_offset(kind) else {
        unsafe { SetLastError(87) };
        return usize::MAX;
    };
    unsafe {
        parameters()
            .cast::<u8>()
            .add(offset)
            .cast::<crate::Handle>()
            .read()
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetStdHandle(kind: u32, handle: crate::Handle) -> i32 {
    let Some(offset) = standard_offset(kind) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    // Like Win32, this stores a value without duplicating/closing it. The file
    // API validates actual handle rights when the stream is subsequently used.
    unsafe {
        parameters()
            .cast::<u8>()
            .add(offset)
            .cast::<crate::Handle>()
            .write(handle)
    };
    1
}
unsafe fn environment() -> Option<View<'static>> {
    unsafe {
        let parameters = parameters();
        let address = (*parameters).environment.cast_const();
        let bytes = (*parameters).environment_size;
        if address.is_null() || bytes < 4 || bytes > 8192 || bytes % 2 != 0 {
            return None;
        }
        View::parse(slice::from_raw_parts(address, bytes / 2)).ok()
    }
}
pub(crate) unsafe fn units<'a>(address: *const u16, maximum: usize) -> Option<&'a [u16]> {
    unsafe {
        if address.is_null() {
            return None;
        }
        for count in 0..=maximum {
            if *address.add(count) == 0 {
                return Some(slice::from_raw_parts(address, count));
            }
        }
        None
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCommandLineW() -> *mut u16 {
    unsafe { (*parameters()).command.buffer }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentProcess() -> crate::Handle {
    usize::MAX
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TerminateProcess(process: crate::Handle, code: u32) -> i32 {
    let status = unsafe { crate::ntdll::NtTerminateProcess(process, code as i32) };
    if status < 0 {
        unsafe {
            SetLastError(crate::files::status_error(status));
        }
        0
    } else {
        1
    }
}

pub(crate) fn startup_show(request: i32) -> i32 {
    use core::sync::atomic::{AtomicBool, Ordering};
    static FIRST: AtomicBool = AtomicBool::new(true);
    let params = unsafe { &*parameters() };
    if params.window[7] & 1 != 0 && (FIRST.swap(false, Ordering::Relaxed) || request == 10) {
        params.window[8] as i32
    } else {
        request
    }
}

/// Copy the actual startup metadata retained in this process's parameters.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetStartupInfoW(output: *mut StartupInfo) {
    unsafe {
        if output.is_null() {
            SetLastError(87);
            return;
        }
        let p = &*parameters();
        let mut value: StartupInfo = core::mem::zeroed();
        value.size = core::mem::size_of::<StartupInfo>() as u32;
        value.desktop = p.desktop.buffer;
        value.title = p.title.buffer;
        value.x = p.window[0];
        value.y = p.window[1];
        value.width = p.window[2];
        value.height = p.window[3];
        value.x_count = p.window[4];
        value.y_count = p.window[5];
        value.fill = p.window[6];
        value.flags = p.window[7];
        value.show = p.window[8] as u16;
        value.reserved_bytes = p.runtime.length;
        value.reserved_data = p.runtime.buffer.cast();
        value.input = p.input;
        value.output = p.output;
        value.error = p.error;
        output.write(value);
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Sleep(milliseconds: u32) {
    unsafe {
        if milliseconds == 0 {
            crate::ntdll::invoke(0x46, 0, 0, 0, 0, 0, 0);
            return;
        }
        // A running process cannot become signaled while this thread survives.
        // Its non-alertable wait gives the scheduler the requested delay, or
        // waits indefinitely until external process termination removes it.
        let ticks = -i64::from(milliseconds) * 10000;
        let timeout = if milliseconds == u32::MAX {
            ptr::null()
        } else {
            &raw const ticks
        };
        let status = crate::ntdll::NtWaitForSingleObject(GetCurrentProcess(), 0, timeout);
        if status < 0 {
            SetLastError(crate::files::status_error(status));
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentProcessId() -> u32 {
    crate::arch::teb_u32(crate::arch::offsets::TEB_PROCESS_ID)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentThreadId() -> u32 {
    crate::arch::teb_u32(crate::arch::offsets::TEB_THREAD_ID)
}
/// The native start boundary invokes the application's entry and routes a
/// normal return through the thread exit path instead of terminating the process.
unsafe extern "system" fn thread_start(
    entry: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32,
    parameter: *mut core::ffi::c_void,
) -> ! {
    if crate::loader::attach_thread().is_err() {
        terminate_thread(0xc0000142);
    }
    let status = crate::synchronization::run_user_apcs();
    if status < 0 {
        terminate_thread(status as u32);
    }
    unsafe { ExitThread(entry(parameter)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateThread(
    attributes: *const core::ffi::c_void,
    stack_bytes: usize,
    entry: Option<unsafe extern "system" fn(*mut core::ffi::c_void) -> u32>,
    parameter: *mut core::ffi::c_void,
    flags: u32,
    tid: *mut u32,
) -> crate::Handle {
    unsafe { create_local_thread(attributes, stack_bytes, entry, parameter, flags, tid, 0) }
}

unsafe fn create_local_thread(
    attributes: *const core::ffi::c_void,
    stack_bytes: usize,
    entry: Option<unsafe extern "system" fn(*mut core::ffi::c_void) -> u32>,
    parameter: *mut core::ffi::c_void,
    flags: u32,
    tid: *mut u32,
    mask: usize,
) -> crate::Handle {
    unsafe {
        if !attributes.is_null() {
            SetLastError(50);
            return 0;
        }
        let Some(entry) = entry else {
            SetLastError(87);
            return 0;
        };
        let request = deados_abi::ThreadStart {
            wrapper: thread_start as *const () as u64,
            entry: entry as *const () as u64,
            parameter: parameter as u64,
            stack_bytes: stack_bytes as u64,
            flags: u64::from(flags),
            tid: tid as u64,
        };
        let result = crate::ntdll::invoke(
            deados_abi::THREAD_SERVICE,
            0,
            (&raw const request) as u64,
            mask as u64,
            0,
            0,
            0,
        );
        if result < 0 {
            SetLastError(crate::files::status_error(result));
            0
        } else {
            result as crate::Handle
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExitThread(status: u32) -> ! {
    unsafe { crate::window::detach_thread() };
    crate::graphics_api::detach_thread();
    crate::loader::detach_thread();
    terminate_thread(status)
}

fn terminate_thread(status: u32) -> ! {
    unsafe {
        crate::ntdll::invoke(deados_abi::THREAD_SERVICE, 1, u64::from(status), 0, 0, 0, 0);
        // A successful termination cannot return to this thread.
        core::arch::asm!("ud2", options(noreturn));
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentThread() -> crate::Handle {
    usize::MAX - 1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetExitCodeThread(thread: crate::Handle, output: *mut u32) -> i32 {
    unsafe {
        if output.is_null() {
            SetLastError(87);
            return 0;
        }
        let status = crate::ntdll::invoke(
            deados_abi::THREAD_SERVICE,
            2,
            crate::arch::signed(thread),
            output as u64,
            0,
            0,
            0,
        );
        if status < 0 {
            SetLastError(crate::files::status_error(status));
            0
        } else {
            1
        }
    }
}

fn thread_result(status: i32) -> u32 {
    if status < 0 {
        unsafe {
            SetLastError(crate::files::status_error(status));
        }
        u32::MAX
    } else {
        status as u32
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SuspendThread(thread: crate::Handle) -> u32 {
    thread_result(unsafe {
        crate::ntdll::invoke(deados_abi::THREAD_SERVICE, 9, thread as u64, 0, 0, 0, 0)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ResumeThread(thread: crate::Handle) -> u32 {
    thread_result(unsafe {
        crate::ntdll::invoke(deados_abi::THREAD_SERVICE, 10, thread as u64, 0, 0, 0, 0)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPriorityClass(process: crate::Handle) -> u32 {
    let class = thread_result(unsafe {
        crate::ntdll::invoke(
            deados_abi::THREAD_SERVICE,
            14,
            crate::arch::signed(process),
            0,
            0,
            0,
            0,
        )
    });
    if class == u32::MAX { 0 } else { class }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetPriorityClass(process: crate::Handle, class: u32) -> i32 {
    i32::from(
        thread_result(unsafe {
            crate::ntdll::invoke(
                deados_abi::THREAD_SERVICE,
                15,
                crate::arch::signed(process),
                u64::from(class),
                0,
                0,
                0,
            )
        }) != u32::MAX,
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThreadPriority(thread: crate::Handle) -> i32 {
    let mut priority = 0i32;
    let result = thread_result(unsafe {
        crate::ntdll::invoke(
            deados_abi::THREAD_SERVICE,
            11,
            crate::arch::signed(thread),
            (&raw mut priority) as u64,
            0,
            0,
            0,
        )
    });
    if result == u32::MAX {
        i32::MAX
    } else {
        priority
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadPriority(thread: crate::Handle, priority: i32) -> i32 {
    i32::from(
        thread_result(unsafe {
            crate::ntdll::invoke(
                deados_abi::THREAD_SERVICE,
                12,
                crate::arch::signed(thread),
                priority as u32 as u64,
                0,
                0,
                0,
            )
        }) != u32::MAX,
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TlsAlloc() -> u32 {
    thread_result(unsafe { crate::ntdll::invoke(deados_abi::THREAD_SERVICE, 5, 0, 0, 0, 0, 0) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TlsFree(index: u32) -> i32 {
    i32::from(
        thread_result(unsafe {
            crate::ntdll::invoke(deados_abi::THREAD_SERVICE, 6, u64::from(index), 0, 0, 0, 0)
        }) != u32::MAX,
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TlsGetValue(index: u32) -> *mut core::ffi::c_void {
    let mut value = 0u64;
    let result = thread_result(unsafe {
        crate::ntdll::invoke(
            deados_abi::THREAD_SERVICE,
            7,
            u64::from(index),
            (&raw mut value) as u64,
            0,
            0,
            0,
        )
    });
    if result == u32::MAX {
        ptr::null_mut()
    } else {
        unsafe {
            SetLastError(0);
        }
        value as *mut core::ffi::c_void
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TlsSetValue(index: u32, value: *mut core::ffi::c_void) -> i32 {
    i32::from(
        thread_result(unsafe {
            crate::ntdll::invoke(
                deados_abi::THREAD_SERVICE,
                8,
                u64::from(index),
                value as u64,
                0,
                0,
                0,
            )
        }) != u32::MAX,
    )
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetEnvironmentVariableW(
    name: *const u16,
    output: *mut u16,
    capacity: u32,
) -> u32 {
    unsafe {
        let Some(name) = units(name, 32766) else {
            SetLastError(87);
            return 0;
        };
        let Some(value) = environment().and_then(|block| block.get(name)) else {
            SetLastError(203);
            return 0;
        };
        if capacity as usize <= value.len() {
            return (value.len() + 1) as u32;
        }
        if output.is_null() {
            SetLastError(87);
            return 0;
        }
        ptr::copy(value.as_ptr(), output, value.len());
        *output.add(value.len()) = 0;
        value.len() as u32
    }
}

/// A separate process-heap copy remains valid across environment mutations.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetEnvironmentStringsW() -> *mut u16 {
    unsafe {
        let Some(block) = environment() else {
            SetLastError(10);
            return ptr::null_mut();
        };
        let units = block.units();
        let result = crate::HeapAlloc(crate::GetProcessHeap(), 0, units.len() * 2).cast::<u16>();
        if result.is_null() {
            SetLastError(8);
            return result;
        }
        ptr::copy_nonoverlapping(units.as_ptr(), result, units.len());
        result
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeEnvironmentStringsW(block: *mut u16) -> i32 {
    unsafe {
        if block.is_null() {
            SetLastError(87);
            return 0;
        }
        crate::HeapFree(crate::GetProcessHeap(), 0, block.cast())
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetExitCodeProcess(process: crate::Handle, output: *mut u32) -> i32 {
    unsafe {
        if output.is_null() {
            SetLastError(87);
            return 0;
        }
        let mut information = [0u64; 6];
        let status = crate::ntdll::NtQueryInformationProcess(
            process,
            0,
            information.as_mut_ptr().cast(),
            48,
            ptr::null_mut(),
        );
        if status < 0 {
            SetLastError(crate::files::status_error(status));
            return 0;
        }
        *output = information[0] as u32;
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WaitForSingleObject(handle: crate::Handle, milliseconds: u32) -> u32 {
    unsafe { WaitForSingleObjectEx(handle, milliseconds, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WaitForSingleObjectEx(
    handle: crate::Handle,
    milliseconds: u32,
    alertable: i32,
) -> u32 {
    unsafe {
        let ticks = -i64::from(milliseconds) * 10000;
        let timeout = if milliseconds == u32::MAX {
            ptr::null()
        } else {
            &raw const ticks
        };
        let status = crate::ntdll::NtWaitForSingleObject(handle, u8::from(alertable != 0), timeout);
        if status < 0 {
            SetLastError(crate::files::status_error(status));
            return u32::MAX;
        }
        status as u32
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32 {
    unsafe {
        let Some(name) = units(name, 32766) else {
            SetLastError(87);
            return 0;
        };
        let value = if value.is_null() {
            None
        } else {
            let Some(value) = units(value, 4095) else {
                SetLastError(203);
                return 0;
            };
            Some(value)
        };
        let Some(view) = environment() else {
            SetLastError(10);
            return 0;
        };
        let mut block = match Block::<4096>::from_units(view.units()) {
            Ok(block) => block,
            Err(_) => {
                SetLastError(10);
                return 0;
            }
        };
        if let Err(error) = block.set(name, value) {
            SetLastError(match error {
                deados_parameters::environment::Error::Capacity => 8,
                _ => 87,
            });
            return 0;
        }
        let parameters = parameters();
        let destination = (*parameters).environment;
        let units = block.view().units();
        ptr::copy_nonoverlapping(units.as_ptr(), destination, units.len());
        (*parameters).environment_size = units.len() * 2;
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExpandEnvironmentStringsW(
    source: *const u16,
    output: *mut u16,
    capacity: u32,
) -> u32 {
    unsafe {
        let Some(source) = units(source, 32766) else {
            SetLastError(87);
            return 0;
        };
        let Some(view) = environment() else {
            SetLastError(10);
            return 0;
        };
        let Some(needed) = view
            .expanded_len(source)
            .ok()
            .and_then(|n| n.checked_add(1))
            .filter(|n| *n <= u32::MAX as usize)
        else {
            SetLastError(8);
            return 0;
        };
        if (capacity as usize) < needed {
            return needed as u32;
        }
        if output.is_null() {
            SetLastError(87);
            return 0;
        }
        let a = source.as_ptr() as usize;
        let b = output as usize;
        if a < b.saturating_add(needed * 2) && b < a.saturating_add((source.len() + 1) * 2) {
            SetLastError(87);
            return 0;
        }
        let destination = slice::from_raw_parts_mut(output, needed);
        view.expand(source, &mut destination[..needed - 1]).unwrap();
        destination[needed - 1] = 0;
        needed as u32
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentDirectoryW(capacity: u32, output: *mut u16) -> u32 {
    unsafe {
        let current = (*parameters()).current.path;
        let count = usize::from(current.length) / 2;
        let address = current.buffer.cast_const();
        let directory = slice::from_raw_parts(address, count);
        let count = if count > 3 && directory.last() == Some(&92) {
            count - 1
        } else {
            count
        };
        if capacity as usize <= count {
            return (count + 1) as u32;
        }
        if output.is_null() {
            SetLastError(87);
            return 0;
        }
        ptr::copy(address, output, count);
        *output.add(count) = 0;
        count as u32
    }
}
/// A NULL name fails with ERROR_INVALID_PARAMETER and a name of MAX_PATH or
/// more units with ERROR_FILENAME_EXCED_RANGE.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCurrentDirectoryW(name: *const u16) -> i32 {
    unsafe {
        if name.is_null() {
            SetLastError(87);
            return 0;
        }
        let Some(input) = units(name, 259) else {
            SetLastError(206);
            return 0;
        };
        let mut current = [0u16; 260];
        let len = GetCurrentDirectoryW(260, current.as_mut_ptr()) as usize;
        if len == 0 || len >= 260 {
            SetLastError(3);
            return 0;
        }
        let mut next = [0u16; 260];
        let mut count = match deados_filename::path::absolute(input, &current[..len], &mut next) {
            Ok(n) => n,
            Err(e) => {
                SetLastError(e);
                return 0;
            }
        };
        next[count] = 0;
        let attrs = crate::GetFileAttributesW(next.as_ptr());
        if attrs == u32::MAX {
            return 0;
        }
        if attrs & 0x10 == 0 {
            SetLastError(267);
            return 0;
        }
        if next[count - 1] != 92 {
            next[count] = 92;
            count += 1;
        }
        let current = &mut (*parameters()).current.path;
        let capacity = usize::from(current.maximum) / 2;
        if count >= capacity {
            SetLastError(206);
            return 0;
        }
        let out = current.buffer;
        ptr::copy_nonoverlapping(next.as_ptr(), out, count);
        out.add(count).write(0);
        current.length = (count * 2) as u16;
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCurrentDirectoryA(name: *const u8) -> i32 {
    match unsafe { crate::files::WideName::from_ansi(name) } {
        Ok(wide) => unsafe { SetCurrentDirectoryW(wide.as_ptr()) },
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateProcessW(
    application: *const u16,
    command: *mut u16,
    process_attributes: *const c_void,
    thread_attributes: *const c_void,
    inherit: i32,
    flags: u32,
    environment: *const c_void,
    directory: *const u16,
    startup: *const StartupInfo,
    information: *mut ProcessInformation,
) -> i32 {
    unsafe {
        create_process(
            0,
            application,
            command,
            process_attributes,
            thread_attributes,
            inherit,
            flags,
            environment,
            directory,
            startup,
            information,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateProcessAsUserW(
    token: crate::Handle,
    application: *const u16,
    command: *mut u16,
    process_attributes: *const c_void,
    thread_attributes: *const c_void,
    inherit: i32,
    flags: u32,
    environment: *const c_void,
    directory: *const u16,
    startup: *const StartupInfo,
    information: *mut ProcessInformation,
) -> i32 {
    unsafe {
        create_process(
            token,
            application,
            command,
            process_attributes,
            thread_attributes,
            inherit,
            flags,
            environment,
            directory,
            startup,
            information,
        )
    }
}
unsafe fn create_process(
    token: crate::Handle,
    application: *const u16,
    command: *mut u16,
    process_attributes: *const c_void,
    thread_attributes: *const c_void,
    inherit: i32,
    flags: u32,
    environment: *const c_void,
    directory: *const u16,
    startup: *const StartupInfo,
    information: *mut ProcessInformation,
) -> i32 {
    unsafe {
        let extended = flags & 0x80000 != 0;
        let suspended = u32::from(flags & 4 != 0);
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // The desktop only attaches console images to the parent's
        // console. Both flags suppress that attachment. Explicit standard
        // handles still follow STARTF_USESTDHANDLES below.
        let detached = u8::from(flags & (8 | CREATE_NO_WINDOW) != 0);
        let flags = flags & !(0x8000c | CREATE_NO_WINDOW);
        if !process_attributes.is_null()
            || !thread_attributes.is_null()
            || flags & !(0x400 | deados_abi::PRIORITY_CLASS_MASK) != 0
        {
            SetLastError(50);
            return 0;
        }
        if information.is_null()
            || startup.is_null()
            || (*startup).size as usize
                != core::mem::size_of::<StartupInfo>() + usize::from(extended) * size_of::<usize>()
        {
            SetLastError(87);
            return 0;
        }
        let mut options = deados_abi::SpawnOptions {
            suspended,
            detached,
            ..Default::default()
        };
        options.token = match u32::try_from(token) {
            Ok(v) => v,
            Err(_) => {
                SetLastError(6);
                return 0;
            }
        };
        let child_policy = if extended {
            let list = startup
                .add(1)
                .cast::<*const crate::attributes::List>()
                .read();
            match crate::attributes::validate(list, &mut options) {
                Ok(policy) => policy,
                Err(e) => {
                    SetLastError(e);
                    return 0;
                }
            }
        } else {
            0
        };
        let inherit_all = inherit != 0 && options.handle_count == 0;
        if inherit == 0 && options.handle_count != 0 {
            SetLastError(87);
            return 0;
        }
        let startup = &*startup;
        options.startup_flags = startup.flags;
        options.show = u32::from(startup.show);
        if startup.flags & 0x100 != 0 {
            for (slot, handle) in options.standard.iter_mut()
                .zip([startup.input, startup.output, startup.error])
            {
                if handle == usize::MAX {
                    *slot = deados_abi::SpawnOptions::INVALID_STREAM;
                } else if handle != 0 {
                    let count = options.handle_count as usize;
                    let index = match options.handles[..count].iter().position(|&value| value as usize == handle) {
                        Some(index) => index,
                        None if inherit_all && handle <= u32::MAX as usize => {
                            options.handles[count] = handle as u32;
                            options.handle_count += 1;
                            count
                        }
                        None => {
                            SetLastError(6);
                            return 0;
                        }
                    };
                    *slot = (index + 1) as u8;
                }
            }
        }
        if !startup.desktop.is_null() {
            let Some(name) = units(startup.desktop, 255) else {
                SetLastError(87);
                return 0;
            };
            if !name.is_empty() {
                options.desktop = startup.desktop as u64;
                options.desktop_units = name.len() as u32;
            }
        }
        if !startup.reserved.is_null()
            || !startup.title.is_null()
            || !options.valid_window()
            || startup.x != 0
            || startup.y != 0
            || startup.width != 0
            || startup.height != 0
            || startup.x_count != 0
            || startup.y_count != 0
            || startup.fill != 0
            || startup.reserved_bytes != 0
            || !startup.reserved_data.is_null()
            || startup.flags & 0x100 == 0
                && (startup.input != 0 || startup.output != 0 || startup.error != 0)
        {
            SetLastError(50);
            return 0;
        }
        if !environment.is_null() && flags & 0x400 == 0 {
            SetLastError(50);
            return 0;
        }
        let Some(application_units) = (if application.is_null() {
            Some(0)
        } else {
            units(application, 510).map(|s| s.len())
        }) else {
            SetLastError(206);
            return 0;
        };
        let Some(command_units) = (if command.is_null() {
            Some(0)
        } else {
            units(command, 32766).map(|s| s.len())
        }) else {
            SetLastError(206);
            return 0;
        };
        let Some(directory_units) = (if directory.is_null() {
            Some(0)
        } else {
            units(directory, 258).map(|s| s.len())
        }) else {
            SetLastError(206);
            return 0;
        };
        let mut environment_units = 0;
        if !environment.is_null() {
            let address = environment.cast::<u16>();
            for index in 1..4096 {
                if *address.add(index - 1) == 0 && *address.add(index) == 0 {
                    environment_units = index + 1;
                    break;
                }
            }
            if environment_units == 0 {
                SetLastError(10);
                return 0;
            }
        }
        let packet = deados_abi::Spawn {
            application: application as u64,
            application_units: application_units as u32,
            command: command as u64,
            command_units: command_units as u32,
            inherit_all: u32::from(inherit_all),
            child_policy,
            directory: directory as u64,
            directory_units: directory_units as u32,
            environment: environment as u64,
            environment_units: environment_units as u32,
            flags,
            output: information as u64,
            ..deados_abi::Spawn::default()
        };
        let result = native(
            deados_abi::SPAWN,
            (&raw const packet) as u64,
            (&raw const options) as u64,
            0,
        );
        if result != 0 {
            SetLastError(if result > u32::MAX as u64 {
                998
            } else {
                result as u32
            });
            return 0;
        }
        1
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateProcessA(
    application: *const u8,
    command: *mut u8,
    process_attributes: *const c_void,
    thread_attributes: *const c_void,
    inherit: i32,
    flags: u32,
    environment: *const c_void,
    directory: *const u8,
    startup: *const deados_bindings::StartupInfoA,
    information: *mut ProcessInformation,
) -> i32 {
    use crate::{files::WideName, nls::codepage::decode_byte};
    use alloc::vec::Vec;

    let convert = || unsafe {
        let app = WideName::from_ansi(application)?;
        let line = WideName::from_ansi(command)?;
        let dir = WideName::from_ansi(directory)?;
        let mut block = Vec::new();
        if !environment.is_null() && flags & 0x400 == 0 {
            // The common spawn contract admits 4096 UTF-16 units including
            // the double NUL. The selected ACP is single-byte Windows-1252.
            block.try_reserve_exact(4096).map_err(|_| 8u32)?;
            for index in 0..4096 {
                let byte = environment.cast::<u8>().add(index).read();
                block.push(decode_byte(byte));
                if block.ends_with(&[0, 0]) {
                    break;
                }
            }
            if !block.ends_with(&[0, 0]) {
                return Err(10u32);
            }
        }
        Ok((app, line, dir, block))
    };
    let (app, line, dir, block) = match convert() {
        Ok(values) => values,
        Err(error) => {
            unsafe { SetLastError(error) };
            return 0;
        }
    };
    let (flags, environment) = if block.is_empty() {
        (flags, environment)
    } else {
        (flags | 0x400, block.as_ptr().cast())
    };
    // The W path can now read the desktop string. Never reinterpret
    // an ANSI desktop name as UTF-16 through the shared layout.
    if !startup.is_null() && unsafe { !(*startup).desktop.is_null() } {
        unsafe { SetLastError(50) };
        return 0;
    }
    const _: () = {
        use deados_bindings::StartupInfoA;
        assert!(size_of::<StartupInfoA>() == size_of::<StartupInfo>());
        assert!(align_of::<StartupInfoA>() == align_of::<StartupInfo>());
        assert!(offset_of!(StartupInfoA, flags) == offset_of!(StartupInfo, flags));
        assert!(offset_of!(StartupInfoA, standard_input) == offset_of!(StartupInfo, input));
    };
    unsafe {
        CreateProcessW(
            app.as_ptr(),
            line.as_ptr().cast_mut(),
            process_attributes,
            thread_attributes,
            inherit,
            flags,
            environment,
            dir.as_ptr(),
            startup.cast(),
            information,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReadProcessMemory(
    process: crate::Handle,
    address: *const c_void,
    buffer: *mut c_void,
    bytes: usize,
    copied: *mut usize,
) -> i32 {
    let status = unsafe { NtReadVirtualMemory(process, address, buffer, bytes, copied) };
    if status != 0 {
        unsafe { SetLastError(crate::files::status_error(status)) };
        return 0;
    }
    1
}

crate::ntdll::native! { 0x3f;
pub unsafe extern "system" fn NtReadVirtualMemory(
    process: crate::Handle,
    address: *const c_void,
    buffer: *mut c_void,
    bytes: usize,
    copied: *mut usize,
) -> i32 {
    unsafe {
        crate::ntdll::invoke(
            SERVICE,
            crate::arch::signed(process),
            address as u64,
            buffer as u64,
            bytes as u64,
            copied as u64,
            0,
        )
    }
}
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadExecutionState(flags: u32) -> u32 {
    let previous = unsafe {
        crate::ntdll::invoke(deados_abi::THREAD_SERVICE, 16, u64::from(flags), 0, 0, 0, 0)
    } as u32;
    if previous & 0x80000000 == 0 {
        unsafe { SetLastError(previous) };
        return 0;
    }
    previous
}

crate::ntdll::native! { 0x3a;
pub unsafe extern "system" fn NtWriteVirtualMemory(
    process: crate::Handle,
    address: *mut c_void,
    buffer: *const c_void,
    bytes: usize,
    copied: *mut usize,
) -> i32 {
    unsafe {
        crate::ntdll::invoke(
            SERVICE,
            crate::arch::signed(process),
            address as u64,
            buffer as u64,
            bytes as u64,
            copied as u64,
            0,
        )
    }
}
}

/// Unlike the native service, this call needs PROCESS_VM_OPERATION and
/// also writes to executable pages that are not writable.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WriteProcessMemory(
    process: crate::Handle,
    destination: *mut c_void,
    source: *const c_void,
    bytes: usize,
    copied: *mut usize,
) -> i32 {
    const PARTIAL_COPY: u32 = 0x8000000d;
    const ACCESS_VIOLATION: i32 = 0xc0000005u32 as i32;
    use crate::heap::NtProtectVirtualMemory as protect;
    let status = unsafe {
        crate::ntdll::invoke(
            deados_abi::SELF_PROCESS_SERVICE,
            0,
            crate::arch::signed(process),
            0,
            0,
            0,
            0,
        )
    };
    let mut count = 0;
    let mut status = if status < 0 {
        status
    } else {
        unsafe { NtWriteVirtualMemory(process, destination, source, bytes, &mut count) }
    };
    if status as u32 == PARTIAL_COPY && count == 0 {
        let (mut base, mut size, mut old, mut ignored) = (destination, bytes, 0, 0);
        status = ACCESS_VIOLATION;
        if unsafe { protect(process, &mut base, &mut size, 0x40, &mut old) } >= 0 {
            // PAGE_EXECUTE or PAGE_EXECUTE_READ
            if matches!(old, 0x10 | 0x20) {
                status = unsafe {
                    NtWriteVirtualMemory(process, destination, source, bytes, &mut count)
                };
            }
            unsafe { protect(process, &mut base, &mut size, old, &mut ignored) };
        }
    }
    // A write that never started leaves the caller's count unchanged.
    if !copied.is_null() && (status >= 0 || status as u32 == PARTIAL_COPY) {
        unsafe { copied.write_unaligned(count) };
    }
    if status < 0 {
        unsafe { SetLastError(crate::files::status_error(status)) };
        return 0;
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlushInstructionCache(
    process: crate::Handle,
    _base: *const c_void,
    _size: usize,
) -> i32 {
    if process != usize::MAX {
        unsafe { SetLastError(50) };
        return 0;
    }
    crate::arch::serialize_instructions();
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateRemoteThreadEx(
    process: crate::Handle,
    attributes: *const c_void,
    stack_bytes: usize,
    entry: Option<unsafe extern "system" fn(*mut c_void) -> u32>,
    parameter: *mut c_void,
    flags: u32,
    list: *const c_void,
    tid: *mut u32,
) -> crate::Handle {
    let status = unsafe {
        crate::ntdll::invoke(
            deados_abi::SELF_PROCESS_SERVICE,
            1,
            crate::arch::signed(process),
            0,
            0,
            0,
            0,
        )
    };
    if status < 0 {
        unsafe { SetLastError(crate::files::status_error(status)) };
        return 0;
    }
    let mask = match unsafe { crate::attributes::thread_mask(list.cast()) } {
        Ok(mask) => mask,
        Err(error) => {
            unsafe { SetLastError(error) };
            return 0;
        }
    };
    unsafe { create_local_thread(attributes, stack_bytes, entry, parameter, flags, tid, mask) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateRemoteThread(
    process: crate::Handle,
    attributes: *const c_void,
    stack_bytes: usize,
    entry: Option<unsafe extern "system" fn(*mut c_void) -> u32>,
    parameter: *mut c_void,
    flags: u32,
    tid: *mut u32,
) -> crate::Handle {
    unsafe {
        CreateRemoteThreadEx(
            process,
            attributes,
            stack_bytes,
            entry,
            parameter,
            flags,
            core::ptr::null(),
            tid,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TerminateThread(thread: crate::Handle, code: u32) -> i32 {
    if thread == usize::MAX - 1 {
        terminate_thread(code);
    }
    let status = unsafe {
        crate::ntdll::invoke(
            deados_abi::THREAD_SERVICE,
            deados_abi::THREAD_TERMINATE,
            thread as u64,
            u64::from(code),
            0,
            0,
            0,
        )
    };
    if status < 0 {
        unsafe { SetLastError(crate::files::status_error(status)) };
        return 0;
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinExec(command: *const u8, show: u32) -> u32 {
    if command.is_null() {
        return 0;
    }
    let mut startup: crate::StartupInfo = unsafe { core::mem::zeroed() };
    startup.size = size_of::<crate::StartupInfo>() as u32;
    startup.flags = 1;
    startup.show = show as u16;
    let mut info: crate::ProcessInformation = unsafe { core::mem::zeroed() };
    unsafe {
        if CreateProcessA(
            core::ptr::null(),
            command.cast_mut(),
            core::ptr::null(),
            core::ptr::null(),
            0,
            0,
            core::ptr::null(),
            core::ptr::null(),
            (&raw const startup).cast(),
            &mut info,
        ) == 0
        {
            return match crate::GetLastError() {
                e @ (2 | 3 | 5 | 8 | 11) => e,
                193 => 11,
                _ => 0,
            };
        }
        crate::CloseHandle(info.thread);
        crate::CloseHandle(info.process);
    }
    33
}

// No alternate logon session or profile loader. Do not silently run under
// the caller's token if a token-directed launch cannot be honored.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateProcessWithTokenW(
    _token: crate::Handle,
    _logon: u32,
    _application: *const u16,
    _command: *mut u16,
    _flags: u32,
    _environment: *const c_void,
    _directory: *const u16,
    _startup: *const StartupInfo,
    _info: *mut ProcessInformation,
) -> i32 {
    unsafe { SetLastError(50) }
    0
}
