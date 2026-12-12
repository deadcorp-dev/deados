//! Win32 handle ownership and metadata.
use crate::{Handle, SetLastError, arch::signed, files::status_error, ntdll::invoke};
use deados_abi as abi;

fn handle_service(operation: u64, a: u64, b: u64, c: u64) -> i32 {
    let status = unsafe { invoke(abi::HANDLE_SERVICE, operation, a, b, c, 0, 0) };
    if status < 0 {
        unsafe { SetLastError(status_error(status)) };
        0
    } else {
        1
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DuplicateHandle(
    source_process: Handle,
    source: Handle,
    target_process: Handle,
    output: *mut Handle,
    desired_access: u32,
    inherit: i32,
    options: u32,
) -> i32 {
    let request = abi::HandleDuplicate {
        source_process: signed(source_process),
        source: signed(source),
        target_process: signed(target_process),
        output: output as u64,
        desired_access,
        inherit: u32::from(inherit != 0),
        options,
        reserved: 0,
    };
    handle_service(abi::HANDLE_DUPLICATE, (&raw const request) as u64, 0, 0)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetHandleInformation(handle: Handle, flags: *mut u32) -> i32 {
    handle_service(abi::HANDLE_GET_INFORMATION, signed(handle), flags as u64, 0)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetHandleInformation(handle: Handle, mask: u32, flags: u32) -> i32 {
    handle_service(
        abi::HANDLE_SET_INFORMATION,
        signed(handle),
        u64::from(mask),
        u64::from(flags),
    )
}
