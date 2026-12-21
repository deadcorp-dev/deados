//! Local named pipes over the kernel channel service.
use crate::{GetTickCount64, Handle, Sleep, completion::fail, files::status_error, ntdll};
use core::{ffi::c_void, ptr};

pub(super) fn call(op: u64, h: Handle, a: &[u64; 8], out: *mut u32) -> Result<u32, u32> {
    let s = unsafe {
        ntdll::invoke(
            deados_abi::CHANNEL_SERVICE,
            op,
            h as u64,
            a.as_ptr() as u64,
            out as u64,
            0,
            0,
        )
    };
    if s < 0 {
        Err(status_error(s))
    } else {
        Ok(s as u32)
    }
}
pub(super) fn kind(h: Handle) -> u32 {
    (unsafe { ntdll::invoke(deados_abi::CHANNEL_SERVICE, 0, h as u64, 0, 0, 0, 0) }) as u32
}
unsafe fn name_args(name: *const u16) -> Option<[u64; 8]> {
    if name.is_null() {
        return None;
    }
    for (i, c) in br"\\.\pipe\".iter().enumerate() {
        let x = unsafe { *name.add(i) };
        if x > 127 || !(x as u8).eq_ignore_ascii_case(c) && !(i == 2 && x == 63) {
            return None;
        }
    }
    let body = unsafe { name.add(9) };
    let mut n = 0;
    while n < 248 && unsafe { *body.add(n) } != 0 {
        n += 1
    }
    Some([body as u64, n as u64, 0, 0, 0, 0, 0, 0])
}
fn open(op: u64, a: &[u64; 8]) -> Handle {
    match call(op, 0, a, ptr::null_mut()) {
        Ok(h) => h as usize,
        Err(e) => {
            fail(e);
            usize::MAX
        }
    }
}
pub(super) unsafe fn client(
    name: *const u16,
    access: u32,
    creation: u32,
    flags: u32,
    inherit: bool,
) -> Option<Handle> {
    let mut a = unsafe { name_args(name) }?;
    if creation != 3 || flags & !0xc01fffff != 0 || access & !0xc012019f != 0 {
        fail(87);
        return Some(usize::MAX);
    }
    a[2] = u64::from(flags & 0x40000000)
        | u64::from(access & 0x80000001 != 0)
        | (u64::from(access & 0x40000002 != 0) << 1);
    a[3] = access as u64;
    a[7] = inherit as u64;
    Some(open(2, &a))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateNamedPipeW(
    name: *const u16,
    flags: u32,
    mode: u32,
    max: u32,
    out: u32,
    input: u32,
    timeout: u32,
    security: *const deados_bindings::SecurityAttributes,
) -> Handle {
    let Some(mut a) = (unsafe { name_args(name) }) else {
        fail(123);
        return usize::MAX;
    };
    let mut descriptor = 0;
    if !security.is_null() {
        let sa = unsafe { security.read_unaligned() };
        if sa.length as usize != size_of::<deados_bindings::SecurityAttributes>() {
            fail(87);
            return usize::MAX;
        }
        descriptor = sa.descriptor as usize;
        a[7] = u64::from(sa.inherit != 0);
    }
    a[2] = flags.into();
    a[3] = mode.into();
    a[4] = max.into();
    a[5] = u64::from(out) | (u64::from(input) << 32);
    a[6] = timeout.into();
    match call(1, descriptor, &a, ptr::null_mut()) {
        Ok(h) => h as usize,
        Err(e) => {
            fail(e);
            usize::MAX
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WaitNamedPipeA(name: *const u8, timeout: u32) -> i32 {
    match unsafe { crate::files::WideName::from_ansi(name) } {
        Ok(name) => unsafe { WaitNamedPipeW(name.as_ptr(), timeout) },
        Err(error) => fail(error),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WaitNamedPipeW(name: *const u16, timeout: u32) -> i32 {
    let Some(a) = (unsafe { name_args(name) }) else {
        return fail(123);
    };
    let start = unsafe { GetTickCount64() };
    let mut default = 0;
    loop {
        match call(3, 0, &a, &mut default) {
            Err(e) => return fail(e),
            Ok(0) => return 1,
            _ => {
                let limit = match timeout {
                    0 if default == 0 => 50,
                    0 => default,
                    v => v,
                };
                if limit != u32::MAX
                    && unsafe { GetTickCount64() }.wrapping_sub(start) >= limit as u64
                {
                    return fail(121);
                }
                unsafe { Sleep(1) }
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNamedPipeInfo(
    h: Handle,
    flags: *mut u32,
    out: *mut u32,
    input: *mut u32,
    max: *mut u32,
) -> i32 {
    let mut info = [0u32; 6];
    if let Err(e) = call(4, h, &[0; 8], info.as_mut_ptr()) {
        return fail(e);
    }
    for (p, v) in [flags, out, input, max].into_iter().zip(info) {
        if !p.is_null() {
            unsafe { p.write(v) }
        }
    }
    1
}
unsafe fn pid(h: Handle, out: *mut u32, index: usize) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    let mut info = [0u32; 6];
    if let Err(e) = call(4, h, &[0; 8], info.as_mut_ptr()) {
        return fail(e);
    }
    if info[index] == 0 {
        return fail(233);
    }
    unsafe { out.write(info[index]) }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNamedPipeClientProcessId(h: Handle, out: *mut u32) -> i32 {
    unsafe { pid(h, out, 5) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNamedPipeServerProcessId(h: Handle, out: *mut u32) -> i32 {
    unsafe { pid(h, out, 4) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetNamedPipeHandleState(
    h: Handle,
    mode: *const u32,
    count: *const u32,
    timeout: *const u32,
) -> i32 {
    if mode.is_null() || !count.is_null() || !timeout.is_null() {
        return fail(87);
    }
    let mut a = [0; 8];
    a[0] = unsafe { *mode } as u64;
    call(5, h, &a, ptr::null_mut()).map_or_else(fail, |_| 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DisconnectNamedPipe(h: Handle) -> i32 {
    call(6, h, &[0; 8], ptr::null_mut()).map_or_else(fail, |_| 1)
}
pub(super) unsafe fn transfer(
    mut op: u64,
    h: Handle,
    data: *mut c_void,
    len: u32,
    done: *mut u32,
    ov: *mut c_void,
    reply: *mut c_void,
    cap: u32,
) -> i32 {
    let mut a = [
        data as u64,
        len as u64,
        ov as u64,
        reply as u64,
        cap as u64,
        0,
        0,
        0,
    ];
    if ov.is_null() && matches!(op, 9 | 10) {
        a[6] = unsafe { GetTickCount64() };
    }
    let mut bytes = 0;
    let mut sent = 0;
    loop {
        let result = call(op, h, &a, &mut bytes);
        if !done.is_null() {
            unsafe { done.write(sent + bytes) }
        }
        match result {
            Err(e) => return fail(e),
            Ok(0x103) if !ov.is_null() => return fail(997),
            // A blocking byte-mode write has queued part of the data.
            Ok(0x103) => {
                a[5] = 1;
                sent += bytes;
                a[0] += u64::from(bytes);
                a[1] -= u64::from(bytes)
            }
            // A synchronous transaction has sent the request. Retry only the read.
            Ok(0x104) => {
                op = 9;
                a[0] = a[3];
                a[1] = a[4]
            }
            _ => return 1,
        }
        unsafe { Sleep(1) }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConnectNamedPipe(h: Handle, ov: *mut c_void) -> i32 {
    unsafe {
        transfer(
            8,
            h,
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            ov,
            ptr::null_mut(),
            0,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TransactNamedPipe(
    h: Handle,
    input: *const c_void,
    len: u32,
    output: *mut c_void,
    capacity: u32,
    done: *mut u32,
    ov: *mut c_void,
) -> i32 {
    unsafe { transfer(11, h, input.cast_mut(), len, done, ov, output, capacity) }
}

// Native object attributes and pipe options are not interchangeable with
// the Win32 name packet used by CreateNamedPipeW.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtCreateNamedPipeFile(
    output: *mut Handle,
    access: u32,
    attributes: *const c_void,
    io: *mut c_void,
    share: u32,
    disposition: u32,
    options: u32,
    kind: u32,
    read_mode: u32,
    completion: u32,
    instances: u32,
    inbound: u32,
    outbound: u32,
    timeout: *const i64,
) -> u32 {
    if disposition != 2
        || options != 0
        || kind != 0
        || read_mode != 0
        || completion != 0
        || instances != 1
        || timeout.is_null()
    {
        return 0xc00000bb;
    }
    let packet = [
        output as u64,
        attributes as u64,
        io as u64,
        u64::from(access),
        u64::from(share),
        u64::from(outbound) | (u64::from(inbound) << 32),
        timeout as u64,
    ];
    unsafe {
        ntdll::invoke(
            deados_abi::CHANNEL_SERVICE,
            deados_abi::CHANNEL_CREATE_UNNAMED,
            packet.as_ptr() as u64,
            0,
            0,
            0,
            0,
        ) as u32
    }
}

pub(super) unsafe fn synchronous_io(
    h: Handle,
    data: *mut c_void,
    len: u32,
    write: bool,
) -> (u32, u32) {
    let mut args = [
        data as u64,
        u64::from(len),
        0,
        0,
        0,
        0,
        unsafe { GetTickCount64() },
        0,
    ];
    let mut done = 0u32;
    loop {
        let status = unsafe {
            ntdll::invoke(
                deados_abi::CHANNEL_SERVICE,
                if write { 10 } else { 9 },
                h as u64,
                args.as_ptr() as u64,
                &mut done as *mut u32 as u64,
                0,
                0,
            )
        } as u32;
        if status != 0x103 {
            return (status, done);
        }
        args[5] = 1;
        unsafe { Sleep(1) };
    }
}
