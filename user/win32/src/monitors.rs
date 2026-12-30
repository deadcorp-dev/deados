//! Single framebuffer display. No device-context projection or CCD path database.
use crate::{Handle, Rect, SetLastError, display, equal, geometry, wide};
use deados_bindings::display::{DevModeW, DisplayDeviceW};

/// Private NTDLL snapshot. The kernel checks the entire destination range.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeadosQueryDisplayDiagnostics(
    out: *mut deados_abi::DisplayDiagnostics,
    bytes: u32,
) -> u32 {
    if out.is_null()
        || !out.is_aligned()
        || bytes as usize != size_of::<deados_abi::DisplayDiagnostics>()
    {
        return 87;
    }
    match crate::native(
        deados_abi::SCREEN,
        deados_abi::SCREEN_DIAGNOSTICS,
        out as u64,
        bytes.into(),
    ) {
        1 => 0,
        _ => 998,
    }
}

fn nonempty(r: Rect) -> bool {
    r.left < r.right && r.top < r.bottom
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let r = Rect {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    nonempty(r).then_some(r)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsRectEmpty(r: *const Rect) -> i32 {
    i32::from(r.is_null() || !nonempty(unsafe { r.read() }))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IntersectRect(dst: *mut Rect, a: *const Rect, b: *const Rect) -> i32 {
    if dst.is_null() || a.is_null() || b.is_null() {
        return 0;
    }
    let result = intersect(unsafe { a.read() }, unsafe { b.read() });
    unsafe { dst.write(result.unwrap_or_default()) };
    i32::from(result.is_some())
}
type Callback = unsafe extern "system" fn(Handle, Handle, *mut Rect, isize) -> i32;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumDisplayMonitors(
    dc: Handle,
    clip: *const Rect,
    callback: Option<Callback>,
    data: isize,
) -> i32 {
    if dc != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let (Some(callback), Some(mut area)) = (callback, geometry::screen()) else {
        return 0;
    };
    if !clip.is_null() {
        let Some(r) = intersect(area, unsafe { clip.read() }) else {
            return 1;
        };
        area = r;
    }
    i32::from(unsafe { callback(geometry::PRIMARY, 0, &mut area, data) } != 0)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumDisplayDevicesW(
    parent: *const u16,
    index: u32,
    out: *mut DisplayDeviceW,
    flags: u32,
) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<DisplayDeviceW>() {
        unsafe { SetLastError(87) };
        return 0;
    }
    if flags != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    if index != 0 || geometry::screen().is_none() {
        return 0;
    }
    let adapter = wide::<13>("\\\\.\\DISPLAY1\0");
    let mut device: DisplayDeviceW = unsafe { core::mem::zeroed() };
    device.size = size_of::<DisplayDeviceW>() as u32;
    let fixed = crate::native(deados_abi::SCREEN, 1, 0, 0);
    let description;
    let (name, label, state) = if parent.is_null() {
        (
            "\\\\.\\DISPLAY1",
            match crate::native(deados_abi::SCREEN, 2, 0, 0) {
                1 => "Intel HD Graphics (Sandy Bridge LVDS)",
                2 => "VirtIO GPU (2D)",
                3 => "VirtIO GPU (VirGL)",
                _ if fixed == 0 => "Bochs Graphics Adapter (QEMU Standard VGA)",
                _ => {
                    description = alloc::format!(
                        "Firmware {} x {} (other sizes scaled)",
                        fixed as u32,
                        fixed >> 32
                    );
                    description.as_str()
                }
            },
            5,
        )
    } else if unsafe { equal(parent, adapter.as_ptr()) } {
        ("\\\\.\\DISPLAY1\\Monitor0", "Generic Monitor", 1)
    } else {
        return 0;
    };
    device.state = state;
    for (slot, ch) in device.name.iter_mut().zip(name.encode_utf16()) {
        *slot = ch;
    }
    for (slot, ch) in device.description.iter_mut().zip(label.encode_utf16()) {
        *slot = ch;
    }
    unsafe { out.write(device) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumDisplaySettingsExW(
    name: *const u16,
    mode: u32,
    out: *mut DevModeW,
    flags: u32,
) -> i32 {
    if flags & !6 != 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { display::EnumDisplaySettingsW(name, mode, out) }
}

// Windows documents ERROR_NOT_SUPPORTED for displays without WDDM.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDisplayConfigBufferSizes(
    _flags: u32,
    paths: *mut u32,
    modes: *mut u32,
) -> i32 {
    if paths.is_null() || modes.is_null() {
        return 87;
    }
    unsafe {
        paths.write(0);
        modes.write(0);
    }
    50
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryDisplayConfig(
    _flags: u32,
    paths: *mut u32,
    path_array: *mut u8,
    modes: *mut u32,
    mode_array: *mut u8,
    _topology: *mut u32,
) -> i32 {
    if paths.is_null() || modes.is_null() || path_array.is_null() || mode_array.is_null() {
        87
    } else {
        50
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DisplayConfigGetDeviceInfo(packet: *mut u8) -> i32 {
    if packet.is_null() { 31 } else { 50 }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DisplayConfigSetDeviceInfo(packet: *const u8) -> i32 {
    // The single fixed display has no configurable device properties.
    if packet.is_null() { 31 } else { 50 }
}
