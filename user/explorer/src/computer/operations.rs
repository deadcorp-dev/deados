//! Plan the entire copy before creating anything. A tree of new folders
//! must never become part of the source enumeration.
use super::*;

pub(super) fn parent(path: &str) -> Option<String> {
    let path = path.trim_end_matches('\\');
    let i = path.rfind('\\')?;
    path.get(..i.max(3)).map(String::from)
}

pub(super) fn joined(dir: &str, leaf: &str) -> String {
    format!("{}\\{}", dir.trim_end_matches('\\'), leaf)
}

pub(super) fn resolved(path: &str) -> Result<String, u32> {
    let mut full = [0; 512];
    let mut long = [0; 512];
    unsafe {
        let n = GetFullPathNameW(
            wide(path).as_ptr(),
            full.len() as u32,
            full.as_mut_ptr(),
            null_mut(),
        );
        if n == 0 {
            return Err(GetLastError());
        }
        if n as usize >= full.len() {
            return Err(206);
        }
        let n = GetLongPathNameW(full.as_ptr(), long.as_mut_ptr(), long.len() as u32);
        if n == 0 {
            return Err(GetLastError());
        }
        if n as usize >= long.len() {
            return Err(206);
        }
    }
    Ok(string(&long))
}

fn canonical(path: &str) -> Result<String, u32> {
    Ok(resolved(path)?.trim_end_matches('\\').to_uppercase())
}

pub(super) fn check_source(row: &Row) -> Result<(), u32> {
    let attributes = unsafe { GetFileAttributesW(wide(&row.path).as_ptr()) };
    if attributes == u32::MAX {
        return Err(unsafe { GetLastError() });
    }
    if (attributes & 16 != 0) != row.directory || attributes & 0x400 != 0 {
        return Err(50);
    }
    Ok(())
}

pub(super) enum Step {
    Create(String),
    Copy(String, String, u64),
    Move(String, String),
    Delete(String, bool),
    Recycle(Row),
    Restore(Row),
    Purge(Row),
}

impl Step {
    pub(super) fn target(&self) -> Option<&str> {
        match self {
            Self::Create(path) | Self::Copy(_, path, _) | Self::Move(_, path) => Some(path),
            Self::Delete(..) | Self::Recycle(_) | Self::Restore(_) | Self::Purge(_) => None,
        }
    }

    pub(super) fn run(&self, job: &progress::Job) -> Result<(), u32> {
        unsafe {
            let ok = match self {
                Self::Create(path) => CreateDirectoryW(wide(path).as_ptr(), null()),
                Self::Copy(from, to, _) => return job.copy(from, to),
                Self::Move(from, to) => MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), 0),
                Self::Recycle(row) => return recycle::put(row),
                Self::Restore(row) => return recycle::finish(row, true),
                Self::Purge(row) => return recycle::finish(row, false),
                Self::Delete(path, true) => RemoveDirectoryW(wide(path).as_ptr()),
                Self::Delete(path, false) => DeleteFileW(wide(path).as_ptr()),
            };
            if ok == 0 { Err(GetLastError()) } else { Ok(()) }
        }
    }
}

pub(super) fn deletion(items: &[Row]) -> Result<Vec<Step>, u32> {
    items
        .iter()
        .map(|r| {
            check_source(r)?;
            if r.directory && !contents(&r.path)?.is_empty() {
                return Err(145);
            }
            Ok(Step::Delete(r.path.clone(), r.directory))
        })
        .collect()
}

// Compare complete components after resolving dot segments and short names.
// A sibling with the same prefix is a valid destination.
pub(super) fn inside_source(dir: &str, items: &[Row]) -> Result<bool, u32> {
    if !items.iter().any(|r| r.directory) {
        return Ok(false);
    }
    let destination = canonical(dir)?;
    for item in items.iter().filter(|r| r.directory) {
        let source = canonical(&item.path)?;
        if destination
            .strip_prefix(&source)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

// The paths come from one listing. Check every top-level conflict first,
// then expand the tree iteratively to keep stack use independent of depth.
// Creation and file copy are exclusive even if the directory changes later.
pub(super) fn paste(dir: &str, items: &[Row], cut: bool) -> Result<Vec<Step>, u32> {
    let mut steps = Vec::new();
    let mut pending = Vec::new();
    for row in items {
        check_source(row)?;
        if cut
            && !row
                .path
                .get(..2)
                .zip(dir.get(..2))
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
        {
            return Err(17);
        }
        let target = joined(dir, &row.name);
        if unsafe { GetFileAttributesW(wide(&target).as_ptr()) } != u32::MAX {
            return Err(80);
        }
        let error = unsafe { GetLastError() };
        if !matches!(error, 2 | 3) {
            return Err(error);
        }
        if cut {
            steps.push(Step::Move(row.path.clone(), target));
        } else if row.directory {
            pending.push((row.path.clone(), target.clone()));
            steps.push(Step::Create(target));
        } else {
            steps.push(Step::Copy(row.path.clone(), target, row.bytes));
        }
    }
    while let Some((source, parent)) = pending.pop() {
        for child in contents(&source)? {
            let target = joined(&parent, &child.name);
            if target.encode_utf16().count() >= 512 {
                return Err(206);
            }
            if child.directory {
                check_source(&child)?;
                pending.push((child.path, target.clone()));
                steps.push(Step::Create(target));
            } else {
                steps.push(Step::Copy(child.path, target, child.bytes));
            }
        }
    }
    Ok(steps)
}
