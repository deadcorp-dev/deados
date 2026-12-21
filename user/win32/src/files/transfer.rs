//! Win32 attribute, copy and rename operations on synchronous file handles.
use super::*;

#[repr(C)]
#[derive(Default)]
struct BasicInformation {
    creation: i64,
    access: i64,
    write: i64,
    change: i64,
    attributes: u32,
    padding: u32,
}

#[repr(C)]
struct RenameInformation {
    replace: u32,
    root: Handle,
    bytes: u32,
    name: [u16; 512],
}

const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<BasicInformation>() == 40);
    assert!(offset_of!(BasicInformation, attributes) == 32);
    assert!(offset_of!(RenameInformation, root) == size_of::<Handle>());
    assert!(offset_of!(RenameInformation, name) == 2 * size_of::<Handle>() + 4);
    assert!(size_of::<RenameInformation>() == 1024 + 3 * size_of::<Handle>());
};

fn query_basic(handle: Handle) -> Result<BasicInformation, i32> {
    let mut info = BasicInformation::default();
    let mut io = IoStatusBlock::default();
    let status = unsafe { NtQueryInformationFile(handle, &mut io, (&raw mut info).cast(), 40, 4) };
    if status < 0 { Err(status) } else { Ok(info) }
}

fn set_basic(handle: Handle, attributes: u32, write: i64) -> i32 {
    let info = BasicInformation {
        attributes,
        write,
        ..Default::default()
    };
    let mut io = IoStatusBlock::default();
    unsafe { NtSetInformationFile(handle, &mut io, (&raw const info).cast(), 40, 4) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetFileAttributesW(name: *const u16, attributes: u32) -> i32 {
    let mut buffer = [0; 512];
    let length = match unsafe { path(name, &mut buffer) } {
        Ok(length) => length,
        Err(status) => return failure(status),
    };
    // Windows accepts a trailing separator even for a regular file here.
    let mut native = &buffer[..length];
    if length > 7 && native.last() == Some(&92) {
        native = &native[..length - 1];
    }
    let handle = match open_native(native, 0x100100, 0x4020) {
        Ok(handle) => handle,
        Err(status) => return failure(status),
    };
    // Win32 ignores DIRECTORY. Native zero leaves attributes unchanged,
    // whereas a Win32 zero resets the file to NORMAL.
    let status = set_basic(handle, (attributes & !16) | 0x80, 0);
    let closed = unsafe { ntdll::NtClose(handle) };
    if status < 0 {
        failure(status)
    } else if closed < 0 {
        failure(closed)
    } else {
        1
    }
}

// No transaction manager or transacted file handles yet. Never fall
// through to an ordinary rename or deletion, even for a null transaction.
fn reject_transaction(transaction: Handle) -> i32 {
    let code = match transaction {
        0 | usize::MAX => 6700, // ERROR_INVALID_TRANSACTION
        _ => 50,                // ERROR_NOT_SUPPORTED
    };
    unsafe { crate::SetLastError(code) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteFileTransactedW(_: *const u16, transaction: Handle) -> i32 {
    reject_transaction(transaction)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MoveFileTransactedW(
    _: *const u16,
    _: *const u16,
    _: Option<deados_bindings::CopyProgressRoutine>,
    _: *mut c_void,
    _: u32,
    transaction: Handle,
) -> i32 {
    reject_transaction(transaction)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MoveFileW(from: *const u16, to: *const u16) -> i32 {
    unsafe { MoveFileExW(from, to, 2) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MoveFileExA(from: *const u8, to: *const u8, flags: u32) -> i32 {
    let names =
        unsafe { WideName::from_ansi(from).and_then(|a| WideName::from_ansi(to).map(|b| (a, b))) };
    match names {
        Ok((from, to)) => unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) },
        Err(error) => {
            unsafe { crate::SetLastError(error) };
            0
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32 {
    if flags & !11 != 0 {
        return failure(0xc00000bbu32 as i32);
    }
    let packet = match unsafe { rename_packet(to, flags & 1) } {
        Ok(packet) => packet,
        Err(status) => return failure(status),
    };
    let handle = unsafe { open(from, 0x110000, 7, ptr::null(), 3, 0x02000000, 0) };
    if handle == usize::MAX {
        return 0;
    }
    let result = rename(handle, &packet);
    let closed = unsafe { ntdll::NtClose(handle) };
    if result != 0 && closed < 0 {
        failure(closed)
    } else {
        result
    }
}

unsafe fn rename_packet(to: *const u16, replace: u32) -> Result<RenameInformation, i32> {
    let mut packet = RenameInformation {
        replace,
        root: 0,
        bytes: 0,
        name: [0; 512],
    };
    let units = unsafe { path(to, &mut packet.name)? };
    packet.bytes = (units * 2) as u32;
    Ok(packet)
}

// FILE_RENAME_INFO uses a variable-length Win32 path. Never scan outside
// the supplied buffer or pass a DOS path directly to NtSetInformationFile.
pub(super) unsafe fn rename_by_handle(handle: Handle, data: *const c_void, bytes: u32) -> i32 {
    const NAME: usize = core::mem::offset_of!(RenameInformation, name);
    if data.is_null() {
        unsafe { crate::SetLastError(87) };
        return 0;
    }
    if (bytes as usize) < (NAME + 2).next_multiple_of(size_of::<Handle>()) {
        unsafe { crate::SetLastError(24) };
        return 0;
    }
    let raw = data.cast::<u8>();
    let replace = unsafe { raw.read() } != 0;
    let root = unsafe {
        raw.add(size_of::<Handle>())
            .cast::<Handle>()
            .read_unaligned()
    };
    if root != 0 {
        return failure(0xc00000bbu32 as i32);
    }
    let mut name = [0u16; 513];
    let capacity = ((bytes as usize - NAME) / 2).min(name.len());
    for (index, unit) in name[..capacity].iter_mut().enumerate() {
        *unit = unsafe { raw.add(NAME + index * 2).cast::<u16>().read_unaligned() };
        if *unit == 0 {
            break;
        }
    }
    if name[capacity - 1] != 0 {
        unsafe { crate::SetLastError(if capacity == name.len() { 206 } else { 24 }) };
        return 0;
    }
    if name.starts_with(&[92, 92, 63, 92]) {
        name[1] = 63;
    }
    match unsafe { rename_packet(name.as_ptr(), u32::from(replace)) } {
        Ok(packet) => rename(handle, &packet),
        Err(status) => failure(status),
    }
}

fn rename(handle: Handle, packet: &RenameInformation) -> i32 {
    // Holding the current directory also blocks a rename of its ancestors.
    let current = current_directory_handle();
    let mut io = IoStatusBlock::default();
    let status = if current
        .is_some_and(|h| file_identity(h).is_ok_and(|id| file_identity(handle) == Ok(id)))
    {
        0xc0000043u32 as i32
    } else {
        unsafe {
            NtSetInformationFile(
                handle,
                &mut io,
                ptr::from_ref(packet).cast(),
                (core::mem::offset_of!(RenameInformation, name) as u32) + packet.bytes,
                10,
            )
        }
    };
    if let Some(h) = current {
        unsafe { ntdll::NtClose(h) };
    }
    if status as u32 == 0xc0000035 {
        unsafe { crate::SetLastError(183) };
        0
    } else if status < 0 {
        failure(status)
    } else {
        1
    }
}

const REQUEST_ABORTED: u32 = 1235;

// The caller owns the cancellation flag and callback context throughout
// the synchronous call. The default stream is the only supported stream.
struct Progress {
    routine: Option<deados_bindings::CopyProgressRoutine>,
    context: *mut c_void,
    cancel: *const i32,
    stopped: bool,
    cancelled: bool,
}

impl Progress {
    fn requested(&self) -> bool {
        !self.cancel.is_null() && unsafe { self.cancel.read_volatile() } != 0
    }

    fn report(
        &mut self,
        input: Handle,
        output: Handle,
        size: u64,
        done: u64,
        reason: u32,
    ) -> Result<(), u32> {
        use deados_bindings::{PROGRESS_CANCEL, PROGRESS_CONTINUE, PROGRESS_QUIET, PROGRESS_STOP};
        if !self.requested() {
            if let Some(callback) = self.routine {
                let action = unsafe {
                    callback(
                        size as i64,
                        done as i64,
                        size as i64,
                        done as i64,
                        1,
                        reason,
                        input as deados_bindings::Handle,
                        output as deados_bindings::Handle,
                        self.context,
                    )
                };
                match action {
                    PROGRESS_CONTINUE => {}
                    PROGRESS_QUIET => self.routine = None,
                    PROGRESS_STOP => {
                        self.stopped = true;
                        return Err(REQUEST_ABORTED);
                    }
                    PROGRESS_CANCEL => self.cancelled = true,
                    _ => return Err(87),
                }
            }
            if !self.cancelled && !self.requested() {
                return Ok(());
            }
        }
        self.cancelled = true;
        Err(REQUEST_ABORTED)
    }
}

fn transfer(
    input: Handle,
    output: Handle,
    buffer: &mut [u8],
    size: u64,
    progress: &mut Progress,
) -> Result<(), u32> {
    let mut remaining = size;
    progress.report(
        input,
        output,
        size,
        0,
        deados_bindings::CALLBACK_STREAM_SWITCH,
    )?;
    while remaining != 0 {
        let request = remaining.min(buffer.len() as u64) as u32;
        let mut read = 0;
        if unsafe {
            ReadFile(
                input,
                buffer.as_mut_ptr().cast(),
                request,
                &mut read,
                ptr::null_mut(),
            )
        } == 0
        {
            return Err(unsafe { crate::GetLastError() });
        }
        if read == 0 {
            return Err(38);
        }
        let mut written = 0;
        while written < read {
            let mut count = 0;
            if unsafe {
                WriteFile(
                    output,
                    buffer[written as usize..].as_ptr().cast(),
                    read - written,
                    &mut count,
                    ptr::null_mut(),
                )
            } == 0
            {
                return Err(unsafe { crate::GetLastError() });
            }
            if count == 0 {
                return Err(29);
            }
            written += count;
        }
        remaining -= u64::from(read);
        progress.report(
            input,
            output,
            size,
            size - remaining,
            deados_bindings::CALLBACK_CHUNK_FINISHED,
        )?;
    }
    Ok(())
}

unsafe fn copy_to(
    input: Handle,
    destination: *const u16,
    exclusive: bool,
    progress: &mut Progress,
) -> Result<(), u32> {
    let source = query_basic(input).map_err(status_error)?;
    let mut size = 0;
    if unsafe { GetFileSizeEx(input, &mut size) } == 0 {
        return Err(unsafe { crate::GetLastError() });
    }
    let mut buffer = Vec::new();
    let length = size.min(65536) as usize;
    buffer.try_reserve_exact(length).map_err(|_| 8u32)?;
    buffer.resize(length, 0);

    // Delete through the destination handle, never by reopening a name
    // which another process could have replaced during the callback.
    let mut output = unsafe { open(destination, 0x40010000, 3, ptr::null(), 1, 0, 0) };
    let created = output != usize::MAX;
    if !created {
        let error = unsafe { crate::GetLastError() };
        if error != 80 || exclusive {
            return Err(error);
        }
        let access = if progress.routine.is_some() || !progress.cancel.is_null() {
            0x40010000
        } else {
            0x40000000
        };
        output = unsafe { open(destination, access, 3, ptr::null(), 3, 0, 0) };
        if output == usize::MAX {
            return Err(unsafe { crate::GetLastError() });
        }
    }
    let result = (|| {
        if !created {
            if file_identity(input).map_err(status_error)?
                == file_identity(output).map_err(status_error)?
            {
                return Err(32);
            }
            let target = query_basic(output).map_err(status_error)?;
            if target.attributes & 6 & !source.attributes != 0 {
                return Err(5);
            }
            // Check the volume's length limit before changing any bytes.
            let mut io = IoStatusBlock::default();
            let status =
                unsafe { NtSetInformationFile(output, &mut io, (&raw const size).cast(), 8, 20) };
            if status < 0 {
                return Err(status_error(status));
            }
        }
        transfer(input, output, &mut buffer, size as u64, progress)?;
        // The Windows NTFS copy preserves last write time, adds ARCHIVE
        // and omits the source's OFFLINE and NOT_CONTENT_INDEXED bits.
        let attributes = (source.attributes & 0x1a0127) | 32;
        let status = set_basic(output, attributes, source.write);
        if status < 0 {
            Err(status_error(status))
        } else {
            Ok(())
        }
    })();
    let mut result = result;
    if progress.cancelled || (created && result.is_err() && !progress.stopped) {
        let mut io = IoStatusBlock::default();
        let delete = 1u8;
        let status =
            unsafe { NtSetInformationFile(output, &mut io, (&raw const delete).cast(), 1, 13) };
        if status < 0 && progress.cancelled {
            result = Err(status_error(status));
        }
    }
    let closed = unsafe { ntdll::NtClose(output) };
    result?;
    if closed < 0 {
        Err(status_error(closed))
    } else {
        Ok(())
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CopyFileW(
    from: *const u16,
    to: *const u16,
    fail_if_exists: i32,
) -> i32 {
    unsafe {
        CopyFileExW(
            from,
            to,
            None,
            ptr::null_mut(),
            ptr::null(),
            u32::from(fail_if_exists != 0),
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CopyFileExW(
    from: *const u16,
    to: *const u16,
    routine: Option<deados_bindings::CopyProgressRoutine>,
    context: *mut c_void,
    cancel: *const i32,
    flags: u32,
) -> i32 {
    if flags & !deados_bindings::COPY_FILE_FAIL_IF_EXISTS != 0 {
        unsafe { crate::SetLastError(50) };
        return 0;
    }
    let mut progress = Progress {
        routine,
        context,
        cancel,
        stopped: false,
        cancelled: false,
    };
    if progress.requested() {
        unsafe { crate::SetLastError(REQUEST_ABORTED) };
        return 0;
    }
    let input = unsafe { open(from, 0x80000000, 7, ptr::null(), 3, 0, 0) };
    if input == usize::MAX {
        return 0;
    }
    let result = unsafe { copy_to(input, to, flags & 1 != 0, &mut progress) };
    let closed = unsafe { ntdll::NtClose(input) };
    let error = result.err().unwrap_or_else(|| status_error(closed));
    unsafe { crate::SetLastError(error) };
    i32::from(error == 0)
}

#[repr(C)]
pub struct CopyParameters {
    size: u32,
    flags: u32,
    cancel: *const i32,
    progress: usize,
    context: usize,
}
const _: () = {
    assert!(size_of::<CopyParameters>() == 8 + 3 * size_of::<usize>());
    assert!(core::mem::offset_of!(CopyParameters, cancel) == 8);
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CopyFile2(
    src: *const u16,
    dst: *const u16,
    parameters: *const CopyParameters,
) -> i32 {
    let (flags, cancel) = if parameters.is_null() {
        (0, core::ptr::null())
    } else {
        if unsafe { parameters.cast::<u32>().read() } != size_of::<CopyParameters>() as u32 {
            return 0x80070057u32 as i32;
        }
        let p = unsafe { &*parameters };
        if p.progress != 0 {
            return 0x80070032u32 as i32;
        }
        (p.flags, p.cancel)
    };
    if unsafe { CopyFileExW(src, dst, None, ptr::null_mut(), cancel, flags) } != 0 {
        0
    } else {
        (0x80070000 | (unsafe { crate::GetLastError() } & 0xffff)) as i32
    }
}
