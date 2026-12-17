//! Read the PE attribute certificate table by file offset (PE/COFF 6.10).
//! This extracts a message and does not establish trust.
use super::*;

unsafe fn at(h: usize, offset: u64, mut buf: &mut [u8]) -> Result<(), u32> {
    if unsafe { crate::SetFilePointerEx(h, offset as i64, ptr::null_mut(), 0) } == 0 {
        return Err(unsafe { crate::GetLastError() });
    }
    while !buf.is_empty() {
        let mut n = 0;
        if unsafe {
            crate::ReadFile(
                h,
                buf.as_mut_ptr().cast(),
                buf.len().min(65536) as u32,
                &mut n,
                ptr::null_mut(),
            )
        } == 0
        {
            return Err(unsafe { crate::GetLastError() });
        }
        if n == 0 {
            return Err(NO_MATCH);
        }
        buf = &mut buf[n as usize..];
    }
    Ok(())
}
fn word(buf: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(buf[at..at + 2].try_into().unwrap())
}
fn dword(buf: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(buf[at..at + 4].try_into().unwrap())
}

pub(super) unsafe fn read(h: usize, len: u64) -> Result<Vec<u8>, u32> {
    let mut dos = [0; 64];
    unsafe { at(h, 0, &mut dos)? };
    if &dos[..2] != b"MZ" {
        return Err(NO_MATCH);
    }
    let nt = u64::from(dword(&dos, 60));
    let mut headers = [0; 24 + 112 + 40];
    if nt < 64 || nt + headers.len() as u64 > len {
        return Err(NO_MATCH);
    }
    unsafe { at(h, nt, &mut headers)? };
    if &headers[..4] != b"PE\0\0" {
        return Err(NO_MATCH);
    }
    let dir = match word(&headers, 24) {
        0x10b => 96,
        0x20b => 112,
        _ => return Err(NO_MATCH),
    };
    if usize::from(word(&headers, 20)) < dir + 40 || dword(&headers, 24 + dir - 4) < 5 {
        return Err(NO_MATCH);
    }
    let mut offset = u64::from(dword(&headers, 24 + dir + 32));
    let end = offset + u64::from(dword(&headers, 24 + dir + 36));
    if offset < nt + 24 + u64::from(word(&headers, 20))
        || offset % 8 != 0
        || end > len
        || end - offset > LIMIT as u64
    {
        return Err(NO_MATCH);
    }
    while offset + 8 <= end {
        let mut header = [0; 8];
        unsafe { at(h, offset, &mut header)? };
        let n = u64::from(dword(&header, 0));
        if n <= 8 || offset + n > end {
            return Err(NO_MATCH);
        }
        if word(&header, 4) == 0x200 && word(&header, 6) == 2 {
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(n as usize - 8).map_err(|_| 8u32)?;
            bytes.resize(n as usize - 8, 0);
            unsafe { at(h, offset + 8, &mut bytes)? };
            let mut rest = bytes.as_slice();
            item(&mut rest, 0x30).ok_or(NO_MATCH)?;
            if rest.len() > 7 || rest.iter().any(|&v| v != 0) {
                return Err(NO_MATCH);
            }
            bytes.truncate(bytes.len() - rest.len());
            return Ok(bytes);
        }
        offset += (n + 7) & !7;
    }
    Err(NO_MATCH)
}
