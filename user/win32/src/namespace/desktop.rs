//! IShellFolder for the desktop root. The public interface occupies
//! the first word. Only objects constructed here reach these methods.
use super::*;
use core::sync::atomic::{AtomicU32, Ordering};

type This = *mut ShellFolder;
type Void = *mut c_void;
type Iid = *const [u8; 16];
type Item = *const IdList;
type Hwnd = deados_bindings::Handle;
const POINTER: i32 = 0x80004003u32 as i32;
#[repr(C)]
struct Desktop {
    interface: ShellFolder,
    refs: AtomicU32,
}
const _: () = assert!(core::mem::offset_of!(Desktop, interface) == 0);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetDesktopFolder(folder: *mut *mut ShellFolder) -> i32 {
    if folder.is_null() {
        return POINTER;
    }
    unsafe {
        folder.write(ptr::null_mut());
        let obj = HeapAlloc(GetProcessHeap(), 0, size_of::<Desktop>()).cast::<Desktop>();
        if obj.is_null() {
            return hr(8);
        }
        obj.write(Desktop {
            interface: ShellFolder { vtable: &METHODS },
            refs: AtomicU32::new(1),
        });
        folder.write(obj.cast());
    }
    0
}

unsafe extern "system" fn query(this: This, iid: Iid, out: *mut Void) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if iid.is_null() {
        return POINTER;
    }
    let mut id = unsafe { *iid };
    let prefix = u32::from_le_bytes([id[0], id[1], id[2], id[3]]);
    id[..4].fill(0);
    if !matches!(prefix, 0 | 0x214e6)
        || id != [0, 0, 0, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46]
    {
        return 0x80004002u32 as i32;
    }
    unsafe {
        add_ref(this);
        out.write(this.cast())
    }
    0
}
unsafe extern "system" fn add_ref(this: This) -> u32 {
    unsafe {
        (*this.cast::<Desktop>())
            .refs
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }
}
unsafe extern "system" fn release(this: This) -> u32 {
    let count = unsafe {
        (*this.cast::<Desktop>())
            .refs
            .fetch_sub(1, Ordering::AcqRel)
    } - 1;
    if count == 0 {
        unsafe { HeapFree(GetProcessHeap(), 0, this.cast()) };
    }
    count
}

fn describe(attr: u32) -> u32 {
    let mut value = 0x40000000;
    if attr & 16 != 0 {
        value |= 0x20000000
    }
    if attr & 1 != 0 {
        value |= 0x40000
    }
    if attr & 2 != 0 {
        value |= 0x80000
    }
    value
}
unsafe extern "system" fn parse(
    _: This,
    _: Hwnd,
    context: Void,
    name: *mut u16,
    eaten: *mut u32,
    out: *mut *mut IdList,
    mask: *mut u32,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if !context.is_null() {
        return NOT_IMPL;
    }
    if name.is_null() {
        return INVALID;
    }
    let mut n = 0;
    while n < 260 && unsafe { *name.add(n) } != 0 {
        n += 1;
    }
    if n >= 260 || !absolute(unsafe { core::slice::from_raw_parts(name, n) }) {
        return INVALID;
    }
    let result = unsafe { canonical(name) }.and_then(|path| {
        let attr = attributes(&path)?;
        let item = allocate(&path)?;
        unsafe {
            if !eaten.is_null() {
                eaten.write(n as u32)
            }
            if !mask.is_null() {
                *mask &= describe(attr)
            }
            out.write(item)
        }
        Ok(())
    });
    result.err().map_or(0, hr)
}

unsafe extern "system" fn get_attributes(
    _: This,
    count: u32,
    items: *const Item,
    mask: *mut u32,
) -> i32 {
    if mask.is_null() || (count != 0 && items.is_null()) {
        return POINTER;
    }
    if count > 256 {
        return INVALID;
    }
    let mut value = unsafe { *mask };
    if count == 0 {
        value &= 0x20000000
    }
    for i in 0..count as usize {
        match unsafe { decode(*items.add(i)) }.and_then(|path| attributes(&path)) {
            Ok(attr) => value &= describe(attr),
            Err(e) => return hr(e),
        }
    }
    unsafe { mask.write(value) }
    0
}
unsafe extern "system" fn compare(_: This, flags: isize, left: Item, right: Item) -> i32 {
    if flags != 0 {
        return NOT_IMPL;
    }
    let (Ok(a), Ok(b)) = (unsafe { decode(left) }, unsafe { decode(right) }) else {
        return INVALID;
    };
    unsafe { lstrcmpiW(a.as_ptr(), b.as_ptr()) as u16 as i32 }
}

// Keep the full interface layout and return E_NOTIMPL with no
// object for namespace extensions, views and storage bindings.
unsafe fn unsupported(out: *mut Void) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) };
    NOT_IMPL
}
unsafe extern "system" fn enumerate(_: This, _: Hwnd, _: u32, out: *mut Void) -> i32 {
    unsafe { unsupported(out) }
}
unsafe extern "system" fn bind(_: This, _: Item, _: Void, _: Iid, out: *mut Void) -> i32 {
    unsafe { unsupported(out) }
}
unsafe extern "system" fn view(_: This, _: Hwnd, _: Iid, out: *mut Void) -> i32 {
    unsafe { unsupported(out) }
}
unsafe extern "system" fn ui(
    _: This,
    _: Hwnd,
    _: u32,
    _: *const Item,
    _: Iid,
    _: *mut u32,
    out: *mut Void,
) -> i32 {
    unsafe { unsupported(out) }
}
unsafe extern "system" fn display_name(_: This, _: Item, _: u32, _: Void) -> i32 {
    NOT_IMPL
}
unsafe extern "system" fn set_name(
    _: This,
    _: Hwnd,
    _: Item,
    _: *const u16,
    _: u32,
    out: *mut *mut IdList,
) -> i32 {
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) }
    }
    NOT_IMPL
}
static METHODS: ShellFolderVtable = ShellFolderVtable {
    query,
    add_ref,
    release,
    parse,
    enumerate,
    bind,
    storage: bind,
    compare,
    view,
    attributes: get_attributes,
    ui,
    display_name,
    set_name,
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHParseDisplayName(
    name: *const u16,
    context: Void,
    out: *mut *mut IdList,
    requested: u32,
    attributes: *mut u32,
) -> i32 {
    let mut mask = requested;
    let status = unsafe {
        parse(
            ptr::null_mut(),
            0 as Hwnd,
            context,
            name.cast_mut(),
            ptr::null_mut(),
            out,
            &mut mask,
        )
    };
    if status == 0 && !attributes.is_null() {
        unsafe { attributes.write(mask) }
    }
    status
}
