//! Explorer's private, same-volume store. Ixxxxxxx describes Rxxxxxxx.
//! Create and flush the original name before moving the payload. Remove
//! the record last so a failed restore never discards recovery information.
use super::{
    operations::{check_source, joined},
    *,
};

pub(super) const LOCATION: &str = "Recycle Bin";
const STORE: &str = "DEADOS.BIN";
const MAGIC: &str = "DeadOS Recycle Bin 1\n";

fn read(path: &str) -> Result<String, u32> {
    let mut data = [0u8; 2048];
    let mut count = 0;
    unsafe {
        let file = CreateFileW(wide(path).as_ptr(), 0x80000000, 1, null(), 3, 0, null_mut());
        if file as isize == -1 {
            return Err(GetLastError());
        }
        let ok = ReadFile(
            file,
            data.as_mut_ptr().cast(),
            data.len() as u32,
            &mut count,
            null_mut(),
        );
        let error = GetLastError();
        CloseHandle(file);
        if ok == 0 {
            return Err(error);
        }
    }
    if count as usize >= data.len() {
        return Err(13);
    }
    core::str::from_utf8(&data[..count as usize])
        .map(String::from)
        .map_err(|_| 13)
}

fn create(path: &str, data: &str) -> Result<(), u32> {
    let path = wide(path);
    let mut count = 0;
    unsafe {
        let file = CreateFileW(path.as_ptr(), 0x40000000, 0, null(), 1, 0x80, null_mut());
        if file as isize == -1 {
            return Err(GetLastError());
        }
        let result = if WriteFile(
            file,
            data.as_ptr().cast(),
            data.len() as u32,
            &mut count,
            null_mut(),
        ) == 0
        {
            Err(GetLastError())
        } else if count as usize != data.len() {
            Err(112)
        } else if FlushFileBuffers(file) == 0 {
            Err(GetLastError())
        } else {
            Ok(())
        };
        let closed = CloseHandle(file);
        if result.is_err() || closed == 0 {
            let error = result.err().unwrap_or_else(|| GetLastError());
            DeleteFileW(path.as_ptr());
            return Err(error);
        }
        Ok(())
    }
}

fn owned(store: &str) -> bool {
    let attrs = unsafe { GetFileAttributesW(wide(store).as_ptr()) };
    attrs & (16 | 0x400) == 16 && read(&joined(store, "FORMAT")).as_deref() == Ok(MAGIC)
}

fn storage(root: &str) -> Result<String, u32> {
    let store = joined(root, STORE);
    if !owned(&store) {
        let path = wide(&store);
        if unsafe { CreateDirectoryW(path.as_ptr(), null()) } == 0 {
            return Err(unsafe { GetLastError() });
        }
        if let Err(error) = create(&joined(&store, "FORMAT"), MAGIC) {
            unsafe {
                RemoveDirectoryW(path.as_ptr());
            }
            return Err(error);
        }
    }
    Ok(store)
}

fn reserved(relative: &str) -> bool {
    relative
        .split('\\')
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case(STORE))
}

pub(super) fn private(path: &str) -> bool {
    path.get(3..).is_some_and(reserved) && owned(&joined(&path[..3], STORE))
}

fn valid(relative: &str) -> bool {
    !reserved(relative)
        && relative.encode_utf16().count() < 509
        && relative.split('\\').all(|s| {
            !s.is_empty()
                && !s.ends_with(['.', ' '])
                && s.encode_utf16().count() <= 255
                && !s.chars().any(|c| c < ' ' || "/:*?\"<>|".contains(c))
        })
}

fn record(relative: &str, directory: bool) -> String {
    let kind = if directory { 'D' } else { 'F' };
    format!("{MAGIC}{kind}{relative}\n")
}

fn moved(from: &str, to: &str) -> Result<(), u32> {
    unsafe {
        if MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), 0) == 0 {
            return Err(GetLastError());
        }
    }
    Ok(())
}

