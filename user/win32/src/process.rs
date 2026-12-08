//! Selected Win32 process APIs over actual per-process PEB/TEB and parameters.
use crate::{ProcessInformation, SetLastError, StartupInfo, native};
use core::{arch::asm, ffi::c_void, ptr, slice};
use deados_parameters::environment::{Block, View};
pub(crate) unsafe fn parameters() -> *mut u8 {
    unsafe {
        let peb: u64;
        asm!("mov {}, gs:[0x60]",out(reg)peb,options(nostack,readonly,preserves_flags));
        ptr::read((peb as *const u8).add(0x20).cast::<*mut u8>())
    }
}
fn standard_offset(kind: u32) -> Option<usize> {
    match kind as i32 {
        -10 => Some(0x20),
        -11 => Some(0x28),
        -12 => Some(0x30),
        _ => None,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetStdHandle(kind: u32) -> crate::Handle {
    let Some(offset) = standard_offset(kind) else {
        unsafe { SetLastError(87) };
        return usize::MAX;
    };
    unsafe { parameters().add(offset).cast::<crate::Handle>().read() }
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
            .add(offset)
            .cast::<crate::Handle>()
            .write(handle)
    };
    1
}
unsafe fn environment() -> Option<View<'static>> {
    unsafe {
        let parameters = parameters();
        let address = ptr::read(parameters.add(0x80).cast::<*const u16>());
        let bytes = ptr::read(parameters.add(0x3f0).cast::<usize>());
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
    unsafe { ptr::read(parameters().add(0x78).cast()) }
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

/// Copy the actual startup metadata retained in this process's parameters.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetStartupInfoW(output: *mut StartupInfo) {
    unsafe {
        if output.is_null() {
            SetLastError(87);
            return;
        }
        let p = parameters();
        let dword = |at| p.add(at).cast::<u32>().read();
        let mut value: StartupInfo = core::mem::zeroed();
        value.size = core::mem::size_of::<StartupInfo>() as u32;
        value.desktop = p.add(0xc8).cast::<*mut u16>().read();
        value.title = p.add(0xb8).cast::<*mut u16>().read();
        value.x = dword(0x88);
        value.y = dword(0x8c);
        value.width = dword(0x90);
        value.height = dword(0x94);
        value.x_count = dword(0x98);
        value.y_count = dword(0x9c);
        value.fill = dword(0xa0);
        value.flags = dword(0xa4);
        value.show = dword(0xa8) as u16;
        value.reserved_bytes = p.add(0xe0).cast::<u16>().read();
        value.reserved_data = p.add(0xe8).cast::<*mut u8>().read();
        value.input = p.add(0x20).cast::<crate::Handle>().read();
        value.output = p.add(0x28).cast::<crate::Handle>().read();
        value.error = p.add(0x30).cast::<crate::Handle>().read();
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
    unsafe {
        let id: u32;
        asm!("mov {0:e}, gs:[0x40]",out(reg)id,options(nostack,readonly,preserves_flags));
        id
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentThreadId() -> u32 {
    unsafe {
        let id: u32;
        asm!("mov {0:e}, gs:[0x48]",out(reg)id,options(nostack,readonly,preserves_flags));
        id
    }
}
/// The native start boundary invokes the application's entry and routes a
/// normal return through the thread exit path instead of terminating the process.
unsafe extern "system" fn thread_start(
    entry: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32,
    parameter: *mut core::ffi::c_void,
) -> ! {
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
            0,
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
            thread as u64,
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
pub unsafe extern "system" fn GetThreadPriority(thread: crate::Handle) -> i32 {
    let mut priority = 0i32;
    let result = thread_result(unsafe {
        crate::ntdll::invoke(
            deados_abi::THREAD_SERVICE,
            11,
            thread as u64,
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
                thread as u64,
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
    unsafe {
        let ticks = -i64::from(milliseconds) * 10000;
        let timeout = if milliseconds == u32::MAX {
            ptr::null()
        } else {
            &raw const ticks
        };
        let status = crate::ntdll::NtWaitForSingleObject(handle, 0, timeout);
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
        let destination = ptr::read(parameters.add(0x80).cast::<*mut u16>());
        let units = block.view().units();
        ptr::copy_nonoverlapping(units.as_ptr(), destination, units.len());
        ptr::write(parameters.add(0x3f0).cast::<usize>(), units.len() * 2);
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
        let parameters = parameters();
        let count = ptr::read(parameters.add(0x38).cast::<u16>()) as usize / 2;
        let address = ptr::read(parameters.add(0x40).cast::<*const u16>());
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
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCurrentDirectoryW(name: *const u16) -> i32 {
    unsafe {
        let Some(input) = units(name, 258) else {
            SetLastError(87);
            return 0;
        };
        let mut current = [0u16; 260];
        let len = GetCurrentDirectoryW(260, current.as_mut_ptr()) as usize;
        if len == 0 || len >= 260 {
            SetLastError(3);
            return 0;
        }
        let mut next = [0u16; 260];
        let mut count =
            match deados_filename::path::absolute(input, &current[..len], &mut next[..259]) {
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
        let p = parameters();
        let capacity = usize::from(p.add(0x3a).cast::<u16>().read()) / 2;
        if count >= capacity {
            SetLastError(206);
            return 0;
        }
        let out = p.add(0x40).cast::<*mut u16>().read();
        ptr::copy_nonoverlapping(next.as_ptr(), out, count);
        out.add(count).write(0);
        p.add(0x38).cast::<u16>().write((count * 2) as u16);
        1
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
        if !process_attributes.is_null()
            || !thread_attributes.is_null()
            || inherit != 0
            || flags & !0x400 != 0
        {
            SetLastError(50);
            return 0;
        }
        if information.is_null()
            || startup.is_null()
            || (*startup).size as usize != core::mem::size_of::<StartupInfo>()
        {
            SetLastError(87);
            return 0;
        }
        let startup = &*startup;
        if !startup.reserved.is_null()
            || !startup.desktop.is_null()
            || !startup.title.is_null()
            || startup.flags != 0
            || startup.x != 0
            || startup.y != 0
            || startup.width != 0
            || startup.height != 0
            || startup.x_count != 0
            || startup.y_count != 0
            || startup.fill != 0
            || startup.show != 0
            || startup.reserved_bytes != 0
            || !startup.reserved_data.is_null()
            || startup.input != 0
            || startup.output != 0
            || startup.error != 0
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
            directory: directory as u64,
            directory_units: directory_units as u32,
            environment: environment as u64,
            environment_units: environment_units as u32,
            flags,
            output: information as u64,
            ..deados_abi::Spawn::default()
        };
        let result = native(deados_abi::SPAWN, (&raw const packet) as u64, 0, 0);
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
