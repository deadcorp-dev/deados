//! Native client provider for the selected x64 NT registry ABI and version API.
//! Service numbers match the selected source ABI and the public x64 table:
//! https://github.com/j00ru/windows-syscalls/blob/master/x64/csv/nt.csv
#![allow(non_snake_case)]
use crate::Handle;
use crate::arch::service;
use core::ffi::c_void;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQuerySystemInformation(
    class: u32,
    information: *mut c_void,
    length: u32,
    return_length: *mut u32,
) -> i32 {
    unsafe {
        service(
            deados_abi::PROCESSOR_TIMES_SERVICE,
            &[u64::from(class), information as u64, u64::from(length), return_length as u64],
        ) as i32
    }
}
#[repr(C)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum: u16,
    #[cfg(target_pointer_width = "64")]
    pub padding: u32,
    pub buffer: *const u16,
}
impl UnicodeString {
    pub fn from_slice(text: &[u16]) -> Self {
        assert!(text.len() <= 32767);
        Self {
            length: (text.len() * 2) as u16,
            maximum: (text.len() * 2) as u16,
            #[cfg(target_pointer_width = "64")]
            padding: 0,
            buffer: text.as_ptr(),
        }
    }
}
#[repr(C)]
pub struct ObjectAttributes {
    pub length: u32,
    #[cfg(target_pointer_width = "64")]
    pub padding: u32,
    pub root: Handle,
    pub name: *const UnicodeString,
    pub attributes: u32,
    #[cfg(target_pointer_width = "64")]
    pub padding2: u32,
    pub security: *const c_void,
    pub qos: *const c_void,
}
impl ObjectAttributes {
    pub fn new(root: Handle, name: &UnicodeString) -> Self {
        Self {
            length: size_of::<Self>() as u32,
            #[cfg(target_pointer_width = "64")]
            padding: 0,
            root,
            name,
            attributes: 0x40,
            #[cfg(target_pointer_width = "64")]
            padding2: 0,
            security: core::ptr::null(),
            qos: core::ptr::null(),
        }
    }
}
const _: () = {
    use core::mem::offset_of;
    use deados_bindings::ntdll;
    assert!(size_of::<UnicodeString>() == size_of::<ntdll::UnicodeString>());
    assert!(offset_of!(UnicodeString, buffer) == offset_of!(ntdll::UnicodeString, buffer));
    assert!(size_of::<ObjectAttributes>() == size_of::<ntdll::ObjectAttributes>());
    assert!(offset_of!(ObjectAttributes, name) == offset_of!(ntdll::ObjectAttributes, object_name));
    assert!(offset_of!(ObjectAttributes, security) == offset_of!(ntdll::ObjectAttributes, security_descriptor));
};
#[repr(C)]
pub struct OsVersionInfo {
    pub size: u32,
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub platform: u32,
    pub service_pack: [u16; 128],
}
impl OsVersionInfo {
    pub const fn new() -> Self {
        Self {
            size: 276,
            major: 0,
            minor: 0,
            build: 0,
            platform: 0,
            service_pack: [0; 128],
        }
    }
}
/// A service that NTDLL itself implements on x64. Its export there is a
/// system call stub that scripts/runtime.py generates from this declaration,
/// because native clients read, copy and replace those instructions. Shared
/// code calls the export, so a replacement also sees the Win32 calls. The
/// body is the i386 transport.
macro_rules! native {
    ($number:literal;
        pub unsafe extern "system" fn $name:ident($($argument:ident: $kind:ty),* $(,)?) -> i32 $body:block
    ) => {
        #[cfg(target_arch = "x86_64")]
        #[link(name = "ntdll", kind = "raw-dylib")]
        unsafe extern "system" {
            #[allow(dead_code)]
            pub fn $name($($argument: $kind),*) -> i32;
        }
        #[cfg(target_arch = "x86")]
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $name($($argument: $kind),*) -> i32 {
            const SERVICE: u64 = $number;
            $body
        }
    };
}
pub(crate) use native;

