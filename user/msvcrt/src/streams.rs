//! AMD64 MSVCRT FILE prefix. Handle ownership, text translation and pending
//! bytes live separately. Only the original three standard descriptors are
//! borrowed from the process. Files opened here are owned until close/detach.
use crate::{
    args::wide,
    paths::os_error,
    stdlib::{errno, free, malloc},
};
use core::ptr;
use deados_bindings::*;
const SLOTS: usize = 64;
const EOF: i32 = 16;
const ERROR: i32 = 32;
const UNBUFFERED: i32 = 4;
const DEFAULT_READ_SIZE: usize = 8192;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct File {
    ptr: *mut u8,
    count: i32,
    base: *mut u8,
    flags: i32,
    fd: i32,
    charbuf: i32,
    bufsiz: i32,
    tmp: *mut u8,
}
const _: () = assert!(
    size_of::<File>() == 48
        && core::mem::offset_of!(File, flags) == 24
        && core::mem::offset_of!(File, fd) == 28
        && core::mem::offset_of!(File, tmp) == 40
);
#[derive(Clone, Copy)]
struct State {
    handle: Handle,
    owned: bool,
    access: u8,
    text: bool,
    append: bool,
    pushed: Option<u8>,
    look: Option<u8>,
    text_eof: bool,
    buffer_owned: bool,
    disk: bool,
    readonly: bool,
    // FILE.ptr advances through these raw bytes. Only binary streams can
    // expose unread bytes via FILE.count without bypassing text translation.
    filled: usize,
    window_end: Option<i64>,
    pending: usize,
    line: bool,
}
const EMPTY: State = State {
    handle: ptr::null_mut(),
    owned: false,
    access: 0,
    text: true,
    append: false,
    pushed: None,
    look: None,
    text_eof: false,
    buffer_owned: false,
    disk: false,
    readonly: false,
    filled: 0,
    window_end: None,
    pending: 0,
    line: false,
};
const CLOSED: File = unsafe { core::mem::zeroed() };
static mut FILES: [File; SLOTS] = [CLOSED; SLOTS];
static mut STATES: [State; SLOTS] = [EMPTY; SLOTS];
#[unsafe(no_mangle)]
pub extern "C" fn __iob_func() -> *mut File {
    (&raw mut FILES).cast()
}
fn file(i: usize) -> *mut File {
    __iob_func().wrapping_add(i)
}
fn state(i: usize) -> *mut State {
    (&raw mut STATES).cast::<State>().wrapping_add(i)
}
fn index(p: *const File) -> Option<usize> {
    let offset = p.addr().checked_sub(file(0).addr())?;
    let i = offset / size_of::<File>();
    (i < SLOTS && p == file(i) && unsafe { (*state(i)).access != 0 }).then_some(i)
}
fn invalid() -> i32 {
    errno(9);
    -1
}
unsafe fn install(i: usize, s: State) -> *mut File {
    let flags = match s.access {
        3 => 128,
        n => n as i32,
    };
    unsafe {
        state(i).write(s);
        file(i).write(File {
            flags,
            fd: i as i32,
            ..CLOSED
        })
    }
    file(i)
}
pub(super) unsafe fn attach() {
    for i in 0..3 {
        unsafe {
            install(
                i,
                State {
                    handle: GetStdHandle((-10 - i as i32) as u32),
                    access: if i == 0 { 1 } else { 2 },
                    ..EMPTY
                },
            );
        }
    }
}
pub(super) unsafe fn detach() {
    for i in 0..SLOTS {
        unsafe {
            if (*state(i)).access != 0 {
                fclose(file(i));
            }
        }
    }
}
fn mode(s: &[u16]) -> Option<(u8, bool, bool, u32)> {
    let (first, rest) = s.split_first()?;
    let (mut access, append, mut disposition) = match *first {
        114 => (1, false, 3),
        119 => (2, false, 2),
        97 => (2, true, 4),
        _ => return None,
    };
    let mut text = unsafe { crate::_fmode } & 0x8000 == 0;
    for &ch in rest {
        match ch {
            43 => access = 3,
            98 => text = false,
            116 => text = true,
            120 if disposition == 2 => disposition = 1,
            32 => {}
            _ => return None,
        }
    }
    Some((access, text, append, disposition))
}
/// No writer can change a file on a volume that reports
/// FILE_READ_ONLY_VOLUME, so its read window may survive seeks.
unsafe fn read_only_volume(path: *const u16) -> bool {
    let mut full = [0u16; 264];
    let n = unsafe { GetFullPathNameW(path, full.len() as u32, full.as_mut_ptr(), ptr::null_mut()) }
        as usize;
    if n < 3 || n >= full.len() || full[1] != b':' as u16 || full[2] != b'\\' as u16 {
        return false;
    }
    let root = [full[0], full[1], full[2], 0];
    let mut flags = 0;
    unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut flags,
            ptr::null_mut(),
            0,
        ) != 0
            && flags & 0x80000 != 0
    }
}
unsafe fn open(path: *const u16, m: *const u16, slot: Option<usize>) -> *mut File {
    let bad = |e| {
        errno(e);
        ptr::null_mut()
    };
    let Some((access, text, append, disposition)) =
        (unsafe { crate::text::units(m, 32) }).and_then(mode)
    else {
        return bad(22);
    };
    if path.is_null() {
        return bad(22);
    }
    let Some(i) = slot.or_else(|| (0..SLOTS).find(|&i| unsafe { (*state(i)).access == 0 })) else {
        return bad(24);
    };
    let rights =
        if access & 1 != 0 { 0x80000000 } else { 0 } | if access & 2 != 0 { 0x40000000 } else { 0 };
    unsafe {
        let h = CreateFileW(
            path,
            rights,
            3,
            ptr::null(),
            disposition,
            128,
            ptr::null_mut(),
        );
        if h as isize == -1 {
            os_error();
            return ptr::null_mut();
        }
        if append && SetFilePointerEx(h, 0, ptr::null_mut(), 2) == 0 {
            os_error();
            CloseHandle(h);
            return ptr::null_mut();
        }
        let disk = GetFileType(h) == 1;
        let mut info = ByHandleFileInformation::default();
        let readonly = disk
            && access == 1
            && GetFileInformationByHandle(h, &mut info) != 0
            && (info.attributes & 1 != 0 || read_only_volume(path));
        install(
            i,
            State {
                handle: h,
                owned: true,
                disk,
                readonly,
                access,
                text,
                append,
                ..EMPTY
            },
        )
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fopen(path: *const u8, m: *const u8) -> *mut File {
    unsafe {
        match wide(path).and_then(|p| Ok((p, wide(m)?))) {
            Ok((p, m)) => open(p.as_ptr(), m.as_ptr(), None),
            Err(e) => {
                errno(e);
                ptr::null_mut()
            }
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wfopen(path: *const u16, m: *const u16) -> *mut File {
    unsafe { open(path, m, None) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wfreopen(path: *const u16, m: *const u16, p: *mut File) -> *mut File {
    let Some(i) = index(p) else {
        invalid();
        return ptr::null_mut();
    };
    unsafe {
        if fclose(p) != 0 {
            return ptr::null_mut();
        }
        open(path, m, Some(i))
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fdopen(fd: i32, m: *const u8) -> *mut File {
    let Some(i) = slot(fd) else {
        return ptr::null_mut();
    };
    unsafe {
        let Some((access, text, append, _)) = wide(m).ok().and_then(|v| mode(&v[..v.len() - 1]))
        else {
            errno(22);
            return ptr::null_mut();
        };
        let s = &mut *state(i);
        if access & !s.access != 0 || s.pending != 0 {
            errno(22);
            return ptr::null_mut();
        }
        if sync_input(s, &mut *file(i)) != 0 {
            return ptr::null_mut();
        }
        s.text = text;
        s.append = append;
        file(i)
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fileno(p: *mut File) -> i32 {
    index(p).map_or_else(invalid, |i| i as i32)
}
fn slot(fd: i32) -> Option<usize> {
    let i = fd as usize;
    if i >= SLOTS || unsafe { (*state(i)).access == 0 } {
        invalid();
        return None;
    }
    Some(i)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _filelengthi64(fd: i32) -> i64 {
    let Some(i) = slot(fd) else { return -1 };
    let mut length = 0;
    if unsafe { GetFileSizeEx((*state(i)).handle, &mut length) } == 0 {
        os_error();
        return -1;
    }
    length
}
unsafe fn raw_read(h: Handle, p: *mut u8, n: u32) -> i32 {
    let mut got = 0;
    if unsafe { ReadFile(h, p.cast(), n, &mut got, ptr::null_mut()) } == 0 {
        return os_error();
    }
    got as i32
}

impl State {
    fn unread(&self, p: &File) -> usize {
        self.filled
            .saturating_sub((p.ptr as usize).wrapping_sub(p.base as usize))
    }

    fn ahead(&self, p: &File) -> i64 {
        self.unread(p) as i64 + i64::from(self.look.is_some()) + i64::from(self.pushed.is_some())
    }

    fn clear_input(&mut self, p: &mut File) {
        self.filled = 0;
        self.window_end = None;
        self.look = None;
        self.pushed = None;
        self.text_eof = false;
        p.count = 0;
        p.ptr = p.base;
    }
}

// Before repurposing the buffer, return the native handle to the logical
// stream position. A failed seek must leave the unread bytes available.
unsafe fn sync_input(s: &mut State, p: &mut File) -> i32 {
    let ahead = s.ahead(p);
    if ahead != 0 && unsafe { SetFilePointerEx(s.handle, -ahead, ptr::null_mut(), 1) } == 0 {
        return os_error();
    }
    s.clear_input(p);
    0
}

// Each call consumes at most one window. Large binary reads can go straight
// to the caller once any remaining bytes from the previous fill are used.
unsafe fn read_chunk(s: &mut State, stream: *mut File, dst: *mut u8, n: u32) -> i32 {
    unsafe {
        let Some(p) = stream.as_mut() else {
            // Descriptor I/O does not initiate stream read-ahead.
            s.window_end = None;
            return raw_read(s.handle, dst, n);
        };
        if !s.disk || p.flags & UNBUFFERED != 0 {
            return raw_read(s.handle, dst, n);
        }
        let mut left = s.unread(p);
        if left == 0 {
            s.window_end = None;
            s.filled = 0;
            let capacity = if p.base.is_null() {
                DEFAULT_READ_SIZE
            } else {
                p.bufsiz as usize
            };
            if n as usize >= capacity {
                return raw_read(s.handle, dst, n);
            }
            if p.base.is_null() {
                let base = malloc(capacity).cast::<u8>();
                if base.is_null() {
                    return raw_read(s.handle, dst, n);
                }
                p.base = base;
                p.bufsiz = capacity as i32;
                p.flags |= 8;
                s.buffer_owned = true;
            }
            p.ptr = p.base;
            let got = raw_read(s.handle, p.base, capacity as u32);
            if got <= 0 {
                return got;
            }
            left = got as usize;
            s.filled = left;
            // Reuse a window across seeks only for read-only disk files.
            // On mutable files a seek must see changes by other writers.
            if s.readonly {
                let mut end = 0;
                if SetFilePointerEx(s.handle, 0, &mut end, 1) != 0 {
                    s.window_end = Some(end);
                }
            }
        }
        let take = left.min(n as usize);
        ptr::copy_nonoverlapping(p.ptr, dst, take);
        p.ptr = p.ptr.add(take);
        p.count = if s.text { 0 } else { (left - take) as i32 };
        take as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _read(fd: i32, dst: *mut u8, n: u32) -> i32 {
    let Some(i) = slot(fd) else { return -1 };
    if n == 0 {
        return 0;
    }
    if n > i32::MAX as u32 || dst.is_null() {
        errno(22);
        return -1;
    }
    unsafe { read(i, ptr::null_mut(), dst, n) }
}

unsafe fn read(i: usize, stream: *mut File, dst: *mut u8, n: u32) -> i32 {
    unsafe {
        let s = &mut *state(i);
        if s.access & 1 == 0 {
            return invalid();
        }
        if !s.text {
            return read_chunk(s, stream, dst, n);
        }
        let mut done = 0;
        while done < n && !s.text_eof {
            let mut c = 0;
            if let Some(b) = s.look.take() {
                c = b
            } else {
                let got = read_chunk(s, stream, &mut c, 1);
                if got <= 0 {
                    return if done == 0 { got } else { done as i32 };
                }
            }
            if c == 26 {
                s.text_eof = true;
                break;
            }
            if c == 13 {
                let mut next = 0;
                match read_chunk(s, stream, &mut next, 1) {
                    1 if next == 10 => c = 10,
                    1 => s.look = Some(next),
                    -1 if done == 0 => return -1,
                    _ => {}
                }
            }
            dst.add(done as usize).write(c);
            done += 1;
            if c == 10 && !s.owned {
                break;
            }
        }
        done as i32
    }
}
unsafe fn raw_write(h: Handle, p: *const u8, n: u32) -> i32 {
    let mut written = 0;
    if unsafe { WriteFile(h, p.cast(), n, &mut written, ptr::null_mut()) } == 0 {
        return os_error();
    }
    if n > 0 && written == 0 {
        errno(28);
        return -1;
    }
    written as i32
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _write(fd: i32, src: *const u8, n: u32) -> i32 {
    let Some(i) = slot(fd) else { return -1 };
    if n == 0 {
        return 0;
    }
    if n > i32::MAX as u32 || src.is_null() {
        errno(22);
        return -1;
    }
    unsafe {
        let s = *state(i);
        if s.access & 2 == 0 {
            return invalid();
        }
        if s.append && SetFilePointerEx(s.handle, 0, ptr::null_mut(), 2) == 0 {
            return os_error();
        }
        if !s.text {
            return raw_write(s.handle, src, n);
        }
        let mut done = 0;
        let input = core::slice::from_raw_parts(src, n as usize);
        while done < input.len() {
            let part = &input[done..];
            let len = part.iter().position(|&b| b == 10).unwrap_or(part.len());
            let count = if len == 0 {
                if raw_write(s.handle, b"\r\n".as_ptr(), 2) == 2 {
                    1
                } else {
                    -1
                }
            } else {
                raw_write(s.handle, part.as_ptr(), len as u32)
            };
            if count < 0 {
                return if done == 0 { -1 } else { done as i32 };
            }
            done += count as usize;
        }
        done as i32
    }
}
unsafe fn flush(i: usize) -> i32 {
    unsafe {
        let s = state(i);
        let p = file(i);
        while (*s).pending != 0 {
            let n = _write(i as i32, (*p).base, (*s).pending as u32);
            if n <= 0 {
                (*p).flags |= ERROR;
                return -1;
            }
            (*s).pending -= n as usize;
            ptr::copy((*p).base.add(n as usize), (*p).base, (*s).pending);
            (*p).ptr = (*p).base.add((*s).pending);
        }
        0
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fflush(p: *mut File) -> i32 {
    if p.is_null() {
        let mut result = 0;
        for i in 0..SLOTS {
            if unsafe { flush(i) } != 0 {
                result = -1
            }
        }
        return result;
    }
    let Some(i) = index(p) else { return invalid() };
    unsafe { flush(i) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fclose(p: *mut File) -> i32 {
    let Some(i) = index(p) else { return invalid() };
    unsafe {
        let mut result = flush(i);
        let s = state(i).replace(EMPTY);
        if s.owned && CloseHandle(s.handle) == 0 {
            result = os_error()
        }
        if s.buffer_owned {
            free((*p).base.cast())
        }
        p.write(CLOSED);
        result
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setvbuf(p: *mut File, buf: *mut u8, mode: i32, size: usize) -> i32 {
    let Some(i) = index(p) else { return invalid() };
    if !matches!(mode, 0 | 4 | 64) || (mode != 4 && !(2..=i32::MAX as usize).contains(&size)) {
        errno(22);
        return -1;
    }
    unsafe {
        if flush(i) != 0 {
            return -1;
        }
        let owned = mode != 4 && buf.is_null();
        let base = if mode == 4 {
            ptr::null_mut()
        } else if owned {
            malloc(size).cast()
        } else {
            buf
        };
        if mode != 4 && base.is_null() {
            return -1;
        }
        let s = &mut *state(i);
        if sync_input(s, &mut *p) != 0 {
            if owned {
                free(base.cast());
            }
            return -1;
        }
        if s.buffer_owned {
            free((*p).base.cast())
        }
        s.buffer_owned = owned;
        s.line = mode == 64;
        (*p).flags = ((*p).flags & !0x10c)
            | if mode == 4 {
                4
            } else if owned {
                8
            } else {
                0x100
            };
        (*p).base = base;
        (*p).ptr = base;
        (*p).bufsiz = if mode == 4 { 0 } else { size as i32 };
        0
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ferror(p: *mut File) -> i32 {
    if index(p).is_none() {
        return invalid();
    }
    unsafe { (*p).flags & ERROR }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn feof(p: *mut File) -> i32 {
    if index(p).is_none() {
        return invalid();
    }
    unsafe { (*p).flags & EOF }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fwrite(src: *const u8, size: usize, n: usize, p: *mut File) -> usize {
    if size == 0 || n == 0 {
        return 0;
    }
    let Some(i) = index(p) else {
        invalid();
        return 0;
    };
    let Some(len) = size
        .checked_mul(n)
        .filter(|&v| v <= isize::MAX as usize && !src.is_null())
    else {
        errno(22);
        return 0;
    };
    unsafe {
        let s = state(i);
        if (*s).access & 2 == 0 {
            (*p).flags |= ERROR;
            invalid();
            return 0;
        }
        if (*s).pending == 0 && sync_input(&mut *s, &mut *p) != 0 {
            (*p).flags |= ERROR;
            return 0;
        }
        // Like msvcrt's _getbuf, a disk stream gets its buffer on first use.
        if (*p).base.is_null() && (*s).disk && (*p).flags & UNBUFFERED == 0 {
            let base = malloc(DEFAULT_READ_SIZE).cast::<u8>();
            if !base.is_null() {
                (*p).base = base;
                (*p).ptr = base;
                (*p).bufsiz = DEFAULT_READ_SIZE as i32;
                (*p).flags |= 8;
                (*s).buffer_owned = true;
            }
        }
        let mut done = 0;
        while done < len {
            let data = src.add(done);
            let cap = (*p).bufsiz as usize;
            let rest = len - done;
            if cap == 0 || ((*s).pending == 0 && rest >= cap && !(*s).line) {
                // An empty buffer passes whole multiples of its size straight
                // to the file, as msvcrt does.
                let direct = if cap == 0 { rest } else { rest - rest % cap };
                let wrote = _write(i as i32, data, direct.min(i32::MAX as usize) as u32);
                if wrote <= 0 {
                    (*p).flags |= ERROR;
                    break;
                }
                done += wrote as usize;
            } else {
                let take = (cap - (*s).pending).min(len - done);
                ptr::copy_nonoverlapping(data, (*p).ptr, take);
                (*s).pending += take;
                (*p).ptr = (*p).ptr.add(take);
                done += take;
                if ((*s).pending == cap
                    || ((*s).line && core::slice::from_raw_parts(data, take).contains(&10)))
                    && flush(i) != 0
                {
                    break;
                }
            }
        }
        done / size
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fread(dst: *mut u8, size: usize, n: usize, p: *mut File) -> usize {
    if size == 0 || n == 0 {
        return 0;
    }
    let Some(i) = index(p) else {
        invalid();
        return 0;
    };
    let Some(len) = size
        .checked_mul(n)
        .filter(|&v| v <= isize::MAX as usize && !dst.is_null())
    else {
        errno(22);
        return 0;
    };
    unsafe {
        if flush(i) != 0 {
            return 0;
        }
        let mut done = 0;
        if let Some(c) = (*state(i)).pushed.take() {
            *dst = c;
            done = 1
        }
        while done < len {
            let got = read(
                i,
                p,
                dst.add(done),
                (len - done).min(i32::MAX as usize) as u32,
            );
            if got <= 0 {
                (*p).flags |= if got == 0 { EOF } else { ERROR };
                break;
            }
            done += got as usize;
        }
        done / size
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getc(p: *mut File) -> i32 {
    let mut b = 0;
    if unsafe { fread(&mut b, 1, 1, p) } == 1 {
        b as i32
    } else {
        -1
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ungetc(c: i32, p: *mut File) -> i32 {
    let Some(i) = index(p) else { return invalid() };
    unsafe {
        let s = &mut *state(i);
        if c == -1 || s.pushed.is_some() || s.access & 1 == 0 {
            return -1;
        }
        s.pushed = Some(c as u8);
        (*p).flags &= !EOF;
        c as u8 as i32
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgets(dst: *mut u8, n: i32, p: *mut File) -> *mut u8 {
    if n <= 0 || dst.is_null() {
        return ptr::null_mut();
    }
    unsafe {
        let mut i = 0;
        while i < (n - 1) as usize {
            let c = getc(p);
            if c < 0 {
                if i == 0 || ferror(p) != 0 {
                    return ptr::null_mut();
                }
                break;
            }
            *dst.add(i) = c as u8;
            i += 1;
            if c == 10 {
                break;
            }
        }
        *dst.add(i) = 0;
        dst
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputc(c: i32, p: *mut File) -> i32 {
    let b = c as u8;
    if unsafe { fwrite(&b, 1, 1, p) } == 1 {
        b as i32
    } else {
        -1
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputs(s: *const u8, p: *mut File) -> i32 {
    unsafe {
        let n = crate::strlen(s.cast());
        if fwrite(s, 1, n, p) == n { 0 } else { -1 }
    }
}
unsafe fn seek(p: *mut File, offset: i64, origin: u32) -> i32 {
    let Some(i) = index(p) else { return invalid() };
    if origin > 2 {
        errno(22);
        return -1;
    }
    unsafe {
        if flush(i) != 0 {
            return -1;
        }
        let s = &mut *state(i);
        let skipped = s.ahead(&*p);
        let Some(at) = offset.checked_sub(if origin == 1 { skipped } else { 0 }) else {
            errno(22);
            return -1;
        };
        if let Some(end) = s.window_end {
            let start = end - s.filled as i64;
            let target = match origin {
                0 => Some(at),
                1 => end.checked_add(at),
                _ => None,
            };
            if let Some(target) = target.filter(|v| (start..=end).contains(v)) {
                (*p).ptr = (*p).base.add((target - start) as usize);
                (*p).count = if s.text { 0 } else { (end - target) as i32 };
                (*p).flags &= !EOF;
                s.pushed = None;
                s.look = None;
                s.text_eof = false;
                return 0;
            }
        }
        if SetFilePointerEx(s.handle, at, ptr::null_mut(), origin) == 0 {
            return os_error();
        }
        (*p).flags &= !EOF;
        s.clear_input(&mut *p);
        0
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fseek(p: *mut File, offset: i32, origin: i32) -> i32 {
    unsafe { seek(p, offset as i64, origin as u32) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsetpos(p: *mut File, pos: *const i64) -> i32 {
    if pos.is_null() {
        errno(22);
        return -1;
    }
    unsafe { seek(p, *pos, 0) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgetpos(p: *mut File, pos: *mut i64) -> i32 {
    let Some(i) = index(p) else { return invalid() };
    if pos.is_null() {
        errno(22);
        return -1;
    }
    unsafe {
        if flush(i) != 0 {
            return -1;
        }
        let s = *state(i);
        let mut at = s.window_end.unwrap_or(0);
        if s.window_end.is_none() && SetFilePointerEx(s.handle, 0, &mut at, 1) == 0 {
            return os_error();
        }
        *pos = at - s.ahead(&*p);
        0
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ftell(p: *mut File) -> i32 {
    let mut pos = 0;
    if unsafe { fgetpos(p, &mut pos) } != 0 {
        return -1;
    }
    i32::try_from(pos).unwrap_or_else(|_| {
        errno(34);
        -1
    })
}

pub(super) unsafe fn binary(p: *mut File) -> bool {
    index(p).is_some_and(|i| unsafe { !(*state(i)).text })
}
