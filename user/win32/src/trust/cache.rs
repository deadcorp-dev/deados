//! Optional offline cache for WINTRUST_ACTION_GENERIC_VERIFY_V2.
//! Only the Windows build host makes trust decisions. This image contains
//! no positive result unless Windows verified the exact same file bytes.
use crate::digest::{Digest, SHA256};
use core::{ffi::c_void, mem::offset_of, ptr};
const ACTION: [u8; 16] = [
    0x6b, 0xc5, 0xaa, 0, 0x44, 0xcd, 0xd0, 0x11, 0x8c, 0xc2, 0, 0xc0, 0x4f, 0xc2, 0x95, 0xee,
];
const UNAVAILABLE: u32 = 0x800b0001;
const CACHE: &[u8] = include_bytes!(env!("DEADOS_WVT_CACHE"));
#[repr(C)]
struct File {
    size: u32,
    path: *const u16,
    handle: usize,
    subject: usize,
}
#[repr(C)]
struct Data {
    size: u32,
    policy: usize,
    sip: usize,
    ui: u32,
    revocation: u32,
    choice: u32,
    file: *const File,
    state: u32,
    handle: usize,
    url: usize,
    flags: u32,
    context: u32,
}
const _: () = {
    let wide = size_of::<usize>() == 8;
    assert!(size_of::<File>() == if wide { 32 } else { 16 });
    assert!(offset_of!(File, path) == size_of::<usize>());
    assert!(size_of::<Data>() == if wide { 80 } else { 48 });
    assert!(offset_of!(Data, file) == if wide { 40 } else { 24 });
    assert!(offset_of!(Data, flags) == if wide { 72 } else { 40 });
};
fn fresh(rec: &[u8], len: u64, now: u64) -> bool {
    let checked = u64::from_le_bytes(rec[..8].try_into().unwrap());
    let size = u64::from_le_bytes(rec[8..16].try_into().unwrap());
    size == len
        && now
            .checked_sub(checked)
            .is_some_and(|age| age < 3600 * 10_000_000)
}
fn now() -> u64 {
    let mut ft = crate::FileTime { low: 0, high: 0 };
    unsafe { crate::GetSystemTimeAsFileTime(&mut ft) };
    u64::from(ft.high) << 32 | u64::from(ft.low)
}
unsafe fn verify(path: *const u16, suffix: &[u8; 4]) -> Result<(), u32> {
    let entries = CACHE.strip_prefix(b"WVTFILE1").ok_or(UNAVAILABLE)?;
    if entries.len() % 52 != 0 {
        return Err(UNAVAILABLE);
    }
    let file = unsafe { crate::CreateFileW(path, 0x80000000, 1, ptr::null(), 3, 0, 0) };
    if file == usize::MAX {
        return Err(UNAVAILABLE);
    }
    let result = (|| unsafe {
        let mut len = 0;
        if crate::GetFileSizeEx(file, &mut len) == 0 || len <= 0 {
            return Err(UNAVAILABLE);
        }
        let start = now();
        if !entries
            .chunks_exact(52)
            .any(|rec| rec[16..20] == *suffix && fresh(rec, len as u64, start))
        {
            return Err(UNAVAILABLE);
        }
        let mut digest = Digest::new(SHA256);
        let mut buf = alloc::vec::Vec::new();
        buf.try_reserve_exact(65536).map_err(|_| UNAVAILABLE)?;
        buf.resize(65536, 0u8);
        let mut remaining = usize::try_from(len).map_err(|_| UNAVAILABLE)?;
        while remaining != 0 {
            let size = remaining.min(buf.len());
            let mut count = 0;
            if crate::ReadFile(
                file,
                buf.as_mut_ptr().cast(),
                size as u32,
                &mut count,
                ptr::null_mut(),
            ) == 0
                || count == 0
                || count as usize > size
            {
                return Err(UNAVAILABLE);
            }
            digest.update(&buf[..count as usize]);
            remaining -= count as usize;
        }
        let mut end = 0;
        if crate::GetFileSizeEx(file, &mut end) == 0 || end != len {
            return Err(UNAVAILABLE);
        }
        let hash = digest.finish();
        let finish = now();
        if entries.chunks_exact(52).any(|rec| {
            rec[16..20] == *suffix && fresh(rec, len as u64, finish) && rec[20..] == hash
        }) {
            Ok(())
        } else {
            Err(UNAVAILABLE)
        }
    })();
    unsafe { crate::CloseHandle(file) };
    result
}
pub(super) unsafe fn check(action: *const c_void, data: *const c_void) -> Result<(), u32> {
    if action.is_null() || data.is_null() || unsafe { action.cast::<[u8; 16]>().read() } != ACTION {
        return Err(UNAVAILABLE);
    }
    let size = unsafe { data.cast::<u32>().read() } as usize;
    if size != size_of::<Data>()
        && !(size == size_of::<Data>() + size_of::<usize>()
            && unsafe {
                data.cast::<u8>()
                    .add(size_of::<Data>())
                    .cast::<usize>()
                    .read()
            } == 0)
    {
        return Err(UNAVAILABLE);
    }
    let d = unsafe { &*data.cast::<Data>() };
    if d.ui != 2
        || d.choice != 1
        || d.state != 0
        || d.revocation != 0
        || d.flags != 0
        || d.context != 0
        || d.policy != 0
        || d.sip != 0
        || d.handle != 0
        || d.url != 0
        || d.file.is_null()
    {
        return Err(UNAVAILABLE);
    }
    if unsafe { (*d.file).size } as usize != size_of::<File>() {
        return Err(UNAVAILABLE);
    }
    let f = unsafe { &*d.file };
    if f.path.is_null() || f.handle != 0 || f.subject != 0 {
        return Err(UNAVAILABLE);
    }
    let name = unsafe { crate::process::units(f.path, 1024) }.ok_or(UNAVAILABLE)?;
    let suffix = [b".dll", b".exe"]
        .into_iter()
        .find(|suffix| {
            name.len() > 4
                && name[name.len() - 4..]
                    .iter()
                    .zip(suffix.iter())
                    .all(|(&c, b)| c <= 127 && (c as u8).eq_ignore_ascii_case(b))
        })
        .ok_or(UNAVAILABLE)?;
    unsafe { verify(f.path, suffix) }
}
