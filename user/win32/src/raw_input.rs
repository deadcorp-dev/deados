//! Keyboard raw input: registrations live in the GUI session, and each
//! WM_INPUT handle carries its whole packet. No device is enumerable, so
//! packets name no hDevice, as for injected input. Mouse packets are not
//! produced, and registering the mouse fails.
use crate::{Handle, SetLastError, native};
use core::ffi::c_void;
use deados_abi::{self as abi, raw_input::Keyboard};

const LIST_SIZE: u32 = 2 * size_of::<Handle>() as u32;
const HEADER_SIZE: u32 = 8 + 2 * size_of::<Handle>() as u32;
const DEVICE_SIZE: u32 = 8 + size_of::<Handle>() as u32;
fn fail(code: u32) -> u32 {
    unsafe { SetLastError(code) };
    u32::MAX
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRawInputDeviceList(
    list: *mut c_void,
    count: *mut u32,
    size: u32,
) -> u32 {
    if size != LIST_SIZE {
        return fail(87);
    }
    if count.is_null() {
        return fail(998);
    }
    if list.is_null() {
        unsafe { count.write(0) };
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRawInputDeviceInfoW(
    _h: Handle,
    _command: u32,
    _data: *mut c_void,
    _size: *mut u32,
) -> u32 {
    fail(6)
}
const RID_INPUT: u32 = 0x1000_0003;
const RID_HEADER: u32 = 0x1000_0005;
const KEYBOARD_SIZE: u32 = HEADER_SIZE + 16;
#[repr(C)]
#[derive(Clone, Copy)]
struct Device {
    page: u16,
    usage: u16,
    flags: u32,
    window: Handle,
}
const _: () = assert!(size_of::<Device>() == DEVICE_SIZE as usize);

/// RAWINPUTHEADER and RAWKEYBOARD for one packet.
fn keyboard_packet(key: Keyboard) -> [u8; KEYBOARD_SIZE as usize] {
    let mut bytes = [0; KEYBOARD_SIZE as usize];
    let handle = size_of::<Handle>();
    bytes[..4].copy_from_slice(&1u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&KEYBOARD_SIZE.to_le_bytes());
    bytes[8 + handle] = u8::from(key.sink);
    let body = &mut bytes[HEADER_SIZE as usize..];
    body[..2].copy_from_slice(&u16::from(key.scan).to_le_bytes());
    body[2..4].copy_from_slice(&u16::from(key.flags).to_le_bytes());
    body[6..8].copy_from_slice(&u16::from(key.virtual_key).to_le_bytes());
    body[8..12].copy_from_slice(&key.message().to_le_bytes());
    bytes
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRawInputData(
    h: Handle,
    command: u32,
    data: *mut c_void,
    size: *mut u32,
    header: u32,
) -> u32 {
    let Some(key) = Keyboard::from_handle(h as u64) else {
        return fail(6);
    };
    let length = match command {
        RID_INPUT => KEYBOARD_SIZE,
        RID_HEADER => HEADER_SIZE,
        _ => return fail(87),
    };
    if header != HEADER_SIZE || size.is_null() {
        return fail(87);
    }
    if data.is_null() {
        unsafe { size.write(length) };
        return 0;
    }
    if unsafe { size.read() } < length {
        return fail(122);
    }
    let packet = keyboard_packet(key);
    unsafe { core::ptr::copy_nonoverlapping(packet.as_ptr(), data.cast(), length as usize) };
    length
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterRawInputDevices(
    devices: *const c_void,
    count: u32,
    size: u32,
) -> i32 {
    if devices.is_null() || count == 0 || size != DEVICE_SIZE {
        unsafe { SetLastError(87) };
        return 0;
    }
    for index in 0..count as usize {
        let device = unsafe { devices.cast::<Device>().add(index).read_unaligned() };
        let request =
            u64::from(device.page) | u64::from(device.usage) << 16 | u64::from(device.flags) << 32;
        let code = native(abi::RAW_INPUT, request, device.window as u64, 0);
        if code != 0 {
            unsafe { SetLastError(u32::try_from(code).unwrap_or(87)) };
            return 0;
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DefRawInputProc(
    _packets: *const *const c_void,
    _count: i32,
    size: u32,
) -> isize {
    if size == HEADER_SIZE { 0 } else { -1 }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRawInputDeviceInfoA(
    h: Handle,
    command: u32,
    data: *mut c_void,
    count: *mut u32,
) -> u32 {
    // No registered raw devices, so there is no device name to transcode.
    unsafe { GetRawInputDeviceInfoW(h, command, data, count) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRawInputBuffer(
    data: *mut c_void,
    size: *mut u32,
    header: u32,
) -> u32 {
    if size.is_null() || header != HEADER_SIZE || (data as usize) & 3 != 0 {
        return fail(87);
    }
    let first = native(abi::RAW_INPUT, 0, 0, 1);
    if first == 0 {
        unsafe { size.write(0) };
        return 0;
    }
    // WOW64 has a distinct buffered layout with an eight-byte aligned body.
    if cfg!(target_pointer_width = "32") || Keyboard::from_handle(first).is_none() {
        return fail(50);
    }
    if data.is_null() {
        unsafe { size.write(KEYBOARD_SIZE) };
        return 0;
    }
    let capacity = unsafe { size.read() } / KEYBOARD_SIZE;
    if capacity == 0 {
        unsafe { size.write(KEYBOARD_SIZE) };
        return fail(122);
    }
    let mut count = 0;
    while count < capacity {
        let Some(key) = Keyboard::from_handle(native(abi::RAW_INPUT, 0, 0, 2)) else {
            break;
        };
        let packet = keyboard_packet(key);
        unsafe {
            let dst = data.cast::<u8>().add(count as usize * packet.len());
            core::ptr::copy_nonoverlapping(packet.as_ptr(), dst, packet.len());
        }
        count += 1;
    }
    unsafe { size.write(count * KEYBOARD_SIZE) };
    count
}
