//! CMSG_SIGNER_INFO_PARAM for issuer-and-serial PKCS #7 signers.
//! All nested pointers address the caller's block, even after CryptMsgClose.
use super::*;
use core::mem::offset_of;

#[repr(C)]
struct Attributes {
    count: u32,
    items: *mut Attribute,
}
#[repr(C)]
struct Attribute {
    oid: *mut u8,
    count: u32,
    values: *mut Blob,
}
#[repr(C)]
struct Signer {
    version: u32,
    issuer: Blob,
    serial: Blob,
    hash: Algorithm,
    encryption: Algorithm,
    signature: Blob,
    auth: Attributes,
    unauth: Attributes,
}
const _: () = {
    let wide = size_of::<usize>() == 8;
    assert!(size_of::<Signer>() == if wide { 136 } else { 68 });
    assert!(offset_of!(Signer, hash) == if wide { 40 } else { 20 });
    assert!(offset_of!(Signer, auth) == if wide { 104 } else { 52 });
    assert!(size_of::<Attribute>() == 3 * size_of::<usize>());
};

struct Writer {
    out: *mut u8,
    used: usize,
    capacity: usize,
}
impl Writer {
    // First pass measures and validates without publishing pointers.
    fn reserve<T>(&mut self, n: usize) -> Option<*mut T> {
        let start = self.used;
        self.used = start
            .checked_add(n.checked_mul(size_of::<T>())?)?
            .checked_next_multiple_of(size_of::<usize>())?;
        if self.used > self.capacity {
            return None;
        }
        Some(if self.out.is_null() || n == 0 {
            ptr::null_mut()
        } else {
            self.out.wrapping_add(start).cast()
        })
    }
    fn bytes(&mut self, src: &[u8]) -> Option<Blob> {
        let dst = self.reserve::<u8>(src.len())?;
        if !dst.is_null() {
            unsafe { ptr::copy_nonoverlapping(src.as_ptr(), dst, src.len()) }
        }
        Some(Blob {
            len: src.len() as u32,
            data: dst,
        })
    }
    fn oid(&mut self, input: &mut &[u8]) -> Option<*mut u8> {
        let raw = item(input, 6)?;
        if raw.len() > 256 {
            return None;
        }
        Some(self.bytes(&fields::oid(raw)?)?.data)
    }
    fn algorithm(&mut self, input: &mut &[u8]) -> Option<Algorithm> {
        let mut alg = item(input, 0x30)?;
        let oid = self.oid(&mut alg)?;
        let params = self.bytes(if alg == [5, 0] { &[] } else { alg })?;
        Some(Algorithm { oid, params })
    }
    fn attributes(&mut self, input: &mut &[u8], tag: u8) -> Option<Attributes> {
        let mut list = if input.first() == Some(&tag) {
            item(input, tag)?
        } else {
            &[]
        };
        let count = items(list)?;
        if count > 256 {
            return None;
        }
        let result = self.reserve::<Attribute>(count as usize)?;
        for i in 0..count {
            let mut attr = item(&mut list, 0x30)?;
            let oid = self.oid(&mut attr)?;
            let mut values = item(&mut attr, 0x31)?;
            if !attr.is_empty() {
                return None;
            }
            let mut check = values;
            let mut n = 0;
            while let Some(&t) = check.first() {
                item(&mut check, t)?;
                n += 1;
                if n > 256 {
                    return None;
                }
            }
            let array = self.reserve::<Blob>(n)?;
            for j in 0..n {
                let start = values;
                item(&mut values, start[0])?;
                let b = self.bytes(&start[..start.len() - values.len()])?;
                if !array.is_null() {
                    unsafe { array.add(j).write_unaligned(b) }
                }
            }
            if !result.is_null() {
                unsafe {
                    result.add(i as usize).write_unaligned(Attribute {
                        oid,
                        count: n as u32,
                        values: array,
                    })
                }
            }
        }
        Some(Attributes {
            count,
            items: result,
        })
    }
    fn write(&mut self, mut signer: &[u8]) -> Option<()> {
        let target = self.reserve::<Signer>(1)?;
        let [1] = item(&mut signer, 2)? else {
            return None;
        };
        let mut id = item(&mut signer, 0x30)?;
        let full = id;
        item(&mut id, 0x30)?;
        let name = &full[..full.len() - id.len()];
        let raw = item(&mut id, 2)?;
        if !id.is_empty() || raw.is_empty() || raw.len() > 21 {
            return None;
        }
        let serial = self.bytes(raw)?;
        if !serial.data.is_null() {
            unsafe { slice::from_raw_parts_mut(serial.data, raw.len()) }.reverse()
        }
        let issuer = self.bytes(name)?;
        let hash = self.algorithm(&mut signer)?;
        let mut attrs = signer;
        if signer.first() == Some(&0xa0) {
            item(&mut signer, 0xa0)?;
        }
        let encryption = self.algorithm(&mut signer)?;
        let signature = self.bytes(item(&mut signer, 4)?)?;

        let auth = self.attributes(&mut attrs, 0xa0)?;
        let unauth = self.attributes(&mut signer, 0xa1)?;
        if !signer.is_empty() {
            return None;
        }
        if !target.is_null() {
            unsafe {
                target.write_unaligned(Signer {
                    version: 1,
                    issuer,
                    serial,
                    hash,
                    encryption,
                    signature,
                    auth,
                    unauth,
                })
            }
        }
        Some(())
    }
}
pub(super) unsafe fn get(m: &Message, index: u32, out: *mut u8, len: *mut u32) -> Result<i32, u32> {
    if index >= m.signers {
        return Err(0x80091008);
    }
    let mut list = m.signer_data.as_slice();
    for _ in 0..index {
        item(&mut list, 0x30).ok_or(NO_MATCH)?;
    }
    let signer = item(&mut list, 0x30).ok_or(NO_MATCH)?;
    let mut measure = Writer {
        out: ptr::null_mut(),
        used: 0,
        capacity: LIMIT * 2,
    };
    measure.write(signer).ok_or(NO_MATCH)?;
    let short = !out.is_null() && unsafe { *len } < measure.used as u32;
    unsafe { *len = measure.used as u32 };
    if short {
        return Err(234);
    }
    if !out.is_null() {
        (Writer {
            out,
            used: 0,
            capacity: measure.used,
        })
        .write(signer)
        .ok_or(NO_MATCH)?;
    }
    Ok(1)
}