pub(super) fn put(row: &Row) -> Result<(), u32> {
    check_source(row)?;
    let relative = row.path.get(3..).filter(|p| valid(p)).ok_or(123u32)?;
    let store = storage(&row.path[..3])?;
    let data = record(relative, row.directory);
    let seed = unsafe { GetTickCount() };
    for n in 0..4096 {
        let id = seed.wrapping_add(n) & 0x0fff_ffff;
        let payload = joined(&store, &format!("R{id:07X}"));
        let info = joined(&store, &format!("I{id:07X}"));
        if unsafe { GetFileAttributesW(wide(&payload).as_ptr()) } != u32::MAX {
            continue;
        }
        let error = unsafe { GetLastError() };
        if !matches!(error, 2 | 3) {
            return Err(error);
        }
        match create(&info, &data) {
            Err(80 | 183) => continue,
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        if let Err(error) = moved(&row.path, &payload) {
            unsafe {
                DeleteFileW(wide(&info).as_ptr());
            }
            return Err(error);
        }
        return Ok(());
    }
    Err(80)
}

// Only the displayed original location comes from disk. Derive the
// deletion target exclusively from the enumerated payload name.
fn original(row: &Row) -> Result<(String, String), u32> {
    let (store, name) = row.path.rsplit_once('\\').ok_or(13u32)?;
    let id = name
        .strip_prefix(['R', 'r'])
        .filter(|s| s.len() == 7 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or(13u32)?;
    let info = joined(store, &format!("I{id}"));
    let data = read(&info)?;
    let relative = data
        .strip_prefix(MAGIC)
        .and_then(|s| s.strip_prefix(if row.directory { 'D' } else { 'F' }))
        .and_then(|s| s.strip_suffix('\n'))
        .filter(|s| valid(s))
        .ok_or(13u32)?;
    Ok((info, joined(&store[..3], relative)))
}

pub(super) fn list() -> Result<Vec<Row>, u32> {
    let mut rows = Vec::new();
    for drive in drives() {
        let store = joined(&drive.path, STORE);
        if !owned(&store) {
            continue;
        }
        let read_only = !writable(&drive.path);
        for mut row in enumerate(&store)? {
            let Ok((_, path)) = original(&row) else {
                continue;
            };
            let i = path.rfind('\\').ok_or(13u32)?;
            row.name = path[i + 1..].to_string();
            row.detail = path[..i.max(3)].to_string();
            row.icon = file_kind(&row.name, row.directory).0;
            row.read_only = read_only;
            if read_only {
                row.status = "Read-only".to_string();
            }
            rows.push(row);
        }
    }
    Ok(rows)
}

fn remove(path: &str, directory: bool) -> Result<(), u32> {
    let name = wide(path);
    unsafe {
        let ok = if directory {
            RemoveDirectoryW(name.as_ptr())
        } else {
            DeleteFileW(name.as_ptr())
        };
        if ok == 0 {
            return Err(GetLastError());
        }
    }
    Ok(())
}

fn purge(row: &Row) -> Result<(), u32> {
    // Check the whole tree before deleting children in reverse order.
    let mut pending = alloc::vec![row.clone()];
    let mut paths = Vec::new();
    while let Some(item) = pending.pop() {
        check_source(&item)?;
        if item.directory {
            pending.extend(enumerate(&item.path)?);
        }
        paths.push((item.path, item.directory));
    }
    for (path, directory) in paths.into_iter().rev() {
        remove(&path, directory)?;
    }
    Ok(())
}

pub(super) fn finish(row: &Row, restore: bool) -> Result<(), u32> {
    check_source(row)?;
    if !writable(&row.path) {
        return Err(19);
    }
    let (info, path) = original(row)?;
    if !private(&row.path) || joined(&row.detail, &row.name) != path {
        return Err(13);
    }
    if restore {
        moved(&row.path, &path)?;
    } else {
        purge(row)?;
    }
    remove(&info, false)
}
