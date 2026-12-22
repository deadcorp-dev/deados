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
    let status = unsafe {
        NtDuplicateObject(
            source_process,
            source,
            target_process,
            output,
            desired_access,
            if inherit != 0 { 2 } else { 0 },
            options,
        )
    };
    if status < 0 {
        unsafe { SetLastError(status_error(status)) };
        return 0;
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtDuplicateObject(
    source_process: Handle,
    source: Handle,
    target_process: Handle,
    output: *mut Handle,
    desired_access: u32,
    attributes: u32,
    options: u32,
) -> i32 {
    // OBJ_INHERIT is the only explicit attribute in the handle request.
    if attributes & !2 != 0 {
        return 0xc00000bbu32 as i32;
    }
    let request = abi::HandleDuplicate {
        source_process: signed(source_process),
        source: signed(source),
        target_process: signed(target_process),
        output: output as u64,
        desired_access,
        inherit: u32::from(attributes != 0),
        options,
        reserved: 0,
    };
    unsafe {
        invoke(
            abi::HANDLE_SERVICE,
            abi::HANDLE_DUPLICATE,
            (&raw const request) as u64,
            0,
            0,
            0,
            0,
        )
    }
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
