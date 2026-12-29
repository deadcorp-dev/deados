//! COM10 and COM11 are a local null-modem pair. The provider does not
//! address physical hardware or the serial port used for kernel logging.
use crate::{Handle, channels::call, completion, completion::fail, files};
use core::{ffi::c_void, ptr};
use deados_abi::SerialDcb;

pub(super) unsafe fn open(
    name: *const u16,
    access: u32,
    share: u32,
    creation: u32,
    flags: u32,
    inherit: bool,
) -> Option<Handle> {
    if name.is_null() {
        return None;
    }
    let mut p = name;
    if unsafe { *p } == 92 {
        for c in br"\\.\" {
            if unsafe { *p } != *c as u16 {
                return None;
            }
            p = unsafe { p.add(1) }
        }
    }
    for c in b"COM1" {
        let unit = unsafe { *p };
        if unit > 127 || !(unit as u8).eq_ignore_ascii_case(c) {
            return None;
        }
        p = unsafe { p.add(1) }
    }
    let side = unsafe { *p }.wrapping_sub(48);
    if side > 1 || unsafe { *p.add(1) } != 0 {
        return None;
    }
    if share != 0 || creation != 3 || flags & !0xc00000ff != 0 || access & !0xc0000000 != 0 {
        fail(87);
        return Some(usize::MAX);
    }
    let rights = u64::from(access & 0x80000000 != 0) | u64::from(access & 0x40000000 != 0) << 1;
    let a = [
        side.into(),
        rights,
        inherit as u64,
        (flags & 0x40000000).into(),
        0,
        0,
        0,
        0,
    ];
    Some(match call(12, 0, &a, ptr::null_mut()) {
        Ok(h) => h as usize,
        Err(e) => {
            fail(e);
            usize::MAX
        }
    })
}
fn control(op: u64, h: Handle, value: u64, out: *mut u32) -> Result<u32, u32> {
    call(op, h, &[value, 0, 0, 0, 0, 0, 0, 0], out)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCommState(h: Handle, dcb: *mut SerialDcb) -> i32 {
    control(13, h, 0, dcb.cast()).map_or_else(fail, |_| 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCommState(h: Handle, dcb: *const SerialDcb) -> i32 {
    control(14, h, dcb as u64, ptr::null_mut()).map_or_else(fail, |_| 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCommTimeouts(h: Handle, timeouts: *const u32) -> i32 {
    control(15, h, timeouts as u64, ptr::null_mut()).map_or_else(fail, |_| 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCommModemStatus(h: Handle, out: *mut u32) -> i32 {
    control(17, h, 0, out).map_or_else(fail, |_| 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ClearCommError(h: Handle, errors: *mut u32, state: *mut u32) -> i32 {
    let mut info = [0u32; 4];
    if let Err(e) = control(18, h, 0, info.as_mut_ptr()) {
        return fail(e);
    }
    if !errors.is_null() {
        unsafe { errors.write(info[0]) }
    }
    if !state.is_null() {
        unsafe { ptr::copy_nonoverlapping(info.as_ptr().add(1), state, 3) }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EscapeCommFunction(h: Handle, code: u32) -> i32 {
    control(19, h, code.into(), ptr::null_mut()).map_or_else(fail, |_| 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCommBreak(h: Handle) -> i32 {
    unsafe { EscapeCommFunction(h, 8) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ClearCommBreak(h: Handle) -> i32 {
    unsafe { EscapeCommFunction(h, 9) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PurgeComm(h: Handle, flags: u32) -> i32 {
    control(20, h, flags.into(), ptr::null_mut()).map_or_else(fail, |_| 1)
}

fn ioctl_status(result: Result<u32, u32>) -> u32 {
    match result {
        Ok(_) => 0,
        Err(1) => 0xc0000010,
        Err(122) => 0xc0000023,
        Err(6) => 0xc0000008,
        Err(50) => 0xc00000bb,
        _ => 0xc000000d,
    }
}

unsafe fn ioctl(
    h: Handle,
    code: u32,
    input: *const c_void,
    len: u32,
    out: *mut c_void,
    cap: u32,
) -> Result<u32, u32> {
    // FSCTL_GET_COMPRESSION. Only uncompressed storage is available.
    if code == 0x9003c {
        let mut basic = [0u64; 5];
        let mut io = files::IoStatusBlock::default();
        let s =
            unsafe { files::NtQueryInformationFile(h, &mut io, basic.as_mut_ptr().cast(), 40, 4) };
        if s < 0 {
            return Err(files::status_error(s));
        }
        if cap < 2 || out.is_null() {
            return Err(122);
        }
        if basic[4] & 0x800 != 0 {
            return Err(50);
        }
        unsafe { out.cast::<u16>().write_unaligned(0) }
        return Ok(2);
    }
    // ntddser.h, FILE_DEVICE_SERIAL_PORT / METHOD_BUFFERED.
    let (op, need, produced) = match code {
        0x1b0004 => (22, 4, 0),
        0x1b001c => (15, 20, 0),
        0x1b0020 => (16, 0, 20),
        0x1b0050 => (21, 0, 4),
        0x1b0068 => (17, 0, 4),
        _ => return Err(1),
    };
    if cap < produced
        || len < need
        || need != 0 && input.is_null()
        || produced != 0 && out.is_null()
    {
        return Err(122);
    }
    let value = if op == 22 {
        (unsafe { input.cast::<u32>().read_unaligned() }) as u64
    } else {
        input as u64
    };
    control(op, h, value, out.cast())?;
    Ok(produced)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeviceIoControl(
    h: Handle,
    code: u32,
    input: *const c_void,
    len: u32,
    out: *mut c_void,
    cap: u32,
    done: *mut u32,
    ov: *mut c_void,
) -> i32 {
    if done.is_null() && ov.is_null() {
        return fail(87);
    }
    if !done.is_null() {
        unsafe { done.write(0) }
    }
    if !ov.is_null() {
        if let Err(e) = completion::call(7, h, ov as u64, 0) {
            return fail(e);
        }
    }
    let result = unsafe { ioctl(h, code, input, len, out, cap) };
    if !ov.is_null() {
        let status = ioctl_status(result);
        if let Err(e) = completion::call(
            9,
            h,
            ov as u64,
            (u64::from(status) << 32) | u64::from(result.unwrap_or(0)),
        ) {
            return fail(e);
        }
    }
    match result {
        Ok(n) => {
            if !done.is_null() {
                unsafe { done.write(n) }
            }
            1
        }
        Err(e) => fail(e),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtDeviceIoControlFile(
    h: Handle,
    event: Handle,
    apc: Option<files::IoApcRoutine>,
    context: *mut c_void,
    io: *mut files::IoStatusBlock,
    code: u32,
    input: *const c_void,
    len: u32,
    out: *mut c_void,
    cap: u32,
) -> i32 {
    if io.is_null() {
        return 0xc0000005u32 as i32;
    }
    if event != 0 || apc.is_some() || !context.is_null() {
        return 0xc00000bbu32 as i32;
    }
    let result = unsafe { ioctl(h, code, input, len, out, cap) };
    let status = ioctl_status(result);
    unsafe {
        io.write(files::IoStatusBlock {
            status,
            information: result.unwrap_or(0) as usize,
            ..Default::default()
        })
    };
    status as i32
}
