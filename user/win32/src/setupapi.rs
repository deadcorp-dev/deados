//! Local read-only device information sets backed by the same PnP nodes
//! as CFGMGR32. No device interface paths or device registry keys are published.
use crate::{
    AcquireSRWLockExclusive, Handle, ReleaseSRWLockExclusive, SetLastError,
    cfgmgr::{counted, node, query},
};
use core::ffi::c_void;
use deados_abi::DEVICE_NODE_LIMIT;
use deados_bindings::SrwLock;
type Guid = [u32; 4];
#[repr(C)]
pub struct DeviceInfo {
    size: u32,
    class: Guid,
    id: u32,
    reserved: Handle,
}
const _: () = {
    assert!(size_of::<DeviceInfo>() == 24 + size_of::<Handle>());
    assert!(core::mem::offset_of!(DeviceInfo, reserved) == 24);
};
struct Set {
    id: Handle,
    class: Option<Guid>,
    ids: [u32; DEVICE_NODE_LIMIT],
    count: usize,
}
impl Set {
    fn new(class: Option<Guid>) -> Self {
        Self {
            id: 0,
            class,
            ids: [0; DEVICE_NODE_LIMIT],
            count: 0,
        }
    }
    fn add(&mut self, dev: u32) -> Result<(), u32> {
        if !self.ids[..self.count].contains(&dev) {
            *self.ids.get_mut(self.count).ok_or(8u32)? = dev;
            self.count += 1;
        }
        Ok(())
    }
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut SETS: [Option<Set>; 16] = [const { None }; 16];
static mut NEXT: Handle = 0x5d800001;
fn locked<T>(f: impl FnOnce(&mut [Option<Set>]) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut SETS));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}
fn store(mut set: Set) -> Handle {
    locked(|sets| {
        let Some(slot) = sets.iter_mut().find(|s| s.is_none()) else {
            return bad(8);
        };
        unsafe {
            let Some(next) = NEXT.checked_add(1) else {
                return bad(8);
            };
            set.id = NEXT;
            NEXT = next;
        }
        let id = set.id;
        *slot = Some(set);
        id
    })
}
fn with_set(h: Handle, f: impl FnOnce(&mut Set) -> Result<(), u32>) -> i32 {
    let r = locked(|sets| {
        let set = sets.iter_mut().flatten().find(|s| s.id == h).ok_or(6u32)?;
        f(set)
    });
    match r {
        Ok(()) => 1,
        Err(e) => fail(e),
    }
}
fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}
fn bad(code: u32) -> Handle {
    fail(code);
    Handle::MAX
}
fn same(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(&x, &y)| {
            x == y || x < 128 && y < 128 && (x as u8).eq_ignore_ascii_case(&(y as u8))
        })
}
// Device setup class identifiers from the SDK devguid.h.
fn class(name: &[u16]) -> Guid {
    let mut ascii = [0u8; 32];
    let name = counted(name);
    for (dst, src) in ascii.iter_mut().zip(name) {
        *dst = *src as u8;
    }
    let first = match &ascii[..name.len()] {
        b"CDROM" => 0x4d36e965,
        b"DiskDrive" => 0x4d36e967,
        b"Display" => 0x4d36e968,
        b"hdc" => 0x4d36e96a,
        b"MEDIA" => 0x4d36e96c,
        b"Net" => 0x4d36e972,
        b"Ports" => 0x4d36e978,
        b"SCSIAdapter" => 0x4d36e97b,
        b"System" => 0x4d36e97d,
        b"USB" => return [0x36fc9e60, 0x11cfc465, 0x45445680, 0x00005453],
        b"Volume" => return [0x71a27cdd, 0x11d0812a, 0x0008c7be, 0x2f09e22b],
        _ => 0x4d36e97e,
    };
    [first, 0x11cee325, 0x0008c1bf, 0x1803e12b]
}
fn data(h: Handle, id: u32, guid: Guid) -> DeviceInfo {
    DeviceInfo {
        size: size_of::<DeviceInfo>() as u32,
        class: guid,
        id,
        reserved: h,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiCreateDeviceInfoList(g: *const Guid, _: Handle) -> Handle {
    store(Set::new(unsafe { g.as_ref() }.copied()))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiDestroyDeviceInfoList(h: Handle) -> i32 {
    locked(|sets| {
        let Some(slot) = sets
            .iter_mut()
            .find(|s| s.as_ref().is_some_and(|s| s.id == h))
        else {
            return fail(6);
        };
        *slot = None;
        1
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiGetClassDevsW(
    g: *const Guid,
    enumerator: *const u16,
    _: Handle,
    flags: u32,
) -> Handle {
    if flags & !(2 | 4 | 16) != 0 {
        return bad(50);
    }
    if g.is_null() && flags & 4 == 0 {
        return bad(87);
    }
    let filter = if enumerator.is_null() {
        None
    } else {
        let Some(name) = (unsafe { crate::process::units(enumerator, 512) }) else {
            return bad(87);
        };
        Some(name)
    };
    let mut set = Set::new(if flags & 4 != 0 || flags & 16 != 0 {
        None
    } else {
        unsafe { g.as_ref() }.copied()
    });
    if flags & 16 == 0 {
        for i in 0..DEVICE_NODE_LIMIT {
            let n = match query(i) {
                Ok(Some(n)) => n,
                Ok(None) => break,
                Err(_) => return bad(31),
            };
            if flags & 2 != 0 && n.present == 0 || set.class.is_some_and(|v| v != class(&n.class)) {
                continue;
            }
            let prefix = counted(&n.instance)
                .split(|c| *c == 92)
                .next()
                .unwrap_or_default();
            if filter.is_some_and(|f| !same(f, prefix)) {
                continue;
            }
            if let Err(e) = set.add(n.devinst) {
                return bad(e);
            }
        }
    }
    store(set)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiEnumDeviceInfo(
    h: Handle,
    index: u32,
    out: *mut DeviceInfo,
) -> i32 {
    with_set(h, |s| {
        let id = *s.ids[..s.count].get(index as usize).ok_or(259u32)?;
        if out.is_null() || unsafe { (*out).size } != size_of::<DeviceInfo>() as u32 {
            return Err(1784);
        }
        let n = node(id).map_err(|_| 1168u32)?;
        unsafe { out.write(data(h, id, class(&n.class))) };
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiOpenDeviceInfoW(
    h: Handle,
    name: *const u16,
    _: Handle,
    flags: u32,
    out: *mut DeviceInfo,
) -> i32 {
    if flags != 0 {
        return fail(50);
    }
    let Some(name) = (unsafe { crate::process::units(name, 512) }) else {
        return fail(87);
    };
    with_set(h, |s| {
        if !out.is_null() && unsafe { (*out).size } != size_of::<DeviceInfo>() as u32 {
            return Err(1784);
        }
        for i in 0..DEVICE_NODE_LIMIT {
            let Some(n) = query(i).map_err(|_| 31u32)? else {
                break;
            };
            if !same(name, counted(&n.instance)) {
                continue;
            }
            let guid = class(&n.class);
            if s.class.is_some_and(|v| v != guid) {
                return Err(0xe0000201);
            }
            s.add(n.devinst)?;
            if !out.is_null() {
                unsafe { out.write(data(h, n.devinst, guid)) }
            }
            return Ok(());
        }
        Err(0xe000020b)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiGetDevicePropertyW(
    h: Handle,
    info: *const DeviceInfo,
    key: *const [u32; 5],
    kind: *mut u32,
    buffer: *mut u8,
    bytes: u32,
    required: *mut u32,
    flags: u32,
) -> i32 {
    if info.is_null()
        || key.is_null()
        || kind.is_null()
        || flags != 0
        || buffer.is_null() && bytes != 0
    {
        return fail(87);
    }
    with_set(h, |s| {
        let info = unsafe { &*info };
        if info.size != size_of::<DeviceInfo>() as u32
            || info.reserved != h
            || !s.ids[..s.count].contains(&info.id)
        {
            return Err(87);
        }
        unsafe { device_property(info.id, key, kind, buffer, bytes, required) }
    })
}

pub(super) unsafe fn device_property(
    id: u32,
    key: *const [u32; 5],
    kind: *mut u32,
    buffer: *mut u8,
    bytes: u32,
    required: *mut u32,
) -> Result<(), u32> {
    let n = node(id).map_err(|_| 1168u32)?;
    let (text, ty): (&[u16], u32) = match unsafe { key.read() } {
        [0x78c34fc8, 0x4aca104a, 0x4d52a49e, 0x576e9952, 256] => (&n.instance, 18),
        [0xa45c254e, 0x4efddf1c, 0xd1672080, 0xe050a846, pid] => match pid {
            2 => (&n.description, 18),
            3 => (&n.hardware, 0x2012),
            6 => (&n.service, 18),
            9 => (&n.class, 18),
            10 => (&[], 13),
            _ => return Err(1168),
        },
        _ => return Err(1168),
    };
    let guid = class(&n.class);
    let text = counted(text);
    if ty != 13 && text.is_empty() {
        return Err(1168);
    }
    let size = if ty == 13 {
        16
    } else {
        (text.len() + 1 + usize::from(ty == 0x2012)) * 2
    };
    unsafe {
        kind.write(ty);
        if !required.is_null() {
            required.write(size as u32)
        }
        if (bytes as usize) < size {
            return Err(122);
        }
        if ty == 13 {
            buffer.cast::<Guid>().write_unaligned(guid)
        } else {
            core::ptr::write_bytes(buffer, 0, size);
            core::ptr::copy_nonoverlapping(text.as_ptr().cast::<u8>(), buffer, text.len() * 2);
        }
    }
    Ok(())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiEnumDeviceInterfaces(
    h: Handle,
    info: *const DeviceInfo,
    g: *const Guid,
    _: u32,
    out: *mut c_void,
) -> i32 {
    with_set(h, |s| {
        if g.is_null() || out.is_null() {
            return Err(87);
        }
        if let Some(info) = unsafe { info.as_ref() } {
            if info.reserved != h || !s.ids[..s.count].contains(&info.id) {
                return Err(87);
            }
        }
        Err(259)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiOpenDeviceInterfaceW(
    h: Handle,
    path: *const u16,
    flags: u32,
    _: *mut c_void,
) -> i32 {
    with_set(h, |_| {
        Err(if path.is_null() || flags != 0 {
            87
        } else {
            0xe0000225
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiGetDeviceInterfaceDetailW(
    h: Handle,
    _: *const c_void,
    _: *mut c_void,
    _: u32,
    _: *mut u32,
    _: *mut DeviceInfo,
) -> i32 {
    // No valid SP_DEVICE_INTERFACE_DATA can originate from these sets.
    with_set(h, |_| Err(87))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiOpenDevRegKey(
    h: Handle,
    _: *const DeviceInfo,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
) -> Handle {
    with_set(h, |_| Err(50));
    Handle::MAX
}

fn device_id(s: &Set, info: *const DeviceInfo) -> Result<u32, u32> {
    if info.is_null() {
        return Err(87);
    }
    let data = unsafe { &*info };
    if data.size != size_of::<DeviceInfo>() as u32
        || data.reserved != s.id
        || !s.ids[..s.count].contains(&data.id)
    {
        return Err(87);
    }
    Ok(data.id)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiGetDeviceInstanceIdW(
    h: Handle,
    info: *const DeviceInfo,
    out: *mut u16,
    cap: u32,
    required: *mut u32,
) -> i32 {
    with_set(h, |s| {
        let n = node(device_id(s, info)?).map_err(|_| 1168u32)?;
        let size = counted(&n.instance).len() + 1;
        unsafe {
            if !required.is_null() {
                required.write(size as u32)
            }
            if cap < size as u32 {
                return Err(122);
            }
            if out.is_null() {
                return Err(87);
            }
            core::ptr::copy_nonoverlapping(n.instance.as_ptr(), out, size - 1);
            out.add(size - 1).write(0);
        }
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiGetDeviceRegistryPropertyW(
    h: Handle,
    info: *const DeviceInfo,
    property: u32,
    kind: *mut u32,
    buf: *mut c_void,
    cap: u32,
    required: *mut u32,
) -> i32 {
    with_set(h, |s| {
        let id = device_id(s, info)?;
        let mut n = cap;
        let code = unsafe {
            crate::cfgmgr::CM_Get_DevNode_Registry_PropertyW(
                id,
                property.checked_add(1).ok_or(87u32)?,
                kind,
                buf,
                &mut n,
                0,
            )
        };
        if matches!(code, 0 | 0x1a) && !required.is_null() {
            unsafe { required.write(n) }
        }
        match code {
            0 => Ok(()),
            0x1a => Err(122),
            _ => Err(13),
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiClassGuidsFromNameW(
    name: *const u16,
    out: *mut Guid,
    cap: u32,
    required: *mut u32,
) -> i32 {
    if name.is_null() || required.is_null() || cap != 0 && out.is_null() {
        return fail(87);
    }
    let Some(name) = (unsafe { crate::process::units(name, 256) }) else {
        return fail(87);
    };
    for class_name in [
        "CDROM",
        "DiskDrive",
        "Display",
        "hdc",
        "MEDIA",
        "Net",
        "Ports",
        "SCSIAdapter",
        "System",
        "USB",
        "Volume",
        "Unknown",
        "HIDClass",
    ] {
        let mut utf = [0; 32];
        for (u, b) in utf.iter_mut().zip(class_name.bytes()) {
            *u = u16::from(b)
        }
        if !same(name, counted(&utf)) {
            continue;
        }
        unsafe { required.write(1) }
        if cap == 0 {
            return fail(122);
        }
        let value = if class_name == "HIDClass" {
            [0x745a17a0, 0x11d074d3, 0xa000feb6, 0xda571090]
        } else {
            class(&utf)
        };
        unsafe { out.write(value) }
        return 1;
    }
    unsafe { required.write(0) };
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiGetClassDevsA(
    g: *const Guid,
    enumerator: *const u8,
    parent: Handle,
    flags: u32,
) -> Handle {
    let name = match unsafe { crate::ansi::wide(enumerator) } {
        Ok(v) => v,
        Err(e) => return bad(e),
    };
    unsafe { SetupDiGetClassDevsW(g, crate::ansi::optional(&name), parent, flags) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiGetDeviceInterfaceDetailA(
    h: Handle,
    iface: *const c_void,
    detail: *mut c_void,
    cap: u32,
    required: *mut u32,
    info: *mut DeviceInfo,
) -> i32 {
    // No device set currently has a valid interface to return.
    unsafe { SetupDiGetDeviceInterfaceDetailW(h, iface, detail, cap, required, info) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiGetDeviceRegistryPropertyA(
    h: Handle,
    info: *const DeviceInfo,
    property: u32,
    kind: *mut u32,
    buf: *mut u8,
    cap: u32,
    required: *mut u32,
) -> i32 {
    let mut value = [0u16; 1024];
    let mut ty = 0;
    let mut n = 0;
    if unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            h,
            info,
            property,
            &mut ty,
            value.as_mut_ptr().cast(),
            core::mem::size_of_val(&value) as u32,
            &mut n,
        )
    } == 0
    {
        return 0;
    }
    let string = matches!(ty, 1 | 2 | 7);
    let size = if string { n / 2 } else { n };
    unsafe {
        if !kind.is_null() {
            kind.write(ty)
        }
        if !required.is_null() {
            required.write(size)
        }
        if size > cap || buf.is_null() {
            crate::SetLastError(122);
            return 0;
        }
        if string {
            for (i, &u) in value[..size as usize].iter().enumerate() {
                buf.add(i).write(
                    char::from_u32(u as u32).map_or(b'?', crate::nls::codepage::encode_scalar),
                )
            }
        } else {
            core::ptr::copy_nonoverlapping(value.as_ptr().cast(), buf, size as usize)
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiClassGuidsFromNameA(
    name: *const u8,
    out: *mut Guid,
    cap: u32,
    required: *mut u32,
) -> i32 {
    match unsafe { crate::ansi::wide(name) } {
        Ok(wide) => unsafe {
            SetupDiClassGuidsFromNameW(crate::ansi::optional(&wide), out, cap, required)
        },
        Err(error) => fail(error),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetupDiGetDeviceInstanceIdA(
    h: Handle,
    info: *const DeviceInfo,
    out: *mut u8,
    cap: u32,
    required: *mut u32,
) -> i32 {
    with_set(h, |s| {
        let n = node(device_id(s, info)?).map_err(|_| 1168u32)?;
        let name = counted(&n.instance);
        let size = unsafe { crate::ansi::copy(name, core::ptr::null_mut(), 0) };
        if !required.is_null() {
            unsafe { required.write(size) }
        }
        if cap < size {
            return Err(122);
        }
        if out.is_null() {
            return Err(87);
        }
        unsafe { crate::ansi::copy(name, out, cap) };
        Ok(())
    })
}
