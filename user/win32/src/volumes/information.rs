//! Native queries backed by the retained object and its actual mounted volume.
use super::{discovery::guid, query, space, space_error};
use crate::{
    Handle, arch,
    files::IoStatusBlock,
    ntdll::{self, UnicodeString},
};
use core::{mem::size_of, ptr};
use deados_abi::{self as abi, ObjectQuery};

const SHORT: i32 = 0xc0000004u32 as i32;
const INVALID_CLASS: i32 = 0xc0000003u32 as i32;
const FAULT: i32 = 0xc0000005u32 as i32;
const UNSUPPORTED: i32 = 0xc00000bbu32 as i32;
const OVERFLOW: i32 = 0x80000005u32 as i32;

pub(crate) fn object(handle: Handle) -> Result<ObjectQuery, i32> {
    let mut v = ObjectQuery {
        access: 0,
        attributes: 0,
        handles: 0,
        references: 0,
        name: [0; 512],
        units: 0,
        kind: [0; 24],
    };
    let status = unsafe {
        ntdll::invoke(
            abi::HANDLE_SERVICE,
            abi::HANDLE_QUERY_OBJECT,
            arch::signed(handle),
            (&raw mut v) as u64,
            0,
            0,
            0,
        )
    };
    if status < 0 { Err(status) } else { Ok(v) }
}
fn volume(v: &ObjectQuery) -> Result<(u16, &[u16]), i32> {
    let path = &v.name[..v.units as usize];
    let Some(rest) = path.strip_prefix(&abi::ascii_wide::<18>(r"\Device\BootVolume")) else {
        return Err(UNSUPPORTED);
    };
    if let Some(external) = rest.strip_prefix(&abi::ascii_wide::<9>(r"\Volumes\"))
        && external.first().is_some_and(|c| (68..=90).contains(c))
        && external.get(1).is_none_or(|v| *v == 92)
    {
        return Ok((
            external[0],
            if external.len() > 1 {
                &external[1..]
            } else {
                &[92]
            },
        ));
    }
    Ok((67, if rest.is_empty() { &[92] } else { rest }))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFinalPathNameByHandleW(
    h: Handle,
    out: *mut u16,
    count: u32,
    flags: u32,
) -> u32 {
    if flags & !15 != 0 || !matches!(flags & 7, 0 | 1 | 2 | 4) {
        return space_error(87) as u32;
    }
    let v = match object(h) {
        Ok(v) => v,
        Err(e) => return space_error(crate::files::status_error(e)) as u32,
    };
    let Ok((drive, tail)) = volume(&v) else {
        return space_error(6) as u32;
    };
    let mut name = [0u16; 564];
    let prefix = match flags & 7 {
        0 => {
            name[..6].copy_from_slice(&[92, 92, 63, 92, drive, 58]);
            6
        }
        1 => {
            let Some(info) = query(drive) else {
                return space_error(3) as u32;
            };
            name[..48].copy_from_slice(&guid(&info)[..48]);
            48
        }
        2 => {
            let n = v.units as usize;
            name[..n].copy_from_slice(&v.name[..n]);
            n
        }
        _ => 0,
    };
    let n = if flags & 7 == 2 {
        prefix
    } else {
        name[prefix..prefix + tail.len()].copy_from_slice(tail);
        prefix + tail.len()
    };
    if count as usize <= n {
        return n as u32 + 1;
    }
    if out.is_null() {
        return space_error(87) as u32;
    }
    unsafe { ptr::copy_nonoverlapping(name.as_ptr(), out, n + 1) }
    n as u32
}

#[repr(C)]
struct Basic {
    attributes: u32,
    access: u32,
    handles: u32,
    references: u32,
    reserved: [u32; 10],
}
#[repr(C)]
struct TypeInfo {
    name: UnicodeString,
    reserved: [u32; 22],
}
const _: () = {
    assert!(size_of::<Basic>() == 56);
    assert!(
        size_of::<TypeInfo>()
            == if cfg!(target_pointer_width = "64") {
                104
            } else {
                96
            }
    );
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQueryObject(
    handle: Handle,
    class: u32,
    out: *mut u8,
    len: u32,
    returned: *mut u32,
) -> i32 {
    let v = match object(handle) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let kind = &v.kind[..v.kind.iter().position(|v| *v == 0).unwrap_or(v.kind.len())];
    let text = if class == 2 {
        kind
    } else {
        &v.name[..v.units as usize]
    };
    if class == 1
        && text.is_empty()
        && (kind == abi::ascii_wide::<3>("Key") || kind == abi::ascii_wide::<7>("Section"))
    {
        return UNSUPPORTED;
    }
    let size = match class {
        0 => {
            if len != 56 {
                return SHORT;
            }
            56
        }
        1 => {
            size_of::<UnicodeString>()
                + if text.is_empty() {
                    0
                } else {
                    (text.len() + 1) * 2
                }
        }
        2 => size_of::<TypeInfo>() + ((text.len() + 1) * 2).next_multiple_of(size_of::<usize>()),
        4 => 2,
        _ => return INVALID_CLASS,
    };
    if !returned.is_null() {
        unsafe { returned.write_unaligned(size as u32) }
    }
    if (len as usize) < size {
        return SHORT;
    }
    if out.is_null() {
        return FAULT;
    }
    unsafe {
        out.write_bytes(0, size);
        match class {
            0 => out.cast::<Basic>().write_unaligned(Basic {
                attributes: v.attributes,
                access: v.access,
                handles: v.handles,
                references: v.references,
                reserved: [0; 10],
            }),
            4 => {
                out.write((v.attributes >> 1) as u8);
                out.add(1).write((v.attributes & 1) as u8)
            }
            _ if !text.is_empty() => {
                let offset = if class == 2 {
                    size_of::<TypeInfo>()
                } else {
                    size_of::<UnicodeString>()
                };
                let start = out.add(offset);
                ptr::copy_nonoverlapping(text.as_ptr().cast::<u8>(), start, text.len() * 2);
                let mut s = UnicodeString::from_slice(text);
                s.maximum += 2;
                s.buffer = start.cast();
                out.cast::<UnicodeString>().write_unaligned(s);
            }
            _ => (),
        }
    }
    0
}

fn dword(data: &mut [u8], at: usize, n: u32) {
    data[at..at + 4].copy_from_slice(&n.to_le_bytes())
}
fn qword(data: &mut [u8], at: usize, n: u64) {
    data[at..at + 8].copy_from_slice(&n.to_le_bytes())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQueryVolumeInformationFile(
    h: Handle,
    io: *mut IoStatusBlock,
    out: *mut u8,
    len: u32,
    class: u32,
) -> i32 {
    if io.is_null() || out.is_null() {
        return FAULT;
    }
    let v = match object(h) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let (drive, _) = match volume(&v) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let Some(info) = query(drive) else {
        return UNSUPPORTED;
    };
    let mut bytes = [0u8; 96];
    let (min, size) = match class {
        1 => {
            dword(&mut bytes, 8, info.serial);
            let n = info
                .label
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(info.label.len());
            dword(&mut bytes, 12, n as u32 * 2);
            for (i, c) in info.label[..n].iter().enumerate() {
                bytes[18 + i * 2..20 + i * 2].copy_from_slice(&c.to_le_bytes())
            }
            (24, 18 + n * 2)
        }
        3 | 7 => {
            let Ok([all, free, spc]) = space(Some(drive)) else {
                return UNSUPPORTED;
            };
            qword(&mut bytes, 0, all);
            qword(&mut bytes, 8, free);
            let at = if class == 7 {
                qword(&mut bytes, 16, free);
                24
            } else {
                16
            };
            dword(&mut bytes, at, spc as u32);
            dword(&mut bytes, at + 4, 512);
            (at + 8, at + 8)
        }
        4 => {
            dword(&mut bytes, 0, 7);
            dword(&mut bytes, 4, if info.writable == 0 { 2 } else { 0 });
            (8, 8)
        }
        5 => {
            let fs = match info.format {
                1 | 2 => "FAT",
                3 => "FAT32",
                4 => "NTFS",
                5 => "exFAT",
                6 => "DeadOSFS",
                _ => return UNSUPPORTED,
            };
            dword(
                &mut bytes,
                0,
                2 | if info.writable == 0 { 0x80000 } else { 0 },
            );
            dword(&mut bytes, 4, info.maximum_component);
            dword(&mut bytes, 8, fs.len() as u32 * 2);
            for (i, c) in fs.bytes().enumerate() {
                bytes[12 + 2 * i] = c
            }
            (16, 12 + fs.len() * 2)
        }
        _ => return INVALID_CLASS,
    };
    let len = len as usize;
    if len < min {
        return SHORT;
    }
    let written = len.min(size);
    let status = if written < size { OVERFLOW } else { 0 };
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), out, written);
        io.write_unaligned(IoStatusBlock {
            status: status as u32,
            information: written,
            ..Default::default()
        })
    }
    status
}
