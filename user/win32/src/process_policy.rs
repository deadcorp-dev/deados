//! Process policy requests use kernel handles and native process lifetime.
use crate::{Handle, SetLastError, arch, ntdll};
fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}
fn policy(process: Handle, op: u64, value: u32, flags: u32) -> Option<u32> {
    let status = unsafe {
        ntdll::invoke(
            deados_abi::PROCESS_POLICY_SERVICE,
            arch::signed(process),
            op,
            u64::from(value),
            u64::from(flags),
            0,
            0,
        )
    };
    if status < 0 {
        fail(crate::files::status_error(status));
        None
    } else {
        Some(status as u32)
    }
}
#[repr(C)]
struct Machine {
    machine: u16,
    reserved: u16,
    attributes: u32,
}
const _: () = {
    assert!(size_of::<Machine>() == 8);
    assert!(core::mem::offset_of!(Machine, attributes) == 4);
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessInformation(
    process: Handle,
    class: u32,
    out: *mut u32,
    len: u32,
) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    match class {
        0 if len == 4 => {
            let Some(priority) = policy(process, 0, 0, 0) else {
                return 0;
            };
            unsafe { out.write_unaligned(priority) }
        }
        9 if len == 8 => {
            let Some(machine) = policy(process, 5, 0, 0) else {
                return 0;
            };
            unsafe {
                out.cast::<Machine>().write_unaligned(Machine {
                    machine: machine as u16,
                    reserved: 0,
                    attributes: if machine == 0x8664 { 3 } else { 1 },
                })
            }
        }
        _ => return fail(87),
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetProcessInformation(
    process: Handle,
    class: u32,
    value: *const u32,
    len: u32,
) -> i32 {
    if class != 0 || len != 4 || value.is_null() {
        return fail(87);
    }
    policy(process, 1, unsafe { value.read_unaligned() }, 0).is_some() as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetProcessShutdownParameters(level: u32, flags: u32) -> i32 {
    policy(usize::MAX, 4, level, flags).is_some() as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessMitigationPolicy(
    process: Handle,
    class: u32,
    out: *mut u32,
    len: usize,
) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    match (class, len) {
        (5, 8 | 16) => {
            if policy(process, 5, 0, 0).is_none() {
                return 0;
            }
            // Creation policy capabilities. NX is enforced on both ABIs.
            // Live dynamic-code restrictions use a separate service.
            unsafe {
                out.cast::<u64>().write_unaligned(1);
                if len == 16 {
                    out.cast::<u64>().add(1).write_unaligned(0)
                }
            }
        }
        (2 | 13, 4) => {
            // ProcessDynamicCodePolicy and ProcessChildProcessPolicy.
            let op = if class == 2 { 2 } else { 6 };
            let Some(bits) = policy(process, op, 0, 0) else {
                return 0;
            };
            unsafe { out.write_unaligned(bits) }
        }
        (3, 4) => {
            // ProcessStrictHandleCheckPolicy always has both flags.
            let Some(enabled) = policy(process, 9, 0, 0) else {
                return 0;
            };
            unsafe { out.write_unaligned(enabled * 3) }
        }
        (8, 4) => {
            // ProcessSignaturePolicy. Windows also reports MitigationOptIn.
            let Some(enabled) = policy(process, 7, 0, 0) else {
                return 0;
            };
            unsafe { out.write_unaligned(enabled * 5) }
        }
        (0, 8) => {
            if policy(process, 5, 0, 0).is_none() {
                return 0;
            }
            // Both native and compat processes always use NX paging.
            unsafe { out.cast::<[u32; 2]>().write_unaligned([1, 1]) }
        }
        (15, 4) => {
            // ProcessUserShadowStackPolicy. No user shadow stacks are
            // provisioned, including for children requesting ALWAYS_OFF.
            if policy(process, 5, 0, 0).is_none() {
                return 0;
            }
            unsafe { out.write_unaligned(0) }
        }
        _ => return fail(87),
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetProcessMitigationPolicy(
    class: u32,
    value: *const u32,
    len: usize,
) -> i32 {
    if !matches!(class, 2 | 3 | 8) || len != 4 || value.is_null() {
        return fail(87);
    }
    let value = unsafe { value.read_unaligned() };
    if class == 8 {
        // ProcessSignaturePolicy has five defined bits.
        if value & !0x1f != 0 {
            return fail(87);
        }
        return policy(usize::MAX, 8, value, 0).is_some() as i32;
    }
    if class == 3 {
        // Raising the exception and enabling it permanently are one setting.
        return match value {
            0 | 3 => policy(usize::MAX, 10, value & 1, 0).is_some() as i32,
            _ => fail(87),
        };
    }
    policy(usize::MAX, 3, value, 0).is_some() as i32
}
use deados_bindings::SystemPowerStatus;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemPowerStatus(out: *mut SystemPowerStatus) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    let Some(status) = crate::power::call(7, 0, 0, 0) else {
        return 0;
    };
    let [line, battery, percent, _] = status.to_le_bytes();
    unsafe {
        out.write_unaligned(SystemPowerStatus {
            line,
            battery,
            percent,
            saver: 0,
            remaining: u32::MAX,
            full: u32::MAX,
        })
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProductInfo(
    major: u32,
    _minor: u32,
    _sp_major: u32,
    _sp_minor: u32,
    out: *mut u32,
) -> i32 {
    if major < 6 || out.is_null() {
        return fail(87);
    }
    // DeadOS has no licensed Windows edition. PRODUCT_UNDEFINED explicitly
    // represents an unknown product in the SDK.
    unsafe { out.write_unaligned(0) };
    1
}

// The fixed NX policy cannot be changed after process creation.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetProcessDEPPolicy(flags: u32) -> i32 {
    if cfg!(target_pointer_width = "64") {
        return fail(50);
    }
    if flags & !3 != 0 || flags == 2 {
        return fail(87);
    }
    fail(5)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetSystemPowerState(_suspend: i32, _force: i32) -> i32 {
    // The guest has no suspend or hibernation path.
    fail(50)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ShutdownBlockReasonCreate(_window: Handle, _reason: *const u16) -> i32 {
    // No shutdown veto protocol in the desktop session.
    fail(50)
}
