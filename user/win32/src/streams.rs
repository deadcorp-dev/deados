//! Synchronous pipes and file byte-range locks.
use crate::{Handle, SetLastError, Sleep, arch};
use core::ffi::c_void;
use deados_abi as abi;
use deados_bindings::Overlapped;

fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}

fn request(operation: u64, handle: Handle, a: u64, b: u64) -> Result<u64, u32> {
    loop {
        let result =
            unsafe { arch::service(abi::STREAM_SERVICE, &[operation, handle as u64, a, b]) };
        if result == abi::STREAM_WAIT {
            unsafe { Sleep(1) };
            continue;
        }
        if result & abi::STREAM_ERROR != 0 {
            return Err(result as u32);
        }
        return Ok(result);
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreatePipe(
    reader: *mut Handle,
    writer: *mut Handle,
    security: *const c_void,
    size: u32,
) -> i32 {
    if reader.is_null() || writer.is_null() || reader == writer {
        return fail(87);
    }
    let inherit = if security.is_null() {
        false
    } else {
        let word = size_of::<usize>();
        let sa = security.cast::<u8>();
        if unsafe { sa.cast::<u32>().read_unaligned() } as usize != 3 * word {
            return fail(87);
        }
        if unsafe { sa.add(word).cast::<usize>().read_unaligned() } != 0 {
            return fail(50);
        }
        unsafe { sa.add(2 * word).cast::<i32>().read_unaligned() != 0 }
    };
    // The requested size is advisory. The owner uses fixed-capacity queues.
    match request(abi::PIPE_CREATE, usize::from(inherit), size.into(), 0) {
        Ok(pair) => {
            unsafe {
                reader.write(pair as u32 as Handle);
                writer.write((pair >> 32) as Handle)
            };
            1
        }
        Err(error) => fail(error),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PeekNamedPipe(
    handle: Handle,
    buffer: *mut c_void,
    size: u32,
    read: *mut u32,
    available: *mut u32,
    remaining: *mut u32,
) -> i32 {
    let length = if buffer.is_null() { 0 } else { size };
    if crate::channels::kind(handle) == 1 {
        let a = [buffer as u64, length.into(), 0, 0, 0, 0, 0, 0];
        let mut info = [0u32; 3];
        if let Err(e) = crate::channels::call(7, handle, &a, info.as_mut_ptr()) {
            return fail(e);
        }
        for (p, value) in [read, available, remaining].into_iter().zip(info) {
            if !p.is_null() {
                unsafe { p.write(value) };
            }
        }
        return 1;
    }
    let packed = match request(abi::PIPE_PEEK, handle, buffer as u64, length.into()) {
        Ok(value) => value,
        Err(e) => return fail(e),
    };
    let n = packed as u32;
    unsafe {
        if !read.is_null() {
            read.write(n);
        }
        if !available.is_null() {
            available.write((packed >> 32) as u32);
        }
        // Build 26100 reports the byte stream's zero message length minus n.
        if !remaining.is_null() {
            remaining.write(0u32.wrapping_sub(n));
        }
    }
    1
}

pub(crate) unsafe fn open_null(
    name: *const u16,
    access: u32,
    creation: u32,
    flags: u32,
    inherit: bool,
) -> Option<Handle> {
    let name = unsafe { crate::process::units(name, 7) }?;
    let leaf = name
        .strip_prefix(&[92, 92, 46, 92])
        .or_else(|| name.strip_prefix(&[92, 92, 63, 92]))
        .unwrap_or(name);
    if !crate::accounts::same(leaf, "NUL") {
        return None;
    }
    // FILE_FLAG_BACKUP_SEMANTICS has no effect on a character device.
    // FILE_FLAG_OVERLAPPED requests can always complete immediately.
    if creation != 3 || flags & !0x421fffff != 0 || access & !0xc012019f != 0 {
        fail(50);
        return Some(Handle::MAX);
    }
    let rights = u64::from(access & 0x80000001 != 0) | (u64::from(access & 0x40000002 != 0) << 1);
    Some(
        match request(abi::STREAM_OPEN_NULL, usize::from(inherit), rights, 0) {
            Ok(handle) => handle as Handle,
            Err(error) => {
                fail(error);
                Handle::MAX
            }
        },
    )
}

pub(crate) unsafe fn transfer(
    handle: Handle,
    data: *mut c_void,
    count: u32,
    returned: *mut u32,
    write: bool,
) -> i32 {
    match transfer_bytes(handle, data, count, write) {
        Ok(done) => {
            if !returned.is_null() {
                unsafe { returned.write(done) };
            }
            1
        }
        Err((error, done)) => {
            if !returned.is_null() {
                unsafe { returned.write(done) };
            }
            fail(error)
        }
    }
}

fn transfer_bytes(
    handle: Handle,
    data: *mut c_void,
    count: u32,
    write: bool,
) -> Result<u32, (u32, u32)> {
    let op = if write {
        abi::PIPE_WRITE
    } else {
        abi::PIPE_READ
    };
    let mut done = 0;
    loop {
        match request(
            op,
            handle,
            (data as u64).saturating_add(u64::from(done)),
            u64::from(count - done),
        ) {
            Ok(value) => done += value as u32,
            Err(error) => return Err((error, done)),
        }
        if !write || done == count {
            return Ok(done);
        }
    }
}

unsafe fn range(
    handle: Handle,
    flags: u32,
    reserved: u32,
    low: u32,
    high: u32,
    overlapped: *mut Overlapped,
    unlock: bool,
) -> i32 {
    if reserved != 0 || flags & !3 != 0 || overlapped.is_null() {
        return fail(87);
    }
    let offset =
        unsafe { u64::from((*overlapped).offset) | (u64::from((*overlapped).offset_high) << 32) };
    if !unsafe { (*overlapped).event }.is_null() {
        return fail(50);
    }
    let count = u64::from(low) | (u64::from(high) << 32);
    let op = if unlock {
        abi::RANGE_UNLOCK
    } else if flags & 2 != 0 {
        abi::RANGE_EXCLUSIVE
    } else {
        abi::RANGE_SHARED
    };
    loop {
        match request(op, handle, offset, count) {
            Ok(_) => {
                unsafe {
                    (*overlapped).internal = 0;
                    (*overlapped).internal_high = 0;
                }
                return 1;
            }
            Err(33) if !unlock && flags & 1 == 0 => unsafe { Sleep(1) },
            Err(error) => return fail(error),
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LockFileEx(
    handle: Handle,
    flags: u32,
    reserved: u32,
    low: u32,
    high: u32,
    overlapped: *mut deados_bindings::Overlapped,
) -> i32 {
    unsafe { range(handle, flags, reserved, low, high, overlapped, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnlockFileEx(
    handle: Handle,
    reserved: u32,
    low: u32,
    high: u32,
    overlapped: *mut deados_bindings::Overlapped,
) -> i32 {
    unsafe { range(handle, 0, reserved, low, high, overlapped, true) }
}

// The original APIs are synchronous. LockFile requests an exclusive lock
// and fails immediately on a conflicting range.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LockFile(
    file: Handle,
    low: u32,
    high: u32,
    bytes: u32,
    bytes_high: u32,
) -> i32 {
    let start = u64::from(low) | (u64::from(high) << 32);
    let count = u64::from(bytes) | (u64::from(bytes_high) << 32);
    request(abi::RANGE_EXCLUSIVE, file, start, count).map_or_else(fail, |_| 1)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnlockFile(
    file: Handle,
    low: u32,
    high: u32,
    bytes: u32,
    bytes_high: u32,
) -> i32 {
    let start = u64::from(low) | (u64::from(high) << 32);
    let count = u64::from(bytes) | (u64::from(bytes_high) << 32);
    request(abi::RANGE_UNLOCK, file, start, count).map_or_else(fail, |_| 1)
}

/// Synchronous pipes use the same endpoint owner on both the
/// native and Win32 paths. The native API returns NTSTATUS, not LastError.
pub(crate) unsafe fn native_pipe(
    kind: u32,
    handle: Handle,
    io: *mut crate::files::IoStatusBlock,
    data: *mut c_void,
    count: u32,
    write: bool,
) -> i32 {
    if io.is_null() {
        return 0xc0000005u32 as i32;
    }
    let (status, transferred) = if kind == 1 {
        unsafe { crate::channels::synchronous_io(handle, data, count, write) }
    } else {
        match transfer_bytes(handle, data, count, write) {
            Ok(done) => (0u32, done),
            Err((e, done)) => (
                match e {
                    5 => 0xc0000022,
                    6 => 0xc0000008,
                    109 => 0xc000014b,
                    232 => 0xc00000b1,
                    998 => 0xc0000005,
                    _ => 0xc000000d,
                },
                done,
            ),
        }
    };
    unsafe {
        io.write_unaligned(crate::files::IoStatusBlock {
            status,
            information: transferred as usize,
            ..Default::default()
        });
    }
    status as i32
}
