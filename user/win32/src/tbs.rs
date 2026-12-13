//! No TPM transport is exposed by the current hardware profile.
//! Never consume command buffers without a valid TBS context.
use crate::Handle;

const TPM_NOT_FOUND: u32 = 0x8028400f;
const INVALID_CONTEXT: u32 = 0x80284004;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn Tbsi_GetDeviceInfo(_size: u32, _info: *mut u8) -> u32 {
    TPM_NOT_FOUND
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn Tbsi_Context_Create(params: *const u32, out: *mut Handle) -> u32 {
    if params.is_null() || out.is_null() {
        0x80284002
    } else {
        TPM_NOT_FOUND
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn Tbsip_Context_Close(_context: Handle) -> u32 {
    INVALID_CONTEXT
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn Tbsip_Submit_Command(
    _context: Handle,
    _locality: u32,
    _priority: u32,
    _command: *const u8,
    _size: u32,
    _result: *mut u8,
    _bytes: *mut u32,
) -> u32 {
    INVALID_CONTEXT
}
