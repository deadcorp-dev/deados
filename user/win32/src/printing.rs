//! The local printer set is empty. No printer, job or ticket handle can be issued.
use crate::{Handle, SetLastError};
use core::ffi::c_void;

fn failure(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumPrintersW(
    flags: u32,
    name: *const u16,
    level: u32,
    _buffer: *mut u8,
    _size: u32,
    needed: *mut u32,
    returned: *mut u32,
) -> i32 {
    if needed.is_null() || returned.is_null() {
        return failure(87);
    }
    if !matches!(level, 1 | 2 | 4 | 5) {
        return failure(124);
    }
    // Local printers and the current user's connections only.
    if flags == 0 || flags & !(2 | 4) != 0 || !name.is_null() {
        return failure(50);
    }
    unsafe {
        needed.write(0);
        returned.write(0);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDefaultPrinterW(_name: *mut u16, size: *mut u32) -> i32 {
    failure(if size.is_null() { 87 } else { 2 })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenPrinterW(
    name: *const u16,
    out: *mut Handle,
    _defaults: *const c_void,
) -> i32 {
    if out.is_null() {
        return failure(87);
    }
    unsafe {
        out.write(0);
    }
    failure(if name.is_null() { 50 } else { 1801 })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ClosePrinter(_: Handle) -> i32 {
    failure(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPrinterDriverW(
    _: Handle,
    _environment: *const u16,
    _level: u32,
    _driver: *mut u8,
    _size: u32,
    _needed: *mut u32,
) -> i32 {
    failure(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DocumentPropertiesW(
    _: Handle,
    _printer: Handle,
    _name: *const u16,
    _output: *mut c_void,
    _input: *const c_void,
    _mode: u32,
) -> i32 {
    failure(6);
    -1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StartDocW(_dc: Handle, _doc: *const c_void) -> i32 {
    failure(50);
    -1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StartPage(_dc: Handle) -> i32 {
    failure(50);
    -1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EndPage(_dc: Handle) -> i32 {
    failure(50);
    -1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AbortDoc(_dc: Handle) -> i32 {
    failure(50);
    -1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EndDoc(_dc: Handle) -> i32 {
    failure(50);
    -1
}

const E_HANDLE: i32 = 0x80070006u32 as i32;
const E_INVALIDARG: i32 = 0x80070057u32 as i32;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PTOpenProvider(
    printer: *const u16,
    _version: u32,
    out: *mut Handle,
) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        out.write(0);
    }
    if printer.is_null() {
        E_INVALIDARG
    } else {
        0x80070709u32 as i32
    } // ERROR_INVALID_PRINTER_NAME
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PTCloseProvider(_: Handle) -> i32 {
    E_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PTReleaseMemory(_buffer: *mut c_void) -> i32 {
    E_INVALIDARG
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PTGetPrintCapabilities(
    _: Handle,
    _ticket: *mut c_void,
    _out: *mut c_void,
    _error: *mut *mut u16,
) -> i32 {
    E_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PTMergeAndValidatePrintTicket(
    _: Handle,
    _base: *mut c_void,
    _delta: *mut c_void,
    _scope: u32,
    _out: *mut c_void,
    _error: *mut *mut u16,
) -> i32 {
    E_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PTConvertDevModeToPrintTicket(
    _: Handle,
    _size: u32,
    _mode: *const c_void,
    _scope: u32,
    _ticket: *mut c_void,
) -> i32 {
    E_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PTConvertPrintTicketToDevMode(
    _: Handle,
    _ticket: *mut c_void,
    _base: u32,
    _scope: u32,
    _size: *mut u32,
    _mode: *mut *mut c_void,
    _error: *mut *mut u16,
) -> i32 {
    E_HANDLE
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StartDocA(dc: crate::Handle, doc: *const core::ffi::c_void) -> i32 {
    unsafe { StartDocW(dc, doc) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPrinterW(
    _printer: Handle,
    _level: u32,
    _buffer: *mut u8,
    _size: u32,
    _needed: *mut u32,
) -> i32 {
    failure(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeviceCapabilitiesW(
    _device: *const u16,
    _port: *const u16,
    _capability: u16,
    _output: *mut u16,
    _mode: *const c_void,
) -> i32 {
    failure(1801);
    -1
}