pub(super) unsafe fn invoke(number: u64, a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> i32 {
    unsafe { service(number, &[a, b, c, d, e, f]) as i32 }
}
pub(super) unsafe fn invoke9(number: u64, a: u64, b: u64, c: u64, d: u64, extra: [u64; 5]) -> i32 {
    let [e, f, g, h, i] = extra;
    unsafe { service(number, &[a, b, c, d, e, f, g, h, i]) as i32 }
}
/// Termination transport: current pseudo handle or an owned process handle
/// granted PROCESS_TERMINATE. Kernel process ownership determines the target.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtTerminateProcess(process: Handle, status: i32) -> i32 {
    unsafe { invoke(0x2c, crate::arch::signed(process), status as u32 as u64, 0, 0, 0, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtContinue(context: *mut deados_bindings::Context, alert: u8) -> i32 {
    unsafe { invoke(deados_abi::EXCEPTION_SERVICE, 0, context as u64, u64::from(alert), 0, 0, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtRaiseException(
    record: *mut deados_bindings::ExceptionRecord,
    context: *mut deados_bindings::Context,
    first_chance: u8,
) -> i32 {
    unsafe {
        invoke(
            deados_abi::EXCEPTION_SERVICE, 1, record as u64, context as u64,
            u64::from(first_chance), 0, 0,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtOpenKey(
    output: *mut Handle,
    access: u32,
    attributes: *const ObjectAttributes,
) -> i32 {
    unsafe {
        invoke(
            0x12,
            output as u64,
            access as u64,
            attributes as u64,
            0,
            0,
            0,
        )
    }
}
pub(super) unsafe fn invoke11(
    number: u64,
    a: u64,
    b: u64,
    c: u64,
    d: u64,
    extra: [u64; 7],
) -> i32 {
    let [e, f, g, h, i, j, k] = extra;
    unsafe { service(number, &[a, b, c, d, e, f, g, h, i, j, k]) as i32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQueryInformationProcess(
    process: Handle,
    class: u32,
    output: *mut c_void,
    length: u32,
    returned: *mut u32,
) -> i32 {
    unsafe {
        invoke(
            0x19,
            crate::arch::signed(process),
            class as u64,
            output as u64,
            length as u64,
            returned as u64,
            0,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtWaitForSingleObject(
    handle: Handle,
    alertable: u8,
    timeout: *const i64,
) -> i32 {
    let status = unsafe {
        invoke(
            0x4,
            crate::arch::signed(handle),
            alertable as u64,
            timeout as u64,
            0,
            0,
            0,
        )
    };
    crate::synchronization::finish_alertable_wait(status)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQueryValueKey(
    key: Handle,
    name: *const UnicodeString,
    class: u32,
    output: *mut c_void,
    length: u32,
    returned: *mut u32,
) -> i32 {
    unsafe {
        invoke(
            0x17,
            key as u64,
            name as u64,
            class as u64,
            output as u64,
            length as u64,
            returned as u64,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQueryKey(
    key: Handle,
    class: u32,
    output: *mut c_void,
    length: u32,
    returned: *mut u32,
) -> i32 {
    unsafe {
        invoke(
            0x16,
            key as u64,
            class as u64,
            output as u64,
            length as u64,
            returned as u64,
            0,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtClose(handle: Handle) -> i32 {
    unsafe { invoke(0xf, handle as u64, 0, 0, 0, 0, 0) }
}
pub unsafe fn open_key(root: Handle, path: &[u16], access: u32) -> Result<Handle, i32> {
    let name = UnicodeString::from_slice(path);
    let attributes = ObjectAttributes::new(root, &name);
    let mut output = 0;
    let status = unsafe { NtOpenKey(&mut output, access, &attributes) };
    if status < 0 { Err(status) } else { Ok(output) }
}
#[repr(C, align(8))]
struct Packet([u8; 512]);
pub unsafe fn query_value(key: Handle, name: &str, output: &mut [u8]) -> Result<(u32, usize), i32> {
    let mut units = [0; 128];
    let count = name.encode_utf16().count();
    if count > units.len() {
        return Err(0xc0000106u32 as i32);
    }
    for (out, unit) in units.iter_mut().zip(name.encode_utf16()) {
        *out = unit;
    }
    let name = UnicodeString::from_slice(&units[..count]);
    let mut packet = Packet([0; 512]);
    let mut returned = 0;
    let status = unsafe {
        NtQueryValueKey(
            key,
            &name,
            2,
            packet.0.as_mut_ptr().cast(),
            packet.0.len() as u32,
            &mut returned,
        )
    };
    if status < 0 {
        return Err(status);
    }
    let kind = u32::from_le_bytes(packet.0[4..8].try_into().unwrap());
    let length = u32::from_le_bytes(packet.0[8..12].try_into().unwrap()) as usize;
    if length > output.len() || length > packet.0.len() - 12 {
        return Err(0xc0000023u32 as i32);
    }
    output[..length].copy_from_slice(&packet.0[12..12 + length]);
    Ok((kind, length))
}
pub unsafe fn query_dword(key: Handle, name: &str) -> Result<u32, i32> {
    let mut bytes = [0; 4];
    let (kind, count) = unsafe { query_value(key, name, &mut bytes) }?;
    if kind != 4 || count != 4 {
        return Err(0xc0000024u32 as i32);
    }
    Ok(u32::from_le_bytes(bytes))
}
/// Contract: Microsoft `RtlGetVersion`; the version recorded in the PEB,
/// without manifest compatibility.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlGetVersion(output: *mut OsVersionInfo) -> i32 {
    unsafe { crate::version::rtl_get_version(output.cast()) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQueryInformationThread(
    thread: Handle,
    class: u32,
    information: *mut c_void,
    length: u32,
    return_length: *mut u32,
) -> i32 {
    // ThreadTimes on AMD64 build 26100 returns four LARGE_INTEGERs in
    // the same order as GetThreadTimes. No other class is implemented.
    if class != 1 {
        return 0xc0000003u32 as i32;
    }
    if length != 32 {
        return 0xc0000004u32 as i32;
    }
    if information.is_null() {
        return 0xc0000005u32 as i32;
    }
    let status = unsafe {
        invoke(
            deados_abi::THREAD_SERVICE,
            20,
            crate::arch::signed(thread),
            information as u64,
            0, 0, 0,
        )
    };
    if status >= 0 && !return_length.is_null() {
        unsafe { return_length.write(32) };
    }
    status
}
