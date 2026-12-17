//! Named public exports from the PE export directory. Skip holes and
//! forwarders. Inspect a bounded private copy since a DLL can unload.
use super::*;
#[repr(C)]
pub struct Symbol {
    size: u32,
    kind: u32,
    reserved: [u64; 2],
    index: u32,
    bytes: u32,
    base: u64,
    flags: u32,
    value: u64,
    address: u64,
    register: u32,
    scope: u32,
    tag: u32,
    len: u32,
    capacity: u32,
    name: [u8; 1],
}
const _: () = {
    assert!(size_of::<Symbol>() == 88);
    assert!(core::mem::offset_of!(Symbol, address) == 56);
    assert!(core::mem::offset_of!(Symbol, name) == 84);
};
fn table(data: &[u8], start: u32, rva: u32, count: u32, width: usize) -> Option<&[u8]> {
    let offset = rva.checked_sub(start)? as usize;
    data.get(offset..)?
        .get(..(count as usize).checked_mul(width)?)
}
fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}
fn find(data: &[u8], start: u32, target: u32) -> Option<(u32, &[u8])> {
    let header = data.get(..40)?;
    let count = word(&header[24..]);
    let functions = table(data, start, word(&header[28..]), word(&header[20..]), 4)?;
    let names = table(data, start, word(&header[32..]), count, 4)?;
    let indices = table(data, start, word(&header[36..]), count, 2)?;
    let mut best = 0;
    let mut name = 0;
    for (label, id) in names.chunks_exact(4).zip(indices.chunks_exact(2)) {
        let i = usize::from(u16::from_le_bytes(id.try_into().ok()?));
        let rva = word(functions.get(4 * i..4 * i + 4)?);
        if rva > best && rva <= target && (rva.wrapping_sub(start) as usize) >= data.len() {
            best = rva;
            name = word(label);
        }
    }
    if best == 0 {
        return None;
    }
    let text = data.get(name.checked_sub(start)? as usize..)?;
    let n = text.iter().position(|&b| b == 0)?;
    (n != 0).then_some((best, &text[..n]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymFromAddr(
    h: Handle,
    pc: u64,
    delta: *mut u64,
    out: *mut Symbol,
) -> i32 {
    if out.is_null() || unsafe { (*out).size } != size_of::<Symbol>() as u32 {
        return fail(87);
    }
    let cap = unsafe { (*out).capacity };
    if cap == 0 {
        return fail(122);
    }
    let Some(base) = module(h, pc) else {
        return fail(126);
    };
    let Ok(Some(d)) = modules::directory(base, 0) else {
        return fail(1168);
    };
    if !(40..=4 * 1024 * 1024).contains(&d.bytes) {
        return fail(1168);
    }
    let Some(addr) = base.checked_add(d.rva as usize) else {
        return fail(193);
    };
    let mut buf = Vec::new();
    if buf.try_reserve_exact(d.bytes as usize).is_err() {
        return fail(8);
    }
    buf.resize(d.bytes as usize, 0u8);
    let mut copied = 0;
    if unsafe {
        process::ReadProcessMemory(
            usize::MAX,
            addr as *const c_void,
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut copied,
        )
    } == 0
        || copied != buf.len()
    {
        return fail(299);
    }
    let Some((rva, name)) = find(&buf, d.rva, (pc - base as u64) as u32) else {
        return fail(1168);
    };
    let address = base as u64 + u64::from(rva);
    if name.len() >= cap as usize {
        return fail(122);
    }
    unsafe {
        out.write(Symbol {
            size: size_of::<Symbol>() as u32,
            kind: 0,
            reserved: [0; 2],
            index: 0,
            bytes: 0,
            base: base as u64,
            flags: 0x200,
            value: 0,
            address,
            register: 0,
            scope: 0,
            tag: 10,
            len: name.len() as u32,
            capacity: cap,
            name: [0],
        });
        let dest = (&raw mut (*out).name).cast::<u8>();
        ptr::copy_nonoverlapping(name.as_ptr(), dest, name.len());
        dest.add(name.len()).write(0);
        if !delta.is_null() {
            delta.write(pc - address)
        }
    }
    1
}
