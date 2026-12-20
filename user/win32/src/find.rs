//! Find handles retain genuine NT directory descriptions and their scan cursor.
use crate::{
    GetCurrentDirectoryW, Handle, SetLastError,
    files::{self, IoStatusBlock, NtOpenFile, NtQueryDirectoryFileEx},
    ntdll::{NtClose, ObjectAttributes, UnicodeString},
};
use core::{ffi::c_void, ptr};
use deados_bindings::SrwLock;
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
const _: () = {
    assert!(core::mem::size_of::<FindDataW>() == 592);
    assert!(core::mem::offset_of!(FindDataW, name) == 44);
    assert!(core::mem::offset_of!(FindDataW, alternate) == 564);
};
#[derive(Clone, Copy)]
struct Search {
    id: Handle,
    file: Handle,
    basic: bool,
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut SEARCHES: [Search; 16] = [Search { id: 0, file: 0, basic: false }; 16];
static mut NEXT: Handle = 0x40000000;
/// Every thread of the process shares the search table. Opening and the
/// first query run outside the lock; a slot is claimed only for a search
/// that has already succeeded.
fn locked<T>(f: impl FnOnce(&mut [Search; 16], &mut Handle) -> T) -> T {
    unsafe {
        crate::AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut SEARCHES), &mut *(&raw mut NEXT));
        crate::ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}
fn failure(error: u32) -> i32 {
    unsafe {
        SetLastError(error);
    }
    0
}
fn read_entry(file: Handle, expression: Option<&UnicodeString>) -> Result<FindDataW, u32> {
    unsafe {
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
            expression.map_or(ptr::null(), |value| value),
        );
        if status < 0 {
            return Err(files::status_error(status));
        }
        if io.information < 94 {
            return Err(18);
        }
        if io.information > size_of_val(&record) {
            return Err(13);
        }
        let bytes = core::slice::from_raw_parts(record.as_ptr().cast::<u8>(), io.information);
        let dword = |at| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let mut output = FindDataW::default();
        let name = dword(60) as usize;
        let short = usize::from(bytes[68]);
        if name % 2 != 0 || name > 518 || 94 + name > bytes.len() || short % 2 != 0 || short > 24 {
            return Err(206);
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
        Ok(output)
    }
}

unsafe fn query(file: Handle, expression: Option<&UnicodeString>, data: *mut FindDataW) -> i32 {
    if data.is_null() {
        return failure(87);
    }
    match read_entry(file, expression) {
        Ok(entry) => {
            unsafe { data.write(entry) };
            1
        }
        Err(error) => failure(error),
    }
}

fn open_directory(native: &[u16]) -> Result<Handle, u32> {
    let name = UnicodeString::from_slice(native);
    let attributes = ObjectAttributes::new(0, &name);
    let mut file = 0;
    let mut io = IoStatusBlock::default();
    let status = unsafe { NtOpenFile(&mut file, 0x100001, &attributes, &mut io, 7, 0x21) };
    if status < 0 {
        Err(files::status_error(status))
    } else {
        Ok(file)
    }
}

pub(crate) fn exact_entry(parent: &[u16], name: &[u16]) -> Result<FindDataW, u32> {
    if name.len() > deados_filename::MAX_EXPRESSION {
        return Err(206);
    }
    if name.is_empty()
        || name
            .iter()
            .any(|&u| matches!(u, 0 | 34 | 42 | 47 | 58 | 60 | 62 | 63 | 92))
    {
        return Err(123);
    }
    let directory = open_directory(parent)?;
    let expression = UnicodeString::from_slice(name);
    let entry = read_entry(directory, Some(&expression));
    let status = unsafe { NtClose(directory) };
    if status < 0 {
        return Err(files::status_error(status));
    }
    entry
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
        let split = input.iter().rposition(|u| matches!(*u, 92 | 47));
        let (directory, mask) = match split {
            Some(at) => (&input[..=at], &input[at + 1..]),
            None => (&[][..], input),
        };
        if mask.is_empty() || mask.len() > deados_filename::MAX_EXPRESSION {
            failure(123);
            return usize::MAX;
        }
        let mut path = [0u16; 512];
        let mut count;
        // Keep the extended local drive prefix intact for files::path. Its
        // question mark belongs to the namespace, never to the search mask.
        let extended_drive = matches!(directory, [92, 92, 63, 92, letter, 58, 92, ..]
            if matches!(*letter, 65..=90 | 97..=122));
        if extended_drive || (directory.len() >= 3 && directory[1] == 58) {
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
        let file = match open_directory(&native[..length]) {
            Ok(file) => file,
            Err(error) => {
                failure(error);
                return usize::MAX;
            }
        };
        let mut expression = [0u16; deados_filename::MAX_EXPRESSION];
        let count = match deados_filename::from_win32(mask, &mut expression) {
            Ok(n) => n,
            Err(_) => {
                NtClose(file);
                failure(123);
                return usize::MAX;
            }
        };
        let expression = UnicodeString::from_slice(&expression[..count]);
        if query(file, Some(&expression), data) == 0 {
            NtClose(file);
            return usize::MAX;
        }
        let claimed = locked(|searches, next| {
            let slot = searches.iter_mut().find(|search| search.id == 0)?;
            let id = *next;
            *next = id.checked_add(1)?;
            *slot = Search { id, file, basic: false };
            Some(id)
        });
        let Some(id) = claimed else {
            NtClose(file);
            failure(8);
            return usize::MAX;
        };
        id
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindNextFileW(search: Handle, data: *mut FindDataW) -> i32 {
    let Some(entry) = locked(|searches, _| {
        searches
            .iter()
            .find(|entry| entry.id == search && search != 0)
            .copied()
    }) else {
        return failure(6);
    };
    unsafe {
        let found = query(entry.file, None, data);
        if found != 0 && entry.basic {
            (*data).alternate = [0; 14];
        }
        found
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindClose(search: Handle) -> i32 {
    locked(|searches, _| {
        let Some(entry) = searches
            .iter_mut()
            .find(|entry| entry.id == search && search != 0)
        else {
            return failure(6);
        };
        let status = unsafe { NtClose(entry.file) };
        if status < 0 {
            return failure(files::status_error(status));
        }
        *entry = Search { id: 0, file: 0, basic: false };
        1
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindFirstFileExW(
    pattern: *const u16,
    level: u32,
    data: *mut c_void,
    search: u32,
    filter: *const c_void,
    flags: u32,
) -> Handle {
    if level > 1 || search > 2 || !filter.is_null() || flags & !7 != 0 {
        failure(87);
        return usize::MAX;
    }
    if search != 0 || flags & 1 != 0 {
        failure(50);
        return usize::MAX;
    }
    let handle = unsafe { FindFirstFileW(pattern, data.cast()) };
    if handle != usize::MAX && level == 1 {
        unsafe { (*data.cast::<FindDataW>()).alternate = [0; 14] };
        locked(|searches, _| {
            if let Some(entry) = searches.iter_mut().find(|entry| entry.id == handle) {
                entry.basic = true;
            }
        });
    }
    handle
}
