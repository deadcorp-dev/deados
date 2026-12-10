//! Find handles retain genuine NT directory descriptions and their scan cursor.
use crate::{
    GetCurrentDirectoryW, Handle, SetLastError,
    files::{self, IoStatusBlock, NtOpenFile, NtQueryDirectoryFileEx},
    ntdll::{NtClose, ObjectAttributes, UnicodeString},
};
use core::ptr;
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FileTime {
    pub low: u32,
    pub high: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FindDataW {
    pub attributes: u32,
    pub creation: FileTime,
    pub access: FileTime,
    pub write: FileTime,
    pub size_high: u32,
    pub size_low: u32,
    pub reserved0: u32,
    pub reserved1: u32,
    pub name: [u16; 260],
    pub alternate: [u16; 14],
}
impl Default for FindDataW {
    fn default() -> Self {
        Self {
            attributes: 0,
            creation: FileTime::default(),
            access: FileTime::default(),
            write: FileTime::default(),
            size_high: 0,
            size_low: 0,
            reserved0: 0,
            reserved1: 0,
            name: [0; 260],
            alternate: [0; 14],
        }
    }
}
const _: () = assert!(core::mem::size_of::<FindDataW>() == 592);
#[derive(Clone, Copy)]
struct Search {
    id: Handle,
    file: Handle,
}
static mut SEARCHES: [Search; 16] = [Search { id: 0, file: 0 }; 16];
static mut NEXT: Handle = 0x40000000;
fn failure(error: u32) -> i32 {
    unsafe {
        SetLastError(error);
    }
    0
}
unsafe fn query(file: Handle, expression: *const UnicodeString, data: *mut FindDataW) -> i32 {
    unsafe {
        if data.is_null() {
            return failure(87);
        }
        let mut record = [0u64; 128];
        let mut io = IoStatusBlock::default();
        let status = NtQueryDirectoryFileEx(
            file,
            0,
            None,
            ptr::null_mut(),
            &mut io,
            record.as_mut_ptr().cast(),
            1024,
            3,
            2,
            expression,
        );
        if status < 0 {
            return failure(files::status_error(status));
        }
        if io.information < 94 {
            return failure(18);
        }
        let bytes = core::slice::from_raw_parts(record.as_ptr().cast::<u8>(), io.information);
        let dword = |at| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let mut output = FindDataW::default();
        let name = dword(60) as usize;
        let short = usize::from(bytes[68]);
        if name % 2 != 0 || name > 518 || 94 + name > bytes.len() || short % 2 != 0 || short > 24 {
            return failure(206);
        }
        output.attributes = dword(56);
        output.creation = FileTime {
            low: dword(8),
            high: dword(12),
        };
        output.access = FileTime {
            low: dword(16),
            high: dword(20),
        };
        output.write = FileTime {
            low: dword(24),
            high: dword(28),
        };
        output.size_low = dword(40);
        output.size_high = dword(44);
        for (unit, pair) in output
            .name
            .iter_mut()
            .zip(bytes[94..94 + name].chunks_exact(2))
        {
            *unit = u16::from_le_bytes([pair[0], pair[1]]);
        }
        for (unit, pair) in output
            .alternate
            .iter_mut()
            .zip(bytes[70..70 + short].chunks_exact(2))
        {
            *unit = u16::from_le_bytes([pair[0], pair[1]]);
        }
        ptr::write(data, output);
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindFirstFileW(pattern: *const u16, data: *mut FindDataW) -> Handle {
    unsafe {
        if data.is_null() {
            failure(87);
            return usize::MAX;
        }
        let Some(input) = crate::process::units(pattern, 507) else {
            failure(206);
            return usize::MAX;
        };
        let Some(index) =
            (0..16).find(|index| (&raw const SEARCHES).cast::<Search>().add(*index).read().id == 0)
        else {
            failure(8);
            return usize::MAX;
        };
        let id = NEXT;
        let Some(next) = id.checked_add(1) else {
            failure(8);
            return usize::MAX;
        };
        let split = input.iter().rposition(|u| matches!(*u, 92 | 47));
        let (directory, mask) = match split {
            Some(at) => (&input[..=at], &input[at + 1..]),
            None => (&[][..], input),
        };
        if mask.is_empty() || mask.len() > 128 {
            failure(123);
            return usize::MAX;
        }
        let mut path = [0u16; 512];
        let mut count;
        if directory.len() >= 3 && directory[1] == 58 {
            path[..directory.len()].copy_from_slice(directory);
            count = directory.len();
        } else {
            let current = GetCurrentDirectoryW(508, path.as_mut_ptr());
            if current == 0 || current >= 508 {
                failure(206);
                return usize::MAX;
            }
            count = current as usize;
            if path[count - 1] != 92 {
                path[count] = 92;
                count += 1;
            }
            if !directory.is_empty() {
                if directory.first() == Some(&92) || count + directory.len() > 507 {
                    failure(123);
                    return usize::MAX;
                }
                path[count..count + directory.len()].copy_from_slice(directory);
                count += directory.len();
            }
        }
        path[count] = 0;
        let mut native = [0; 512];
        let length = match files::path(path.as_ptr(), &mut native) {
            Ok(length) => length,
            Err(status) => {
                failure(files::status_error(status));
                return usize::MAX;
            }
        };
        let name = UnicodeString::from_slice(&native[..length]);
        let attributes = ObjectAttributes::new(0, &name);
        let mut file = 0;
        let mut io = IoStatusBlock::default();
        let status = NtOpenFile(&mut file, 0x100001, &attributes, &mut io, 7, 0x21);
        if status < 0 {
            failure(files::status_error(status));
            return usize::MAX;
        }
        let mut expression = [0u16; 128];
        let count = match deados_filename::from_win32(mask, &mut expression) {
            Ok(n) => n,
            Err(_) => {
                NtClose(file);
                failure(123);
                return usize::MAX;
            }
        };
        let expression = UnicodeString::from_slice(&expression[..count]);
        if query(file, &expression, data) == 0 {
            NtClose(file);
            return usize::MAX;
        }
        (&raw mut SEARCHES)
            .cast::<Search>()
            .add(index)
            .write(Search { id, file });
        NEXT = next;
        id
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindNextFileW(search: Handle, data: *mut FindDataW) -> i32 {
    unsafe {
        for index in 0..16 {
            let entry = (&raw const SEARCHES).cast::<Search>().add(index).read();
            if entry.id == search && search != 0 {
                return query(entry.file, ptr::null(), data);
            }
        }
        failure(6)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindClose(search: Handle) -> i32 {
    unsafe {
        for index in 0..16 {
            let entry = (&raw mut SEARCHES).cast::<Search>().add(index);
            let value = entry.read();
            if value.id == search && search != 0 {
                let status = NtClose(value.file);
                if status < 0 {
                    return failure(files::status_error(status));
                }
                entry.write(Search { id: 0, file: 0 });
                return 1;
            }
        }
        failure(6)
    }
}
