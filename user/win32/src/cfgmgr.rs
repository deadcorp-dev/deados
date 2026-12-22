//! Local read-only configuration manager over the retained kernel PnP owner.
//! The public API uses CONFIGRET, character counts for the multi-string list,
//! and byte counts/type codes for registry properties.
use alloc::vec::Vec;
use core::{ffi::c_void, mem::MaybeUninit, ptr};
use deados_abi as abi;
use deados_bindings::cfgmgr32::*;

pub(super) fn query(index: usize) -> Result<Option<abi::DeviceQuery>, ConfigRet> {
    let mut result = MaybeUninit::<abi::DeviceQuery>::uninit();
    unsafe {
        let status = crate::arch::service(
            abi::DEVICE_QUERY_SERVICE,
            &[index as u64, result.as_mut_ptr() as u64],
        );
        match status {
            0 => Ok(None),
            1 => Ok(Some(result.assume_init())),
            _ => Err(CR_FAILURE),
        }
    }
}
pub(super) fn counted(units: &[u16]) -> &[u16] {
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
const ROOT: DevInst = abi::DEVICE_ROOT;
const ROOT_NAME: &[u8] = br"HTREE\ROOT\0";

pub(super) fn node(id: DevInst) -> Result<abi::DeviceQuery, ConfigRet> {
    if id == ROOT {
        let mut instance = [0; 128];
        for (u, &c) in instance.iter_mut().zip(ROOT_NAME) {
            *u = u16::from(c);
        }
        return Ok(abi::DeviceQuery {
            devinst: ROOT,
            instance,
            present: 1,
            status: DN_STARTED,
            problem: 0,
            hardware: [0; 128],
            service: [0; 32],
            description: [0; 64],
            class: [0; 32],
        });
    }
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
    if output.is_null() {
        return CR_INVALID_POINTER;
    }
    if flags != 0 && flags != 1 {
        return CR_INVALID_FLAG;
    }
    if instance.is_null() {
        unsafe { output.write(ROOT) };
        return CR_SUCCESS;
    }
    let Some(name) = (unsafe { crate::process::units(instance, 127) }) else {
        return CR_NO_SUCH_DEVNODE;
    };
    if name.is_empty()
        || name
            .iter()
            .copied()
            .eq(ROOT_NAME.iter().copied().map(u16::from))
    {
        unsafe { output.write(ROOT) };
        return CR_SUCCESS;
    }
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

fn parent(id: DevInst) -> Result<DevInst, ConfigRet> {
    if id == ROOT {
        return Err(CR_NO_SUCH_DEVNODE);
    }
    let value = unsafe { crate::arch::service(abi::DEVICE_PARENT_SERVICE, &[u64::from(id)]) };
    DevInst::try_from(value).map_err(|_| CR_INVALID_DEVNODE)
}

unsafe fn relative(out: *mut DevInst, id: DevInst, flags: u32, child: bool) -> ConfigRet {
    if out.is_null() {
        return CR_INVALID_POINTER;
    }
    if id == 0 {
        return CR_INVALID_DEVNODE;
    }
    if flags != 0 {
        return CR_INVALID_FLAG;
    }
    unsafe { out.write(0) };
    let (wanted, start) = if child {
        if node(id).is_err() {
            return CR_INVALID_DEVNODE;
        }
        (id, 0)
    } else {
        match parent(id) {
            Ok(p) => (p, id as usize),
            Err(e) => return e,
        }
    };
    for index in start..=abi::DEVICE_NODE_LIMIT {
        match query(index) {
            Ok(Some(n)) if n.present != 0 => {
                match parent(n.devinst) {
                    Ok(p) if p != wanted => continue,
                    Err(e) => return e,
                    _ => {}
                }
                unsafe { out.write(n.devinst) };
                return CR_SUCCESS;
            }
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(e) => return e,
        }
    }
    CR_NO_SUCH_DEVNODE
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_Child(
    out: *mut DevInst,
    id: DevInst,
    flags: u32,
) -> ConfigRet {
    unsafe { relative(out, id, flags, true) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_Sibling(
    out: *mut DevInst,
    id: DevInst,
    flags: u32,
) -> ConfigRet {
    unsafe { relative(out, id, flags, false) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_Device_IDW(
    id: DevInst,
    out: *mut u16,
    count: u32,
    flags: u32,
) -> ConfigRet {
    if id == 0 {
        return CR_INVALID_DEVNODE;
    }
    if out.is_null() || count == 0 {
        return CR_INVALID_POINTER;
    }
    if flags != 0 {
        return CR_INVALID_FLAG;
    }
    let Ok(device) = node(id) else {
        return CR_INVALID_DEVNODE;
    };
    let len = counted(&device.instance).len() + 1;
    let n = len.min(count as usize);
    unsafe { ptr::copy_nonoverlapping(device.instance.as_ptr(), out, n) };
    if n < len { CR_BUFFER_SMALL } else { CR_SUCCESS }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Open_DevNode_Key(
    id: DevInst,
    _access: u32,
    _profile: u32,
    disposition: u32,
    out: *mut crate::Handle,
    flags: u32,
) -> ConfigRet {
    if id == 0 {
        return CR_INVALID_DEVNODE;
    }
    if out.is_null() {
        return CR_INVALID_POINTER;
    }
    if flags & !0x301 != 0 || flags & 0x300 == 0x300 {
        return CR_INVALID_FLAG;
    }
    if disposition > 1 {
        return CR_INVALID_DATA;
    }
    if id == ROOT || node(id).is_err() {
        return CR_INVALID_DEVNODE;
    }
    // The local inventory owns no hardware or software registry keys.
    // The read-only boot hives cannot create one on demand.
    if disposition == 0 {
        CR_FAILURE
    } else {
        CR_NO_SUCH_REGISTRY_KEY
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_Parent(
    out: *mut DevInst,
    id: DevInst,
    flags: u32,
) -> ConfigRet {
    if out.is_null() {
        return CR_INVALID_POINTER;
    }
    if flags != 0 {
        return CR_INVALID_FLAG;
    }
    match parent(id) {
        Ok(p) => {
            unsafe { out.write(p) };
            CR_SUCCESS
        }
        Err(e) => e,
    }
}

// No device interface links are published. An empty MULTI_SZ takes
// one WCHAR, as observed on NT 10 for an unregistered interface class.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_Device_Interface_List_SizeW(
    out: *mut u32,
    g: *const [u32; 4],
    _: *const u16,
    flags: u32,
) -> ConfigRet {
    if out.is_null() || g.is_null() {
        return CR_INVALID_POINTER;
    }
    if flags > 1 {
        return CR_INVALID_FLAG;
    }
    unsafe { out.write(1) };
    CR_SUCCESS
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_Device_Interface_ListW(
    g: *const [u32; 4],
    id: *const u16,
    out: *mut u16,
    count: u32,
    flags: u32,
) -> ConfigRet {
    if out.is_null() {
        return CR_INVALID_POINTER;
    }
    let mut size = 0;
    let status = unsafe { CM_Get_Device_Interface_List_SizeW(&mut size, g, id, flags) };
    if status != 0 {
        return status;
    }
    if count < size {
        return CR_BUFFER_SMALL;
    }
    unsafe { out.write(0) };
    CR_SUCCESS
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_Device_Interface_PropertyW(
    path: *const u16,
    key: *const [u32; 5],
    kind: *mut u32,
    _: *mut u8,
    size: *mut u32,
    flags: u32,
) -> ConfigRet {
    if path.is_null() || key.is_null() || kind.is_null() || size.is_null() {
        return CR_INVALID_POINTER;
    }
    if flags != 0 {
        return CR_INVALID_FLAG;
    }
    0x37 // CR_NO_SUCH_DEVICE_INTERFACE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_DevNode_PropertyW(
    id: DevInst,
    key: *const [u32; 5],
    kind: *mut u32,
    buf: *mut u8,
    size: *mut u32,
    flags: u32,
) -> ConfigRet {
    if key.is_null() || kind.is_null() || size.is_null() {
        return CR_INVALID_POINTER;
    }
    if flags != 0 {
        return CR_INVALID_FLAG;
    }
    if node(id).is_err() {
        return CR_NO_SUCH_DEVNODE;
    }
    let cap = if buf.is_null() {
        0
    } else {
        unsafe { size.read() }
    };
    match unsafe { crate::setupapi::device_property(id, key, kind, buf, cap, size) } {
        Ok(()) => CR_SUCCESS,
        Err(122) => CR_BUFFER_SMALL,
        Err(_) => CR_NO_SUCH_VALUE,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Locate_DevNodeA(
    output: *mut DevInst,
    instance: *const u8,
    flags: u32,
) -> ConfigRet {
    let Ok(name) = (unsafe { crate::ansi::wide(instance) }) else {
        return CR_INVALID_DEVNODE;
    };
    unsafe { CM_Locate_DevNodeW(output, crate::ansi::optional(&name), flags) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Get_Device_IDA(
    id: DevInst,
    out: *mut u8,
    count: u32,
    flags: u32,
) -> ConfigRet {
    if out.is_null() || count == 0 {
        return CR_INVALID_POINTER;
    }
    let mut text = [0u16; 512];
    let r = unsafe { CM_Get_Device_IDW(id, text.as_mut_ptr(), text.len() as u32, flags) };
    if r != CR_SUCCESS {
        return r;
    }
    let size = counted(&text).len() + 1;
    for (i, &ch) in text[..size.min(count as usize)].iter().enumerate() {
        unsafe {
            out.add(i)
                .write(char::from_u32(ch as u32).map_or(b'?', crate::nls::codepage::encode_scalar))
        }
    }
    if size > count as usize {
        CR_BUFFER_SMALL
    } else {
        CR_SUCCESS
    }
}

// The snapshot provider has no subscription channel.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Register_Notification(
    filter: *const c_void,
    _: *mut c_void,
    callback: *const c_void,
    out: *mut HandleNotification,
) -> ConfigRet {
    if filter.is_null() || callback.is_null() || out.is_null() {
        return CR_INVALID_POINTER;
    }
    0x34 // CR_CALL_NOT_IMPLEMENTED
}
type HandleNotification = *mut c_void;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CM_Unregister_Notification(_: HandleNotification) -> ConfigRet {
    0x34
}
