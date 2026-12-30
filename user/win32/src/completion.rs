//! Completion port and OVERLAPPED providers. Queue and event lifetime is
//! owned by the kernel, including when a file is duplicated.
#![allow(non_snake_case)]
use crate::{Handle, files, ntdll, process};
use core::{ffi::c_void, ptr};
use deados_bindings::kernel32::Overlapped;
mod changes;

pub(super) fn fail(error: u32) -> i32 {
    unsafe { crate::SetLastError(error) };
    0
}
pub(super) fn call(op: u64, h: Handle, arg: u64, extra: u64) -> Result<u32, u32> {
    let s = unsafe {
        ntdll::invoke(
            deados_abi::COMPLETION_SERVICE,
            op,
            h as u64,
            arg,
            extra,
            0,
            0,
        )
    };
    if s < 0 {
        Err(files::status_error(s))
    } else {
        Ok(s as u32)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateIoCompletionPort(
    file: Handle,
    existing: Handle,
    key: usize,
    _concurrency: u32,
) -> Handle {
    if file == usize::MAX && existing != 0 {
        return fail(87) as usize;
    }
    let port = if existing == 0 {
        match call(0, 0, 0, 0) {
            Ok(v) => v as usize,
            Err(e) => return fail(e) as usize,
        }
    } else {
        existing
    };
    if file != usize::MAX {
        let bound = crate::winsock::bind_completion(file, port, key)
            .unwrap_or_else(|| call(1, port, file as u64, key as u64).map(|_| ()));
        if let Err(e) = bound {
            if existing == 0 {
                unsafe { ntdll::NtClose(port) };
            }
            return fail(e) as usize;
        }
    }
    port
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PostQueuedCompletionStatus(
    port: Handle,
    bytes: u32,
    key: usize,
    ov: *mut Overlapped,
) -> i32 {
    let packet = [bytes as u64, key as u64, ov as u64, 0];
    call(2, port, packet.as_ptr() as u64, 0).map_or_else(fail, |_| 1)
}

// Wait only when the port was empty. Waking does not reserve a packet, so
// the caller retries the dequeue against the same original deadline.
fn wait_packet(port: Handle, start: u64, timeout: u32, alertable: bool) -> Result<(), u32> {
    // The kernel retains the port while blocked. Recheck the handle at
    // least twice a second in case another thread closes it.
    let mut remaining = 500;
    if timeout != u32::MAX {
        let spent = unsafe { crate::GetTickCount64() }.wrapping_sub(start);
        if spent >= u64::from(timeout) {
            return Err(258);
        }
        remaining = remaining.min(u64::from(timeout) - spent);
    }
    if alertable {
        // Only the alertable lane must service user APCs while waiting.
        match unsafe { crate::system_profile::SleepEx(1, 1) } {
            0 => Ok(()),
            u32::MAX => Err(unsafe { crate::GetLastError() }),
            status => Err(status),
        }
    } else {
        call(deados_abi::COMPLETION_WAIT, port, remaining, 0).map(|_| ())
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetQueuedCompletionStatus(
    port: Handle,
    bytes: *mut u32,
    key: *mut usize,
    ov: *mut *mut Overlapped,
    timeout: u32,
) -> i32 {
    if bytes.is_null() || key.is_null() || ov.is_null() {
        return fail(87);
    }
    let start = unsafe { crate::GetTickCount64() };
    let mut packet = [0u64; 4];
    loop {
        match call(3, port, packet.as_mut_ptr() as u64, 0) {
            Ok(258) => {
                if let Err(e) = wait_packet(port, start, timeout, false) {
                    unsafe { ov.write(ptr::null_mut()) };
                    return fail(e);
                }
            }
            Err(e) => {
                unsafe { ov.write(ptr::null_mut()) };
                return fail(e);
            }
            Ok(_) => {
                unsafe {
                    bytes.write(packet[0] as u32);
                    key.write(packet[1] as usize);
                    ov.write(packet[2] as *mut Overlapped)
                };
                return if (packet[3] as i32) < 0 {
                    fail(files::status_error(packet[3] as i32))
                } else {
                    1
                };
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetFileCompletionNotificationModes(h: Handle, modes: u8) -> i32 {
    crate::winsock::set_completion_modes(h, modes)
        .unwrap_or_else(|| call(6, h, modes as u64, 0).map(|_| ()))
        .map_or_else(fail, |_| 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetOverlappedResult(
    h: Handle,
    ov: *mut Overlapped,
    bytes: *mut u32,
    wait: i32,
) -> i32 {
    unsafe { GetOverlappedResultEx(h, ov, bytes, if wait == 0 { 0 } else { u32::MAX }, 0) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetOverlappedResultEx(
    h: Handle,
    ov: *mut Overlapped,
    bytes: *mut u32,
    timeout: u32,
    alertable: i32,
) -> i32 {
    if ov.is_null() || bytes.is_null() {
        return fail(87);
    }
    if crate::channels::kind(h) != 4 && let Err(e) = call(5, h, 0, 0) {
        return fail(e);
    }
    let mut started = None;
    loop {
        let status = unsafe { (&raw const (*ov).internal).read_volatile() } as i32;
        if status != 0x103 {
            unsafe { bytes.write((&raw const (*ov).internal_high).read_volatile() as u32) };
            return if status < 0 {
                fail(files::status_error(status))
            } else {
                1
            };
        }
        let remaining = match timeout {
            0 => return fail(996),
            u32::MAX => u32::MAX,
            _ => {
                let now = unsafe { crate::GetTickCount64() };
                let elapsed = now.saturating_sub(*started.get_or_insert(now));
                if elapsed >= u64::from(timeout) {
                    return fail(258);
                }
                timeout - elapsed as u32
            }
        };
        let event = unsafe { (*ov).event } as usize & !1;
        let result = if event == 0 {
            unsafe { crate::system_profile::SleepEx(1, alertable) }
        } else {
            unsafe { process::WaitForSingleObjectEx(event, remaining, alertable) }
        };
        match result {
            0 => (),
            u32::MAX => return 0,
            other => return fail(other),
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CancelIoEx(h: Handle, ov: *mut Overlapped) -> i32 {
    call(8, h, ov as u64, 0).map_or_else(fail, |_| 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CancelIo(h: Handle) -> i32 {
    match call(8, h, 0, 1) {
        Ok(_) | Err(1168) => 1,
        Err(e) => fail(e),
    }
}
pub(super) unsafe fn transfer(
    h: Handle,
    data: *mut c_void,
    len: u32,
    returned: *mut u32,
    ov: *mut Overlapped,
    write: bool,
) -> i32 {
    // The null device has no backing file, file offset or pending queue.
    // Keep the stream access checks, then publish the result before waking
    // an event waiter. The low bit of hEvent is a completion-port flag.
    if crate::channels::kind(h) == 4 {
        let event = unsafe { (*ov).event } as usize & !1;
        if event != 0 && unsafe { crate::ResetEvent(event) } == 0 {
            return 0;
        }
        let mut done = 0;
        if unsafe { crate::streams::transfer(h, data, len, &mut done, write) } == 0 {
            return 0;
        }
        unsafe {
            (*ov).internal_high = done as usize;
            (*ov).internal = 0;
            if !returned.is_null() {
                returned.write(done);
            }
        }
        return if event == 0 { 1 } else { unsafe { crate::SetEvent(event) } };
    }
    if let Err(e) = call(7, h, ov as u64, 0) {
        return fail(e);
    }
    let offset = unsafe { (*ov).offset as i64 | ((*ov).offset_high as i64) << 32 };
    let mut io = files::IoStatusBlock::default();
    let status = unsafe {
        if write {
            files::NtWriteFile(
                h,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                data,
                len,
                &offset,
                ptr::null(),
            )
        } else {
            files::NtReadFile(
                h,
                0,
                None,
                ptr::null_mut(),
                &mut io,
                data,
                len,
                &offset,
                ptr::null(),
            )
        }
    };
    let done = io.information as u32;
    if let Err(e) = call(9, h, ov as u64, ((status as u64) << 32) | done as u64) {
        return fail(e);
    }
    if status < 0 {
        return fail(files::status_error(status));
    }
    if !returned.is_null() {
        unsafe { returned.write(done) }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReadDirectoryChangesW(
    h: Handle,
    buffer: *mut c_void,
    len: u32,
    tree: i32,
    filter: u32,
    bytes: *mut u32,
    ov: *mut Overlapped,
    callback: *const c_void,
) -> i32 {
    if !callback.is_null() || filter & 0x100 != 0 {
        return fail(50);
    }
    if ov.is_null() && bytes.is_null() {
        return fail(87);
    }
    let mut local = Overlapped::default();
    let request = if ov.is_null() { &raw mut local } else { ov };
    let args = [
        buffer as u64,
        len.into(),
        (tree != 0) as u64,
        filter.into(),
        ov.is_null() as u64,
    ];
    if let Err(e) = call(10, h, request as u64, args.as_ptr() as u64) {
        return fail(e);
    }
    if ov.is_null() {
        unsafe { GetOverlappedResult(h, request, bytes, 1) }
    } else {
        1
    }
}

#[repr(C)]
pub struct CompletionEntry {
    key: usize,
    overlapped: *mut Overlapped,
    internal: usize,
    bytes: u32,
}

const _: () = {
    const WORD: usize = size_of::<usize>();
    assert!(size_of::<CompletionEntry>() == WORD * 4);
    assert!(core::mem::offset_of!(CompletionEntry, overlapped) == WORD);
    assert!(core::mem::offset_of!(CompletionEntry, internal) == WORD * 2);
    assert!(core::mem::offset_of!(CompletionEntry, bytes) == WORD * 3);
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetQueuedCompletionStatusEx(
    port: Handle,
    entries: *mut CompletionEntry,
    capacity: u32,
    removed: *mut u32,
    timeout: u32,
    alertable: i32,
) -> i32 {
    if capacity == 0 || entries.is_null() || removed.is_null() {
        return fail(87);
    }
    unsafe { removed.write(0) };
    let start = unsafe { crate::GetTickCount64() };
    let mut count = 0;
    let mut packet = [0u64; 4];
    while count < capacity {
        match call(3, port, packet.as_mut_ptr() as u64, 0) {
            Ok(258) | Err(_) if count != 0 => break,
            Err(error) => return fail(error),
            Ok(258) => {
                if let Err(error) = wait_packet(port, start, timeout, alertable != 0) {
                    return fail(error);
                }
            }
            Ok(_) => {
                let entry = CompletionEntry {
                    key: packet[1] as usize,
                    overlapped: packet[2] as *mut Overlapped,
                    internal: packet[3] as usize,
                    bytes: packet[0] as u32,
                };
                unsafe { entries.add(count as usize).write(entry) };
                count += 1;
            }
        }
    }
    unsafe { removed.write(count) };
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtCancelIoFileEx(
    h: Handle,
    request: *const crate::files::IoStatusBlock,
    result: *mut crate::files::IoStatusBlock,
) -> i32 {
    if result.is_null() {
        return 0xc0000005u32 as i32;
    }
    // An OVERLAPPED begins with the two IO_STATUS_BLOCK words. The kernel
    // only uses the request address as the cancellation key.
    let status = unsafe {
        ntdll::invoke(
            deados_abi::COMPLETION_SERVICE,
            8,
            h as u64,
            request as u64,
            0,
            0,
            0,
        )
    };
    if status >= 0 {
        unsafe { result.write(Default::default()) };
        return 0;
    }
    status
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CancelSynchronousIo(thread: Handle) -> i32 {
    // Synchronous requests are not queued in the overlapped completion table.
    if unsafe { crate::thread_information::GetThreadId(thread) } == 0 {
        return 0;
    }
    fail(50)
}
