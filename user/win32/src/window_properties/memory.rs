//! The in-memory store shares the IPropertyStore methods with the window
//! store but owns its values until the final Release.
use super::*;
use deados_bindings::SrwLock;
pub(super) struct Memory {
    pub lock: SrwLock,
    pub entries: Vec<Entry>,
}
impl Default for Memory {
    fn default() -> Self {
        Self {
            lock: SrwLock { ptr: 0 },
            entries: Vec::new(),
        }
    }
}
pub(super) struct Guard(*mut SrwLock);
impl Drop for Guard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { crate::ReleaseSRWLockExclusive(self.0) }
        }
    }
}
pub(super) unsafe fn entries(this: This) -> (Guard, *mut Vec<Entry>) {
    // Window entries are confined to the owning queue. A standalone
    // store can be shared, so serialize its value reads and replacements.
    unsafe {
        if (*this).hwnd == 0 {
            let lock = &raw mut (*this).memory.lock;
            crate::AcquireSRWLockExclusive(lock);
            (Guard(lock), &raw mut (*this).memory.entries)
        } else {
            (Guard(ptr::null_mut()), &raw mut ENTRIES)
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PSCreateMemoryPropertyStore(
    iid: *const [u8; 16],
    out: *mut This,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if iid.is_null() {
        return POINTER;
    }
    if !matches!(unsafe { *iid }, STORE | UNKNOWN) {
        return INTERFACE;
    }
    unsafe {
        let obj = CoTaskMemAlloc(size_of::<Store>()).cast::<Store>();
        if obj.is_null() {
            return MEMORY;
        }
        obj.write(Store {
            vtable: &METHODS,
            refs: AtomicU32::new(1),
            hwnd: 0,
            memory: Memory::default(),
        });
        out.write(obj);
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitPropVariantFromCLSID(
    id: *const [u8; 16],
    out: *mut Variant,
) -> i32 {
    if out.is_null() || id.is_null() {
        return POINTER;
    }
    unsafe {
        let guid = id.read_unaligned();
        out.write(core::mem::zeroed());
        let data = CoTaskMemAlloc(16);
        if data.is_null() {
            return MEMORY;
        }
        data.cast::<[u8; 16]>().write(guid);
        (*out).kind = 72;
        (*out).value.pointer = data;
    }
    0
}
// Canonical names and format IDs from propkey.h.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PSGetPropertyKeyFromName(name: *const u16, out: *mut Key) -> i32 {
    if out.is_null() || name.is_null() {
        return POINTER;
    }
    let Some(text) = (unsafe { crate::process::units(name, 256) }) else {
        return INVALID;
    };
    let app = [0x9f4c2855, 0x4b399f79, 0xd4e1d0a8, 0xf3d5e12d];
    let storage = [0xb725f130, 0x101a47ef, 0x6002f1a5, 0xaceb9e8c];
    for (key, format, id) in [
        ("System.AppUserModel.ID", app, 5),
        ("System.AppUserModel.RelaunchCommand", app, 2),
        ("System.AppUserModel.RelaunchIconResource", app, 3),
        ("System.AppUserModel.RelaunchDisplayNameResource", app, 4),
        ("System.AppUserModel.IsDestListSeparator", app, 6),
        ("System.AppUserModel.PreventPinning", app, 9),
        ("System.AppUserModel.ToastActivatorCLSID", app, 26),
        ("System.ItemNameDisplay", storage, 10),
        ("System.Size", storage, 12),
        ("System.DateModified", storage, 14),
        (
            "System.Title",
            [0xf29f85e0, 0x10684ff9, 0x891ab, 0xd9b3272b],
            2,
        ),
        (
            "System.FileName",
            [0x41cf5ae0, 0x4806f75a, 0xc75987bd, 0xb98e24d9],
            100,
        ),
        (
            "System.ItemPathDisplay",
            [0xe3e0584c, 0x4a5ab788, 0x5a7f20bb, 0xddacc944],
            7,
        ),
    ] {
        if crate::accounts::same(text, key) {
            unsafe { out.write(Key { format, id }) };
            return 0;
        }
    }
    unsafe { out.write(core::mem::zeroed()) }
    0x8002802bu32 as i32
}
unsafe fn integer(v: &Variant) -> Option<i128> {
    let p = &raw const v.value;
    unsafe {
        Some(match v.kind {
            2 | 11 => p.cast::<i16>().read() as i128,
            3 | 22 => v.value.int as i128,
            16 => p.cast::<i8>().read() as i128,
            17 => p.cast::<u8>().read() as i128,
            18 => p.cast::<u16>().read() as i128,
            19 | 23 => p.cast::<u32>().read() as i128,
            20 => v.value.long_long as i128,
            21 => p.cast::<u64>().read() as i128,
            _ => return None,
        })
    }
}
unsafe fn bstr<'a>(v: &'a Variant) -> &'a [u16] {
    let p = unsafe { v.value.pointer.cast::<u16>() };
    if p.is_null() {
        return &[];
    }
    unsafe { core::slice::from_raw_parts(p, crate::SysStringLen(p) as usize) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VariantCompare(a: *const Variant, b: *const Variant) -> i32 {
    if a.is_null() || b.is_null() {
        unsafe { crate::SetLastError(87) };
        return 0;
    }
    let (a, b) = unsafe { (&*a, &*b) };
    if a.kind <= 1 || b.kind <= 1 {
        return i32::from(a.kind > 1) - i32::from(b.kind > 1);
    }
    if let (Some(x), Some(y)) = unsafe { (integer(a), integer(b)) } {
        return x.cmp(&y) as i32;
    }
    if a.kind == 8 && b.kind == 8 {
        return unsafe { bstr(a).cmp(bstr(b)) as i32 };
    }
    if matches!(a.kind, 5 | 7) && a.kind == b.kind {
        let (x, y) = unsafe { (a.value.real, b.value.real) };
        if let Some(order) = x.partial_cmp(&y) {
            return order as i32;
        }
    }
    unsafe { crate::SetLastError(50) }
    a.kind.cmp(&b.kind) as i32
}
