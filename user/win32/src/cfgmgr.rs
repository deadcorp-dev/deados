//! Local read-only configuration manager over the retained kernel PnP owner.
//! The public API uses CONFIGRET, character counts for the multi-string list,
//! and byte counts/type codes for registry properties.
use alloc::vec::Vec;
use core::{arch::asm, ffi::c_void, mem::MaybeUninit, ptr};
use deados_abi as abi;
use deados_bindings::cfgmgr32::*;

fn query(index: usize) -> Result<Option<abi::DeviceQuery>, ConfigRet> {
    let mut result = MaybeUninit::<abi::DeviceQuery>::uninit();
    let status: u64;
    unsafe {
        asm!("syscall", inlateout("rax") abi::DEVICE_QUERY_SERVICE => status,
            in("r10") index, in("rdx") result.as_mut_ptr(), lateout("rcx") _, lateout("r11") _);
        match status {
            0 => Ok(None),
            1 => Ok(Some(result.assume_init())),
            _ => Err(CR_FAILURE),
        }
    }
}
fn counted(units: &[u16]) -> &[u16] {
    &units[..units.iter().position(|&u| u == 0).unwrap_or(units.len())]
}
fn list(filter: *const u16, flags: u32) -> Result<Vec<u16>, ConfigRet> {
    if !filter.is_null() || flags & !CM_GETIDLIST_FILTER_PRESENT != 0 {
        return Err(CR_INVALID_FLAG);
    }
    let mut out = Vec::new();
    for index in 0..=abi::DEVICE_NODE_LIMIT {
        let Some(node) = query(index)? else {
            out.try_reserve(2).map_err(|_| CR_OUT_OF_MEMORY)?;
            if out.is_empty() {
                out.push(0);
            }
            out.push(0);
            return Ok(out);
        };
        if flags & CM_GETIDLIST_FILTER_PRESENT != 0 && node.present == 0 {
            continue;
        }
        let instance = counted(&node.instance);
        out.try_reserve(instance.len() + 1)
            .map_err(|_| CR_OUT_OF_MEMORY)?;
        out.extend_from_slice(instance);
        out.push(0);
    }
    Err(CR_FAILURE)
}
fn node(id: DevInst) -> Result<abi::DeviceQuery, ConfigRet> {
    if id == 0 {
        return Err(CR_NO_SUCH_DEVNODE);
    }
    query(id as usize - 1)?
        .filter(|n| n.devinst == id)
        .ok_or(CR_NO_SUCH_DEVNODE)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_Device_ID_List_SizeW(
    length: *mut u32,
    filter: *const u16,
    flags: u32,
) -> ConfigRet {
    if length.is_null() {
        return CR_INVALID_POINTER;
    }
    match list(filter, flags) {
        Ok(out) => {
            unsafe { length.write(out.len() as u32) };
            CR_SUCCESS
        }
        Err(e) => e,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_Device_ID_ListW(
    filter: *const u16,
    buffer: *mut u16,
    length: u32,
    flags: u32,
) -> ConfigRet {
    if buffer.is_null() {
        return CR_INVALID_POINTER;
    }
    match list(filter, flags) {
        Ok(out) if length as usize >= out.len() => {
            unsafe { ptr::copy_nonoverlapping(out.as_ptr(), buffer, out.len()) };
            CR_SUCCESS
        }
        Ok(_) => CR_BUFFER_SMALL,
        Err(e) => e,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Locate_DevNodeW(
    output: *mut DevInst,
    instance: *const u16,
    flags: u32,
) -> ConfigRet {
    if output.is_null() || instance.is_null() {
        return CR_INVALID_POINTER;
    }
    if flags != 0 && flags != 1 {
        return CR_INVALID_FLAG;
    }
    let Some(name) = (unsafe { crate::process::units(instance, 127) }) else {
        return CR_NO_SUCH_DEVNODE;
    };
    for index in 0..=abi::DEVICE_NODE_LIMIT {
        match query(index) {
            Ok(Some(n)) => {
                if (flags == 1 || n.present != 0)
                    && counted(&n.instance).iter().copied().eq(name
                        .iter()
                        .copied()
                        .map(|u| if (97..=122).contains(&u) { u - 32 } else { u }))
                {
                    unsafe { output.write(n.devinst) };
                    return CR_SUCCESS;
                }
            }
            Ok(None) => break,
            Err(e) => return e,
        }
    }
    CR_NO_SUCH_DEVNODE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_DevNode_Status(
    status: *mut u32,
    problem: *mut u32,
    id: DevInst,
    flags: u32,
) -> ConfigRet {
    if status.is_null() || problem.is_null() {
        return CR_INVALID_POINTER;
    }
    if flags != 0 {
        return CR_INVALID_FLAG;
    }
    match node(id) {
        Ok(n) => {
            unsafe {
                status.write(n.status);
                problem.write(n.problem);
            }
            CR_SUCCESS
        }
        Err(e) => e,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_DevNode_Registry_PropertyW(
    id: DevInst,
    property: u32,
    kind: *mut u32,
    buffer: *mut c_void,
    bytes: *mut u32,
    flags: u32,
) -> ConfigRet {
    if bytes.is_null() {
        return CR_INVALID_POINTER;
    }
    if flags != 0 {
        return CR_INVALID_FLAG;
    }
    let n = match node(id) {
        Ok(n) => n,
        Err(e) => return e,
    };
    let (units, registry_type, terminators): (&[u16], u32, usize) = match property {
        CM_DRP_DEVICEDESC => (&n.description, 1, 1),
        CM_DRP_HARDWAREID => (&n.hardware, 7, 2),
        CM_DRP_SERVICE => (&n.service, 1, 1),
        CM_DRP_CLASS => (&n.class, 1, 1),
        _ => return CR_INVALID_PROPERTY,
    };
    let units = counted(units);
    if units.is_empty() {
        return CR_NO_SUCH_VALUE;
    }
    let required = ((units.len() + terminators) * 2) as u32;
    unsafe {
        let capacity = bytes.read();
        bytes.write(required);
        if !kind.is_null() {
            kind.write(registry_type);
        }
        if buffer.is_null() || capacity < required {
            return CR_BUFFER_SMALL;
        }
        ptr::copy_nonoverlapping(
            units.as_ptr().cast::<u8>(),
            buffer.cast::<u8>(),
            units.len() * 2,
        );
        ptr::write_bytes(buffer.cast::<u8>().add(units.len() * 2), 0, terminators * 2);
    }
    CR_SUCCESS
}
