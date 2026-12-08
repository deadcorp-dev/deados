//! Native client provider for the selected x64 NT registry ABI and version API.
//! Service numbers match the selected source ABI and the public x64 table:
//! https://github.com/j00ru/windows-syscalls/blob/master/x64/csv/nt.csv
#![allow(non_snake_case)]
use crate::Handle;
use core::{arch::asm, ffi::c_void};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQuerySystemInformation(
    class: u32,
    information: *mut c_void,
    length: u32,
    return_length: *mut u32,
) -> i32 {
    let mut status = deados_abi::PROCESSOR_TIMES_SERVICE;
    unsafe {
        asm!("syscall",inlateout("rax") status,in("r10") u64::from(class),in("rdx") information,in("r8") u64::from(length),in("r9") return_length,lateout("rcx") _,lateout("r11") _,options(nostack));
    }
    status as i32
}
#[repr(C)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum: u16,
    pub padding: u32,
    pub buffer: *const u16,
}
impl UnicodeString {
    pub fn from_slice(text: &[u16]) -> Self {
        assert!(text.len() <= 32767);
        Self {
            length: (text.len() * 2) as u16,
            maximum: (text.len() * 2) as u16,
            padding: 0,
            buffer: text.as_ptr(),
        }
    }
}
#[repr(C)]
pub struct ObjectAttributes {
    pub length: u32,
    pub padding: u32,
    pub root: Handle,
    pub name: *const UnicodeString,
    pub attributes: u32,
    pub padding2: u32,
    pub security: *const c_void,
    pub qos: *const c_void,
}
impl ObjectAttributes {
    pub fn new(root: Handle, name: &UnicodeString) -> Self {
        Self {
            length: 48,
            padding: 0,
            root,
            name,
            attributes: 0x40,
            padding2: 0,
            security: core::ptr::null(),
            qos: core::ptr::null(),
        }
    }
}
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
pub(super) unsafe fn invoke(service: u64, a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> i32 {
    let result: u64;
    unsafe {
        asm!("sub rsp, 56","mov [rsp + 40], {fifth}","mov [rsp + 48], {sixth}","syscall","add rsp, 56",
        fifth=in(reg)e,sixth=in(reg)f,inlateout("rax")service=>result,in("r10")a,in("rdx")b,in("r8")c,in("r9")d,
        lateout("rcx") _,lateout("r11") _);
    }
    result as i32
}
pub(super) unsafe fn invoke9(service: u64, a: u64, b: u64, c: u64, d: u64, extra: [u64; 5]) -> i32 {
    let result: u64;
    unsafe {
        asm!("sub rsp, 88","mov [rsp+40], {e}","mov [rsp+48], {f}","mov [rsp+56], {g}",
        "mov [rsp+64], {h}","mov [rsp+72], {i}","syscall","add rsp, 88",
        e=in(reg)extra[0],f=in(reg)extra[1],g=in(reg)extra[2],h=in(reg)extra[3],i=in(reg)extra[4],
        inlateout("rax")service=>result,in("r10")a,in("rdx")b,in("r8")c,in("r9")d,lateout("rcx") _,lateout("r11") _);
    }
    result as i32
}
/// Termination transport: current pseudo handle or an owned process handle
/// granted PROCESS_TERMINATE. Kernel process ownership determines the target.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtTerminateProcess(process: Handle, status: i32) -> i32 {
    unsafe { invoke(0x2c, process as u64, status as u32 as u64, 0, 0, 0, 0) }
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
    service: u64,
    a: u64,
    b: u64,
    c: u64,
    d: u64,
    extra: [u64; 7],
) -> i32 {
    let result: u64;
    unsafe {
        asm!("sub rsp, 104",
        "mov rcx, [{extra}]","mov [rsp+40], rcx","mov rcx, [{extra}+8]","mov [rsp+48], rcx",
        "mov rcx, [{extra}+16]","mov [rsp+56], rcx","mov rcx, [{extra}+24]","mov [rsp+64], rcx",
        "mov rcx, [{extra}+32]","mov [rsp+72], rcx","mov rcx, [{extra}+40]","mov [rsp+80], rcx",
        "mov rcx, [{extra}+48]","mov [rsp+88], rcx","syscall","add rsp, 104",
        extra=in(reg)extra.as_ptr(),inlateout("rax")service=>result,in("r10")a,in("rdx")b,in("r8")c,in("r9")d,
        out("rcx") _,lateout("r11") _);
    }
    result as i32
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
            process as u64,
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
    unsafe {
        invoke(
            0x4,
            handle as u64,
            alertable as u64,
            timeout as u64,
            0,
            0,
            0,
        )
    }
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
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlGetVersion(output: *mut OsVersionInfo) -> i32 {
    if output.is_null() || unsafe { (*output).size } != 276 {
        return 0xc000000du32 as i32;
    }
    let mut path = [0u16; 80];
    let text = "\\Registry\\Machine\\Software\\Microsoft\\Windows NT\\CurrentVersion";
    for (out, unit) in path.iter_mut().zip(text.encode_utf16()) {
        *out = unit;
    }
    let result = (|| -> Result<(), i32> {
        unsafe {
            let key = open_key(0, &path[..text.encode_utf16().count()], 0x20019)?;
            let values = (|| -> Result<(u32, u32, u32), i32> {
                let major = query_dword(key, "CurrentMajorVersionNumber")?;
                let minor = query_dword(key, "CurrentMinorVersionNumber")?;
                let mut bytes = [0; 64];
                let (kind, count) = query_value(key, "CurrentBuildNumber", &mut bytes)?;
                if kind != 1 || count & 1 != 0 {
                    return Err(0xc0000024u32 as i32);
                }
                let mut build = 0u32;
                for pair in bytes[..count].chunks_exact(2) {
                    let unit = u16::from_le_bytes([pair[0], pair[1]]);
                    if unit == 0 {
                        break;
                    }
                    if !(48..=57).contains(&unit) {
                        return Err(0xc000000du32 as i32);
                    }
                    build = build
                        .checked_mul(10)
                        .and_then(|b| b.checked_add(u32::from(unit - 48)))
                        .ok_or(0xc0000095u32 as i32)?;
                }
                Ok((major, minor, build))
            })();
            let close = NtClose(key);
            let (major, minor, build) = values?;
            if close < 0 {
                return Err(close);
            }
            output.write(OsVersionInfo {
                size: 276,
                major,
                minor,
                build,
                platform: 2,
                service_pack: [0; 128],
            });
            Ok(())
        }
    })();
    match result {
        Ok(()) => 0,
        Err(status) => status,
    }
}
