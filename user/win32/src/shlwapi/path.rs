use super::{MAX_PATH, bytes, strings::fold, wide_path};
use core::ptr;

const BACKSLASH: u16 = b'\\' as u16;
const COLON: u16 = b':' as u16;
const DOT: u16 = b'.' as u16;
const SPACE: u16 = b' ' as u16;
const QUOTE: u16 = b'"' as u16;

// Match suffixes right to left, with bounded space even for repeated stars.
// On Windows 26100 an exhausted name accepts one wildcard, optionally
// followed by a dot and one more wildcard. A star before another token
// retries at each remaining character, excluding the terminator.
fn matches_spec(name: &[u16], pattern: &[u16]) -> bool {
    const STAR: u16 = 42;
    const ANY: u16 = 63;
    let mut row = [false; MAX_PATH];
    row[name.len()] = true;
    for (i, &unit) in pattern.iter().enumerate().rev() {
        let tail = &pattern[i..];
        let mut next = row[name.len()];
        row[name.len()] = matches!(tail, [STAR | ANY] | [STAR | ANY, DOT, STAR | ANY]);
        for j in (0..name.len()).rev() {
            let previous = row[j];
            row[j] = if unit == STAR {
                matches!(tail, [STAR] | [STAR, DOT, STAR])
                    || previous
                    || j + 1 < name.len() && row[j + 1]
            } else {
                next && (unit == ANY || fold(unit) == fold(name[j]))
            };
            next = previous;
        }
    }
    row[0]
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathMatchSpecW(name: *const u16, specs: *const u16) -> i32 {
    let (Some(name), Some(specs)) = (unsafe { wide_path(name) }, unsafe { wide_path(specs) }) else {
        return 0;
    };
    i32::from(specs.is_empty() || specs.split(|&u| u == 59).any(|mut pat| {
        while let [SPACE, rest @ ..] = pat {
            pat = rest;
        }
        matches_spec(name, pat)
    }))
}

fn drive(path: &[u16]) -> bool {
    matches!(path, [65..=90 | 97..=122, COLON, ..])
}

fn unc(path: &[u16]) -> bool {
    path.starts_with(&[BACKSLASH, BACKSLASH])
}

fn root_length(path: &[u16]) -> usize {
    if unc(path) {
        path.iter()
            .enumerate()
            .skip(2)
            .filter(|(_, unit)| **unit == BACKSLASH)
            .nth(1)
            .map_or_else(
                || {
                    if path.len() > 2 && path.last() == Some(&BACKSLASH) {
                        path.len() - 1
                    } else {
                        path.len()
                    }
                },
                |(at, _)| at,
            )
    } else if drive(path) {
        2 + usize::from(path.get(2) == Some(&BACKSLASH))
    } else {
        usize::from(path.first() == Some(&BACKSLASH))
    }
}

fn is_root(path: &[u16]) -> bool {
    match root_length(path) {
        0 => false,
        2 => unc(path) && path.len() == 2,
        root => root == path.len(),
    }
}

fn relative(path: &[u16]) -> bool {
    path.first() != Some(&BACKSLASH) && !drive(path)
}

fn same_text(left: &[u16], right: &[u16]) -> bool {
    left.iter()
        .copied()
        .map(fold)
        .eq(right.iter().copied().map(fold))
}

fn filename<T>(path: &[T]) -> usize
where
    T: Copy + Into<u16>,
{
    fn separator(unit: u16) -> bool {
        matches!(unit, 47 | BACKSLASH | COLON)
    }
    path.windows(2)
        .rposition(|pair| separator(pair[0].into()) && !separator(pair[1].into()))
        .map_or(0, |at| at + 1)
}

fn extension(path: &[u16]) -> usize {
    let tail = path
        .rsplit(|&unit| matches!(unit, BACKSLASH | SPACE))
        .next()
        .unwrap_or(&[]);
    tail.iter()
        .rposition(|&unit| unit == DOT)
        .map_or(path.len(), |at| path.len() - tail.len() + at)
}

/// Copy a full result only after its length is known. The caller supplies a
/// MAX_PATH destination, which may alias an input in the legacy ABI.
unsafe fn output(destination: *mut u16, result: &[u16]) {
    unsafe { copy_text(destination, result.as_ptr(), result.len()) };
}

unsafe fn copy_text(destination: *mut u16, source: *const u16, length: usize) {
    unsafe {
        ptr::copy(source, destination, length);
        destination.add(length).write(0);
    }
}

fn append(buffer: &mut [u16; MAX_PATH], used: &mut usize, text: &[u16]) -> Option<()> {
    let end = *used + text.len();
    if end >= MAX_PATH {
        return None;
    }
    buffer[*used..end].copy_from_slice(text);
    *used = end;
    Some(())
}

fn canonical(path: &[u16], result: &mut [u16; MAX_PATH]) -> Option<usize> {
    let extended = [BACKSLASH, BACKSLASH, b'?' as u16, BACKSLASH];
    let extended_unc = [b'U' as u16, b'N' as u16, b'C' as u16, BACKSLASH];
    let has_prefix = path.starts_with(&extended);
    let mut path = path.strip_prefix(&extended).unwrap_or(path);
    let prefix = if let Some(tail) = path.strip_prefix(&extended_unc).filter(|_| has_prefix) {
        path = tail;
        &[BACKSLASH, BACKSLASH][..]
    } else {
        let length = if unc(path) {
            2
        } else if path.first() == Some(&BACKSLASH) {
            1
        } else if drive(path) && path.get(2) == Some(&BACKSLASH) {
            3
        } else {
            0
        };
        let (prefix, rest) = path.split_at(length);
        path = rest;
        prefix
    };
    let root = prefix.len();
    let mut used = 0;
    append(result, &mut used, prefix)?;
    for mut segment in path.split_inclusive(|&unit| unit == BACKSLASH) {
        let separated = segment.last() == Some(&BACKSLASH);
        let component = if separated {
            &segment[..segment.len() - 1]
        } else {
            segment
        };
        if component == [DOT, DOT] {
            if used > root {
                let end = used - usize::from(result[used - 1] == BACKSLASH);
                used = result[root..end]
                    .iter()
                    .rposition(|&unit| unit == BACKSLASH)
                    .map_or(root, |at| root + at + usize::from(separated));
                if used == 0 && separated {
                    append(result, &mut used, &[BACKSLASH])?;
                }
            }
            continue;
        }
        if !separated {
            segment = &segment[..segment
                .iter()
                .rposition(|&unit| unit != DOT)
                .map_or(0, |at| at + 1)];
            if segment.is_empty() && used > root && result[used - 1] == BACKSLASH {
                used -= 1;
            }
        }
        if component != [DOT] {
            append(result, &mut used, segment)?;
        }
    }
    if used == 0 || (used == 2 && drive(&result[..used])) {
        append(result, &mut used, &[BACKSLASH])?;
    }
    Some(used)
}

fn combine(dir: &[u16], file: &[u16], result: &mut [u16; MAX_PATH]) -> Option<usize> {
    if dir.is_empty() || unc(file) || drive(file) {
        return canonical(file, result);
    }
    if file.is_empty() {
        return canonical(dir, result);
    }
    let mut joined = [0; MAX_PATH];
    let mut used = 0;
    let (parent, name) = if let Some(tail) = file.strip_prefix(&[BACKSLASH]) {
        (&dir[..root_length(dir)], tail)
    } else {
        (dir, file)
    };
    append(&mut joined, &mut used, parent)?;
    if parent.last() != Some(&BACKSLASH) {
        append(&mut joined, &mut used, &[BACKSLASH])?;
    }
    append(&mut joined, &mut used, name)?;
    canonical(&joined[..used], result)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathCanonicalizeW(destination: *mut u16, source: *const u16) -> i32 {
    if destination.is_null() || source.is_null() {
        unsafe { crate::SetLastError(87) };
        return 0;
    }
    let mut result = [0; MAX_PATH];
    let length = unsafe { wide_path(source) }.and_then(|path| canonical(path, &mut result));
    unsafe { output(destination, &result[..length.unwrap_or(0)]) };
    i32::from(length.is_some())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathCombineW(
    destination: *mut u16,
    dir: *const u16,
    file: *const u16,
) -> *mut u16 {
    if destination.is_null() {
        return ptr::null_mut();
    }
    let mut result = [0; MAX_PATH];
    let length = if dir.is_null() && file.is_null() {
        None
    } else {
        let dir = if dir.is_null() {
            Some(&[][..])
        } else {
            unsafe { wide_path(dir) }
        };
        let file = if file.is_null() {
            Some(&[][..])
        } else {
            unsafe { wide_path(file) }
        };
        dir.zip(file)
            .and_then(|(dir, file)| combine(dir, file, &mut result))
    };
    unsafe { output(destination, &result[..length.unwrap_or(0)]) };
    if length.is_some() {
        destination
    } else {
        ptr::null_mut()
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathAppendW(path: *mut u16, more: *const u16) -> i32 {
    if path.is_null() || more.is_null() {
        return 0;
    }
    let more = unsafe { wide_path(more) };
    if more.is_none() || unsafe { wide_path(path) }.is_none_or(|path| path.len() >= MAX_PATH - 1) {
        unsafe { path.write(0) };
        return 0;
    }
    let more = more.unwrap();
    let skip = usize::from(!unc(more) && more.first() == Some(&BACKSLASH));
    i32::from(!unsafe { PathCombineW(path, path, more.as_ptr().add(skip)) }.is_null())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathCommonPrefixW(
    left: *const u16,
    right: *const u16,
    destination: *mut u16,
) -> i32 {
    let paths = unsafe { wide_path(left).zip(wide_path(right)) };
    let source = left;
    let Some((left, right)) = paths.filter(|(left, right)| unc(left) == unc(right)) else {
        if !destination.is_null() {
            unsafe { destination.write(0) };
        }
        return 0;
    };
    let equal = left
        .iter()
        .zip(right)
        .take_while(|(a, b)| fold(**a) == fold(**b))
        .count();
    let mut length = 0;
    for at in 0..=equal {
        let boundary = |path: &[u16]| path.get(at).is_none_or(|&unit| unit == BACKSLASH);
        if boundary(left) && boundary(right) {
            length = at;
        }
    }
    if unc(left) && length <= 2 {
        length = 0;
    } else if length == 2 && drive(left) {
        length = 3;
    } else if length != 0 && left[length - 1] == BACKSLASH && left.get(length) == Some(&BACKSLASH) {
        length += 1;
    }
    if !destination.is_null() {
        unsafe { copy_text(destination, source, length.min(left.len())) };
    }
    length as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathIsSameRootW(left: *const u16, right: *const u16) -> i32 {
    let Some((left, right)) = (unsafe { wide_path(left).zip(wide_path(right)) }) else {
        return 0;
    };
    if drive(left) && drive(right) {
        let rooted = |path: &[u16]| path.get(2).is_none_or(|&unit| unit == BACKSLASH);
        return i32::from(rooted(left) && rooted(right) && same_text(&left[..2], &right[..2]));
    }
    let left = &left[..root_length(left)];
    let right = &right[..root_length(right)];
    i32::from(!left.is_empty() && same_text(left, right))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathIsRootW(path: *const u16) -> i32 {
    i32::from(unsafe { wide_path(path) }.is_some_and(is_root))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathIsUNCW(path: *const u16) -> i32 {
    i32::from(unsafe { wide_path(path) }.is_some_and(unc))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathIsRelativeW(path: *const u16) -> i32 {
    i32::from(unsafe { wide_path(path) }.is_none_or(relative))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathIsFileSpecW(path: *const u16) -> i32 {
    i32::from(
        unsafe { wide_path(path) }
            .is_some_and(|path| !path.iter().any(|&unit| matches!(unit, BACKSLASH | COLON))),
    )
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathIsNetworkPathW(path: *const u16) -> i32 {
    let Some(path) = (unsafe { wide_path(path) }) else {
        return 0;
    };
    if unc(path) {
        return 1;
    }
    if drive(path) {
        let root = [path[0], COLON, BACKSLASH, 0];
        return i32::from(unsafe { crate::GetDriveTypeW(root.as_ptr()) } == 4);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathFileExistsW(path: *const u16) -> i32 {
    i32::from(!path.is_null() && unsafe { crate::GetFileAttributesW(path) } != u32::MAX)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathIsDirectoryW(path: *const u16) -> i32 {
    if path.is_null() {
        return 0;
    }
    let attrs = unsafe { crate::GetFileAttributesW(path) };
    if attrs == u32::MAX {
        0
    } else {
        (attrs & 0x10) as i32
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathFindFileNameA(path: *const u8) -> *mut u8 {
    unsafe { bytes(path, MAX_PATH) }.map_or(ptr::null_mut(), |text| unsafe {
        path.add(filename(text)).cast_mut()
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathFindFileNameW(path: *const u16) -> *mut u16 {
    unsafe { wide_path(path) }.map_or(ptr::null_mut(), |text| unsafe {
        path.add(filename(text)).cast_mut()
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathFindExtensionW(path: *const u16) -> *mut u16 {
    unsafe { wide_path(path) }.map_or(ptr::null_mut(), |text| unsafe {
        path.add(extension(text)).cast_mut()
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathStripPathW(path: *mut u16) {
    if let Some(text) = unsafe { wide_path(path) } {
        let start = filename(text);
        unsafe { copy_text(path, path.add(start), text.len() - start) };
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathStripToRootW(path: *mut u16) -> i32 {
    let Some(text) = (unsafe { wide_path(path) }) else {
        return 0;
    };
    let root = root_length(text);
    unsafe { path.add(root).write(0) };
    i32::from(root != 0)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathRemoveFileSpecW(path: *mut u16) -> i32 {
    let Some(text) = (unsafe { wide_path(path) }) else {
        return 0;
    };
    let minimum = if unc(text) {
        2
    } else if text.first() == Some(&BACKSLASH) {
        1
    } else if drive(text) {
        root_length(text)
    } else {
        0
    };
    let end = text
        .iter()
        .rposition(|&unit| unit == BACKSLASH)
        .unwrap_or(0)
        .max(minimum);
    let changed = end < text.len();
    unsafe { path.add(end).write(0) };
    i32::from(changed)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathRemoveExtensionW(path: *mut u16) {
    if let Some(text) = unsafe { wide_path(path) } {
        unsafe { path.add(extension(text)).write(0) };
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathAddExtensionW(path: *mut u16, suffix: *const u16) -> i32 {
    let Some(text) = (unsafe { wide_path(path) }) else {
        return 0;
    };
    let default = [DOT, 101, 120, 101, 0];
    let source = if suffix.is_null() {
        default.as_ptr()
    } else {
        suffix
    };
    let suffix = unsafe { wide_path(source) };
    let Some(suffix) =
        suffix.filter(|s| text.len() + s.len() < MAX_PATH && extension(text) == text.len())
    else {
        return 0;
    };
    unsafe { copy_text(path.add(text.len()), source, suffix.len()) };
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathAddBackslashW(path: *mut u16) -> *mut u16 {
    let Some(text) = (unsafe { wide_path(path) }) else {
        return ptr::null_mut();
    };
    let mut end = text.len();
    if end != 0 && text[end - 1] != BACKSLASH {
        if end == MAX_PATH - 1 {
            return ptr::null_mut();
        }
        unsafe { output(path.add(end), &[BACKSLASH]) };
        end += 1;
    }
    unsafe { path.add(end) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathRemoveBackslashW(path: *mut u16) -> *mut u16 {
    let Some(text) = (unsafe { wide_path(path) }) else {
        return ptr::null_mut();
    };
    let last = text.len().saturating_sub(1);
    if text.last() == Some(&BACKSLASH) && !is_root(text) {
        unsafe { path.add(last).write(0) };
    }
    unsafe { path.add(last) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathRemoveBlanksW(path: *mut u16) {
    if let Some(text) = unsafe { wide_path(path) } {
        let start = text
            .iter()
            .position(|&unit| unit != SPACE)
            .unwrap_or(text.len());
        let end = text
            .iter()
            .rposition(|&unit| unit != SPACE)
            .map_or(start, |at| at + 1);
        unsafe { copy_text(path, path.add(start), end - start) };
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathUnquoteSpacesW(path: *mut u16) {
    if let Some(text) = unsafe { wide_path(path) }.filter(|text| matches!(text, [QUOTE, .., QUOTE]))
    {
        unsafe { copy_text(path, path.add(1), text.len() - 2) };
    }
}

unsafe fn quote<T: Copy + From<u8>>(path: *mut T, length: usize) {
    unsafe {
        ptr::copy(path, path.add(1), length);
        path.write(T::from(b'"'));
        path.add(length + 1).write(T::from(b'"'));
        path.add(length + 2).write(T::from(0));
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathQuoteSpacesA(path: *mut u8) {
    if let Some(text) = unsafe { bytes(path, MAX_PATH) }
        .filter(|text| text.len() + 2 < MAX_PATH && text.contains(&b' '))
    {
        unsafe { quote(path, text.len()) };
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathQuoteSpacesW(path: *mut u16) {
    if let Some(text) =
        unsafe { wide_path(path) }.filter(|text| text.len() + 2 < MAX_PATH && text.contains(&SPACE))
    {
        unsafe { quote(path, text.len()) };
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathCombineA(
    dest: *mut u8,
    dir: *const u8,
    file: *const u8,
) -> *mut u8 {
    if dest.is_null() {
        return ptr::null_mut();
    }
    let widen = |p: *const u8, buffer: &mut [u16; MAX_PATH]| {
        if p.is_null() {
            return Some(0);
        }
        let input = unsafe { bytes(p, MAX_PATH) }?;
        for (slot, &byte) in buffer.iter_mut().zip(input) {
            *slot = byte.into()
        }
        Some(input.len())
    };
    let mut left = [0; MAX_PATH];
    let mut right = [0; MAX_PATH];
    let mut result = [0; MAX_PATH];
    let length = if dir.is_null() && file.is_null() {
        None
    } else {
        widen(dir, &mut left)
            .zip(widen(file, &mut right))
            .and_then(|(a, b)| combine(&left[..a], &right[..b], &mut result))
    };
    result[length.unwrap_or(0)] = 0;
    for (i, &unit) in result[..=length.unwrap_or(0)].iter().enumerate() {
        unsafe { dest.add(i).write(unit as u8) }
    }
    if length.is_some() {
        dest
    } else {
        ptr::null_mut()
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathStripPathA(path: *mut u8) {
    if let Some(text) = unsafe { bytes(path, MAX_PATH) } {
        let start = filename(text);
        unsafe { ptr::copy(path.add(start), path, text.len() + 1 - start) }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PathCchCanonicalize(
    out: *mut u16,
    count: usize,
    input: *const u16,
) -> i32 {
    if out.is_null() || input.is_null() || count == 0 || count > 32768 {
        return 0x80070057u32 as i32;
    }
    let mut result = [0; MAX_PATH];
    let length = unsafe { wide_path(input) }.and_then(|path| canonical(path, &mut result));
    match length {
        Some(n) if n < count => {
            unsafe { output(out, &result[..n]) };
            0
        }
        other => {
            unsafe { out.write(0) };
            if other.is_some() {
                0x8007007au32 as i32
            } else {
                0x800700ceu32 as i32
            }
        }
    }
}
