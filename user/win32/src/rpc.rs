//! RPC runtime UUID operations and ownership of RPC-allocated strings.
use core::ptr;
use deados_bindings::rpcrt4::Uuid;

const OK: i32 = 0;
const OUT_OF_MEMORY: i32 = 14;
const INVALID_ARGUMENT: i32 = 87;
const INVALID_STRING_UUID: i32 = 1705;
const CANNOT_SUPPORT: i32 = 1764;
const TEXT_LENGTH: usize = 36;

fn from_network(bytes: [u8; 16]) -> Uuid {
    Uuid {
        data1: u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        data2: u16::from_be_bytes([bytes[4], bytes[5]]),
        data3: u16::from_be_bytes([bytes[6], bytes[7]]),
        data4: [
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ],
    }
}

fn network(uuid: Uuid) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&uuid.data1.to_be_bytes());
    bytes[4..6].copy_from_slice(&uuid.data2.to_be_bytes());
    bytes[6..8].copy_from_slice(&uuid.data3.to_be_bytes());
    bytes[8..].copy_from_slice(&uuid.data4);
    bytes
}

fn hex(unit: u16) -> Option<u8> {
    match unit {
        48..=57 => Some((unit - 48) as u8),
        65..=70 => Some((unit - 65 + 10) as u8),
        97..=102 => Some((unit - 97 + 10) as u8),
        _ => None,
    }
}

pub(crate) fn parse(text: &[u16]) -> Option<Uuid> {
    let mut at = 0;
    let mut bytes = [0; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            if text[at] != b'-' as u16 {
                return None;
            }
            at += 1;
        }
        *byte = hex(text[at])? * 16 + hex(text[at + 1])?;
        at += 2;
    }
    Some(from_network(bytes))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UuidFromStringW(text: *const u16, uuid: *mut Uuid) -> i32 {
    if uuid.is_null() {
        return INVALID_ARGUMENT;
    }
    let decoded = if text.is_null() {
        Some(Uuid::default())
    } else {
        unsafe { crate::process::units(text, TEXT_LENGTH) }
            .filter(|text| text.len() == TEXT_LENGTH)
            .and_then(parse)
    };
    let Some(decoded) = decoded else {
        return INVALID_STRING_UUID;
    };
    unsafe { uuid.write(decoded) };
    OK
}

pub(crate) fn format_uuid(uuid: Uuid, result: &mut [u16], digits: &[u8; 16]) {
    let bytes = network(uuid);
    let mut at = 0;
    for (index, byte) in bytes.into_iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            result[at] = b'-' as u16;
            at += 1;
        }
        result[at] = digits[(byte >> 4) as usize] as u16;
        result[at + 1] = digits[(byte & 15) as usize] as u16;
        at += 2;
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UuidToStringW(uuid: *const Uuid, output: *mut *mut u16) -> i32 {
    if uuid.is_null() || output.is_null() {
        return INVALID_ARGUMENT;
    }
    let mut result = [0u16; TEXT_LENGTH + 1];
    format_uuid(
        unsafe { uuid.read() },
        &mut result[..TEXT_LENGTH],
        b"0123456789abcdef",
    );
    let allocation =
        unsafe { crate::HeapAlloc(crate::GetProcessHeap(), 0, size_of_val(&result)) }.cast::<u16>();
    if allocation.is_null() {
        return OUT_OF_MEMORY;
    }
    unsafe {
        ptr::copy_nonoverlapping(result.as_ptr(), allocation, result.len());
        output.write(allocation);
    }
    OK
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RpcStringFreeW(text: *mut *mut u16) -> i32 {
    if text.is_null() {
        return INVALID_ARGUMENT;
    }
    let allocation = unsafe { text.read() };
    if !allocation.is_null() {
        if unsafe { crate::HeapFree(crate::GetProcessHeap(), 0, allocation.cast()) } == 0 {
            return INVALID_ARGUMENT;
        }
        unsafe { text.write(ptr::null_mut()) };
    }
    OK
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UuidCreate(uuid: *mut Uuid) -> i32 {
    if uuid.is_null() {
        return INVALID_ARGUMENT;
    }
    let mut bytes = [0u8; 16];
    if !crate::random::fill(&mut bytes) {
        return CANNOT_SUPPORT;
    }
    bytes[6] = (bytes[6] & 15) | 0x40;
    bytes[8] = (bytes[8] & 63) | 0x80;
    unsafe { uuid.write(from_network(bytes)) };
    OK
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UuidToStringA(uuid: *const Uuid, output: *mut *mut u8) -> i32 {
    if uuid.is_null() || output.is_null() {
        return INVALID_ARGUMENT;
    }
    let mut result = [0u16; TEXT_LENGTH + 1];
    format_uuid(
        unsafe { uuid.read() },
        &mut result[..TEXT_LENGTH],
        b"0123456789abcdef",
    );
    let allocation =
        unsafe { crate::HeapAlloc(crate::GetProcessHeap(), 0, result.len()) }.cast::<u8>();
    if allocation.is_null() {
        return OUT_OF_MEMORY;
    }
    unsafe {
        ptr::copy_nonoverlapping(result.map(|v| v as u8).as_ptr(), allocation, result.len());
        output.write(allocation);
    }
    OK
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RpcStringFreeA(text: *mut *mut u8) -> i32 {
    // The RPC allocation is freed without inspecting its characters.
    unsafe { RpcStringFreeW(text.cast()) }
}
