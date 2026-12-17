//! Binary X.509 and CMS SignedData queries (RFC 5652 section 5).
//! Message parsing neither establishes trust nor verifies a signer.
use super::*;
mod embedded;
mod signer;
const NO_MATCH: u32 = 0x80092009;
const LIMIT: usize = 16 * 1024 * 1024;
const SIGNED: &[u8] = &[42, 134, 72, 134, 247, 13, 1, 7, 2];
pub(super) struct Message {
    encoded: Vec<u8>,
    bare: Vec<u8>,
    content: Vec<u8>,
    oid: Vec<u8>,
    version: u32,
    certs: Vec<Vec<u8>>,
    signers: u32,
    signer_data: Vec<u8>,
    crls: u32,
}
fn items(mut input: &[u8]) -> Option<u32> {
    let mut count = 0;
    while !input.is_empty() {
        item(&mut input, 0x30)?;
        count += 1
    }
    Some(count)
}
fn parse(encoded: &[u8], embedded: bool) -> Option<Message> {
    let mut outer = encoded;
    let mut input = item(&mut outer, 0x30)?;
    if item(&mut input, 6)? != SIGNED || !outer.is_empty() {
        return None;
    }
    let mut wrapped = item(&mut input, 0xa0)?;
    let bare = wrapped.to_vec();
    let mut seq = item(&mut wrapped, 0x30)?;
    if !input.is_empty() || !wrapped.is_empty() {
        return None;
    }
    let [version] = item(&mut seq, 2)? else {
        return None;
    };
    items(item(&mut seq, 0x31)?)?;
    let mut inner = item(&mut seq, 0x30)?;
    let oid = fields::oid(item(&mut inner, 6)?)?;
    let content = if inner.is_empty() {
        Vec::new()
    } else {
        let mut data = item(&mut inner, 0xa0)?;
        let value = if embedded {
            let full = data;
            item(&mut data, 0x30)?;
            full
        } else {
            item(&mut data, 4)?
        };
        if !data.is_empty() || !inner.is_empty() {
            return None;
        }
        value.to_vec()
    };
    let mut certs = Vec::new();
    if seq.first() == Some(&0xa0) {
        let mut list = item(&mut seq, 0xa0)?;
        while !list.is_empty() {
            if certs.len() >= 256 {
                return None;
            }
            let start = list;
            item(&mut list, 0x30)?;
            let bytes = &start[..start.len() - list.len()];
            if bytes.len() > 1048576 {
                return None;
            }
            certs.push(bytes.to_vec())
        }
    }
    let crls = if seq.first() == Some(&0xa1) {
        items(item(&mut seq, 0xa1)?)?
    } else {
        0
    };
    let signer_data = item(&mut seq, 0x31)?;
    let signers = items(signer_data)?;
    if !seq.is_empty() {
        return None;
    }
    Some(Message {
        encoded: encoded.to_vec(),
        bare,
        content,
        oid,
        version: u32::from(*version),
        certs,
        signers,
        signer_data: signer_data.to_vec(),
        crls,
    })
}
unsafe fn read(kind: u32, object: *const c_void, embedded: bool) -> Result<Vec<u8>, u32> {
    if object.is_null() {
        return Err(87);
    }
    if kind == 2 {
        let b = unsafe { &*object.cast::<Blob>() };
        if b.data.is_null() || b.len as usize > LIMIT {
            return Err(87);
        }
        return Ok(unsafe { slice::from_raw_parts(b.data, b.len as usize) }.to_vec());
    }
    if kind != 1 {
        return Err(87);
    }
    let h = unsafe { crate::CreateFileW(object.cast(), 0x80000000, 7, ptr::null(), 3, 0, 0) };
    if h == usize::MAX {
        return Err(unsafe { crate::GetLastError() });
    }
    let result = (|| unsafe {
        let mut len = 0;
        if crate::GetFileSizeEx(h, &mut len) == 0 {
            return Err(crate::GetLastError());
        }
        if embedded && len > 0 {
            return embedded::read(h, len as u64);
        }
        if len <= 0 || len > LIMIT as i64 {
            return Err(NO_MATCH);
        }
        let mut data = Vec::<u8>::new();
        data.try_reserve_exact(len as usize).map_err(|_| 8u32)?;
        data.resize(len as usize, 0);
        let mut offset = 0;
        while offset < data.len() {
            let mut n = 0;
            if crate::ReadFile(
                h,
                data.as_mut_ptr().add(offset).cast(),
                (data.len() - offset).min(65536) as u32,
                &mut n,
                ptr::null_mut(),
            ) == 0
            {
                return Err(crate::GetLastError());
            }
            if n == 0 {
                return Err(NO_MATCH);
            }
            offset += n as usize
        }
        Ok(data)
    })();
    unsafe { crate::CloseHandle(h) };
    result
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptQueryObject(
    kind: u32,
    object: *const c_void,
    content: u32,
    formats: u32,
    flags: u32,
    encoding: *mut u32,
    detected: *mut u32,
    format: *mut u32,
    store: *mut Store,
    msg: *mut usize,
    context: *mut Context,
) -> i32 {
    unsafe {
        if !store.is_null() {
            store.write(ptr::null_mut())
        }
        if !msg.is_null() {
            msg.write(0)
        }
        if !context.is_null() {
            context.write(ptr::null())
        }
    }
    if flags != 0 || formats & 2 == 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let candidate = kind == 1 && content & 1024 != 0;
    let (result, embedded) = if candidate {
        match unsafe { read(kind, object, true) } {
            Err(NO_MATCH) if content & (256 | 2) != 0 => {
                (unsafe { read(kind, object, false) }, false)
            }
            result => (result, true),
        }
    } else {
        (unsafe { read(kind, object, false) }, false)
    };
    let input = match result {
        Ok(v) => v,
        Err(e) => {
            unsafe { SetLastError(e) };
            return 0;
        }
    };
    let message = if embedded || content & 256 != 0 {
        parse(&input, embedded)
    } else {
        None
    };
    let tag = if message.is_some() {
        if embedded { 10 } else { 8 }
    } else if content & 2 != 0 {
        1
    } else {
        unsafe { SetLastError(NO_MATCH) };
        return 0;
    };
    access(0, |s| unsafe {
        let id = s.next as Store;
        let mut entries = Vec::new();
        if let Some(m) = &message {
            entries.try_reserve(m.certs.len()).map_err(|_| 8u32)?;
            for bytes in &m.certs {
                entries.push(decode(id, bytes.clone()).ok_or(NO_MATCH)?)
            }
        } else {
            entries.push(decode(id, input).ok_or(NO_MATCH)?)
        }
        s.entries.try_reserve(entries.len()).map_err(|_| 8u32)?;
        if !msg.is_null() && message.is_some() {
            s.messages.try_reserve(1).map_err(|_| 8u32)?;
            s.next.checked_add(2).ok_or(8u32)?;
        }
        let h = s.open(false, Vec::new())?;
        if !context.is_null() && tag == 1 {
            context.write(entries[0].take()?)
        }
        s.entries.append(&mut entries);
        if !store.is_null() {
            store.write(h)
        } else {
            s.close(h, 0)?
        }
        if !msg.is_null()
            && let Some(m) = message
        {
            let handle = s.next;
            s.next += 1;
            s.messages.push((handle, m));
            msg.write(handle)
        }
        if !encoding.is_null() {
            encoding.write(if tag == 1 { 1 } else { 0x10001 })
        }
        if !detected.is_null() {
            detected.write(tag)
        }
        if !format.is_null() {
            format.write(1)
        }
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptMsgGetParam(
    h: usize,
    kind: u32,
    index: u32,
    out: *mut u8,
    len: *mut u32,
) -> i32 {
    access(0, |s| unsafe {
        let (_, m) = s.messages.iter().find(|(id, _)| *id == h).ok_or(6u32)?;
        if len.is_null() {
            return Err(87);
        }
        if kind == 6 {
            return signer::get(m, index, out, len);
        }
        let scalar;
        let data: &[u8] = match kind {
            2 => &m.content,
            3 => &m.bare,
            4 => &m.oid,
            12 => m.certs.get(index as usize).ok_or(0x80091008u32)?,
            29 => &m.encoded,
            _ => {
                scalar = match kind {
                    1 => 2u32,
                    5 => m.signers,
                    11 => m.certs.len() as u32,
                    13 => m.crls,
                    30 => m.version,
                    _ => return Err(0x80091004),
                }
                .to_le_bytes();
                &scalar
            }
        };
        let short = !out.is_null() && len.read() < data.len() as u32;
        len.write(data.len() as u32);
        if short {
            return Err(234);
        }
        if !out.is_null() {
            ptr::copy_nonoverlapping(data.as_ptr(), out, data.len())
        }
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptMsgClose(h: usize) -> i32 {
    access(0, |s| {
        let i = s.messages.iter().position(|(id, _)| *id == h).ok_or(6u32)?;
        s.messages.swap_remove(i);
        Ok(1)
    })
}
