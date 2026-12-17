//! Process-local OID function sets. Only permanently resident caller code
//! (null module) is accepted. No registry or dynamic module loading.
use super::*;

#[repr(C)]
pub struct Function {
    oid: *const u8,
    address: usize,
}
const _: () = assert!(size_of::<Function>() == 2 * size_of::<usize>());

#[derive(PartialEq)]
enum Identifier {
    Integer(usize),
    Text(Vec<u8>),
}
struct Registration {
    encoding: u32,
    oid: Identifier,
    address: usize,
}
pub(super) struct Set {
    name: Vec<u8>,
    functions: Vec<Registration>,
}

unsafe fn string(p: *const u8) -> Result<Vec<u8>, u32> {
    if p as usize <= 65535 {
        return Err(87);
    }
    for len in 0..1024 {
        if unsafe { p.add(len).read() } == 0 {
            if len == 0 {
                return Err(87);
            }
            return Ok(unsafe { slice::from_raw_parts(p, len) }.to_vec());
        }
    }
    Err(87)
}
unsafe fn identifier(p: *const u8) -> Result<Identifier, u32> {
    match p as usize {
        0 => Err(87),
        n @ 1..=65535 => Ok(Identifier::Integer(n)),
        _ => Ok(Identifier::Text(unsafe { string(p)? })),
    }
}
impl State {
    fn function_set(&mut self, name: Vec<u8>) -> Result<usize, u32> {
        if let Some(i) = self.sets.iter().position(|set| set.name == name) {
            return Ok(i + 1);
        }
        self.sets.try_reserve(1).map_err(|_| 8u32)?;
        self.sets.push(Set {
            name,
            functions: Vec::new(),
        });
        Ok(self.sets.len())
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptInitOIDFunctionSet(name: *const u8, flags: u32) -> usize {
    access(0, |s| {
        if flags != 0 {
            return Err(87);
        }
        s.function_set(unsafe { string(name)? })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptInstallOIDFunctionAddress(
    module: usize,
    encoding: u32,
    name: *const u8,
    count: u32,
    entries: *const Function,
    flags: u32,
) -> i32 {
    access(0, |s| {
        if module != 0 {
            return Err(50);
        }
        if flags & !1 != 0 || entries.is_null() || !(1..=65536).contains(&count) {
            return Err(87);
        }
        let mut batch = Vec::new();
        batch.try_reserve(count as usize).map_err(|_| 8u32)?;
        for item in unsafe { slice::from_raw_parts(entries, count as usize) } {
            if item.address == 0 {
                return Err(87);
            }
            batch.push(Registration {
                encoding,
                oid: unsafe { identifier(item.oid)? },
                address: item.address,
            });
        }
        let i = s.function_set(unsafe { string(name)? })?;
        let list = &mut s.sets[i - 1].functions;
        list.try_reserve(batch.len()).map_err(|_| 8u32)?;
        let n = batch.len();
        list.append(&mut batch);
        if flags == 1 {
            list.rotate_right(n)
        }
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptGetOIDFunctionAddress(
    set: usize,
    encoding: u32,
    oid: *const u8,
    flags: u32,
    out: *mut usize,
    handle: *mut usize,
) -> i32 {
    access(0, |s| {
        if flags & !1 != 0 || out.is_null() || handle.is_null() {
            return Err(87);
        }
        let set = s.sets.get(set.wrapping_sub(1)).ok_or(6u32)?;
        let oid = unsafe { identifier(oid)? };
        let entry = set
            .functions
            .iter()
            .find(|f| f.encoding == encoding && f.oid == oid)
            .ok_or(2u32)?;
        s.addresses.try_reserve(1).map_err(|_| 8u32)?;
        let token = s.next;
        s.next = s.next.checked_add(1).ok_or(8u32)?;
        s.addresses.push(token);
        unsafe {
            out.write(entry.address);
            handle.write(token)
        }
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptFreeOIDFunctionAddress(handle: usize, flags: u32) -> i32 {
    access(0, |s| {
        if flags != 0 {
            return Err(87);
        }
        let i = s
            .addresses
            .iter()
            .position(|&id| id == handle)
            .ok_or(6u32)?;
        s.addresses.swap_remove(i);
        Ok(1)
    })
}
