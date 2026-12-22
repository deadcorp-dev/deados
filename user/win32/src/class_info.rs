//! Class queries use the metadata retained by Unicode registration.
use crate::*;
use deados_bindings::WndClassW;

unsafe fn find(instance: Handle, name: *const u16) -> Option<(usize, *mut Class)> {
    if name.is_null() {
        unsafe { SetLastError(87) };
        return None;
    }
    unsafe { controls::register_builtin(name) };
    for i in 0..crate::CLASS_CAPACITY {
        let p = unsafe { (&raw mut CLASSES).cast::<Class>().add(i) };
        let c = unsafe { &*p };
        if c.procedure.is_none() || (instance != 0 && c.instance != instance) {
            continue;
        }
        if name.addr() == i + 1 || (name.addr() > 65535 && unsafe { equal(name, c.name.as_ptr()) })
        {
            return Some((i, p));
        }
    }
    unsafe { SetLastError(1411) };
    None
}

unsafe fn information(c: &Class) -> WndClassW {
    WndClassW {
        style: c.style,
        procedure: unsafe {
            core::mem::transmute::<Option<WindowProc>, Option<deados_bindings::WindowProc>>(
                c.procedure,
            )
        },
        class_extra: 0,
        window_extra: c.window_extra as i32,
        instance: c.instance as _,
        icon: c.icon as _,
        cursor: c.cursor as _,
        background: c.brush as _,
        menu_name: core::ptr::null(),
        class_name: c.name.as_ptr(),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClassInfoW(
    instance: Handle,
    name: *const u16,
    output: *mut deados_bindings::WndClassW,
) -> i32 {
    if output.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let Some((_, p)) = (unsafe { find(instance, name) }) else {
        return 0;
    };
    unsafe { output.write(information(&*p)) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClassInfoExW(
    instance: Handle,
    name: *const u16,
    output: *mut deados_bindings::WindowClass,
) -> i32 {
    if output.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let Some((index, p)) = (unsafe { find(instance, name) }) else {
        return 0;
    };
    let c = unsafe { information(&*p) };
    unsafe {
        output.write(deados_bindings::WindowClass {
            size: size_of::<deados_bindings::WindowClass>() as u32,
            style: c.style,
            procedure: c.procedure,
            class_extra: c.class_extra,
            window_extra: c.window_extra,
            instance: c.instance,
            icon: c.icon,
            cursor: c.cursor,
            background: c.background,
            menu_name: c.menu_name,
            class_name: c.class_name,
            small_icon: (*p).small_icon as _,
        })
    };
    // Windows build 26100 returns the class atom as the nonzero BOOL.
    // Callers can pass that value straight back to CreateWindowExW.
    (index + 1) as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClassLongW(window: Handle, index: i32) -> u32 {
    let Some(w) = (unsafe { window_record(window) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    let c = unsafe { &*(&raw const CLASSES).cast::<Class>().add(w.class_index) };
    match index {
        -32 => (w.class_index + 1) as u32,
        -26 => c.style,
        -20 => 0,
        -18 => c.window_extra as u32,
        -34 => c.small_icon as u32,
        -14 => c.icon as u32,
        -12 => c.cursor as u32,
        -24 if cfg!(target_pointer_width = "32") => c.procedure.map_or(0, |p| p as usize as u32),
        -16 if cfg!(target_pointer_width = "32") => c.instance as u32,
        -10 if cfg!(target_pointer_width = "32") => c.brush as u32,
        -8 if cfg!(target_pointer_width = "32") => 0,
        _ => {
            unsafe { SetLastError(1413) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetClassLongW(window: Handle, index: i32, value: i32) -> u32 {
    let Some(w) = (unsafe { window_record(window) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    let c = unsafe { &mut *(&raw mut CLASSES).cast::<Class>().add(w.class_index) };
    // CS_DBLCLKS is the class flag consumed by the current input owner.
    if index != -26 || (value as u32 ^ c.style) & !8 != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let mut ids = [0u32; WINDOW_CAPACITY];
    let mut count = 0;
    for i in 0..WINDOW_CAPACITY {
        let member = crate::local_window(i);
        if member.id != 0 && member.class_index == w.class_index {
            ids[count] = member.id as u32;
            count += 1;
        }
    }
    if native(
        abi::CLASS_DOUBLE_CLICKS,
        ids.as_ptr() as u64,
        count as u64,
        u64::from(value & 8 != 0),
    ) != 1
    {
        unsafe { SetLastError(1400) };
        return 0;
    }
    core::mem::replace(&mut c.style, value as u32)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClassLongPtrW(window: Handle, index: i32) -> usize {
    let Some(w) = (unsafe { window_record(window) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    let c = unsafe { &*(&raw const CLASSES).cast::<Class>().add(w.class_index) };
    match index {
        -24 => c.procedure.map_or(0, |p| p as usize),
        -16 => c.instance,
        -14 => c.icon,
        -12 => c.cursor,
        -10 => c.brush,
        -8 => 0,
        -34 => c.small_icon,
        _ => unsafe { GetClassLongW(window, index) as usize },
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterClassW(name: *const u16, instance: Handle) -> i32 {
    // Do not synthesize a control class as a side effect of removal.
    for index in 0..crate::CLASS_CAPACITY {
        let p = unsafe { (&raw mut CLASSES).cast::<Class>().add(index) };
        let c = unsafe { p.read() };
        if c.procedure.is_none() || c.instance != instance {
            continue;
        }
        if name.addr() != index + 1
            && (name.addr() <= 65535 || !unsafe { equal(name, c.name.as_ptr()) })
        {
            continue;
        }
        for i in 0..WINDOW_CAPACITY {
            if crate::window_owner(i) as u32 == index as u32 + 1 {
                unsafe { SetLastError(1412) };
                return 0;
            }
        }
        unsafe {
            (*p).procedure = None;
        }
        return 1;
    }
    unsafe { SetLastError(1411) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterClassA(name: *const u8, instance: Handle) -> i32 {
    if name.addr() <= 65535 {
        return unsafe { UnregisterClassW(name.cast(), instance) };
    }
    let mut wide = [0; 256];
    for i in 0..wide.len() {
        let c = unsafe { name.add(i).read() };
        if c == 0 {
            return unsafe { UnregisterClassW(wide.as_ptr(), instance) };
        }
        wide[i] = crate::nls::codepage::decode_byte(c);
    }
    unsafe { SetLastError(1411) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetClassLongPtrA(hwnd: Handle, index: i32, value: isize) -> usize {
    // All supported fields are independent of character encoding.
    unsafe { SetClassLongPtrW(hwnd, index, value) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetClassLongPtrW(hwnd: Handle, index: i32, value: isize) -> usize {
    if matches!(index, -14 | -12 | -10 | -34) {
        let Some(w) = (unsafe { window_record(hwnd) }) else {
            unsafe { SetLastError(1400) };
            return 0;
        };
        let c = unsafe { &mut *(&raw mut CLASSES).cast::<Class>().add(w.class_index) };
        let field = match index {
            -14 => &mut c.icon,
            -12 => &mut c.cursor,
            -10 => &mut c.brush,
            _ => &mut c.small_icon,
        };
        return core::mem::replace(field, value as usize);
    }
    unsafe { SetClassLongW(hwnd, index, value as i32) as usize }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClassWord(window: Handle, index: i32) -> u16 {
    // The local class record has no extra bytes. GCW_ATOM is the
    // supported predefined word.
    if index != -32 {
        unsafe { SetLastError(1413) };
        return 0;
    }
    unsafe { GetClassLongW(window, index) as u16 }
}
