//! Live local English counters. Query close retires all its counter handles.
use crate::{AcquireSRWLockExclusive, Handle, ReleaseSRWLockExclusive};
use deados_bindings::{MemoryStatus, SrwLock};
const INVALID: u32 = 0xc0000bbc;
const ARGUMENT: u32 = 0xc0000bbd;
const NO_DATA: u32 = 0x800007d5;
const FULL: u32 = 0xc0000bbb;
const BAD_NAME: u32 = 0xc0000bc0;
const NO_OBJECT: u32 = 0xc0000bb8;
const NO_COUNTER: u32 = 0xc0000bb9;
#[derive(Clone, Copy)]
enum Kind {
    Uptime,
    Bytes,
    MBytes,
}
#[derive(Clone, Copy)]
struct Counter {
    id: Handle,
    query: Handle,
    kind: Kind,
    value: u64,
}
struct Store {
    next: Handle,
    queries: [Handle; 16],
    counters: [Option<Counter>; 64],
}
impl Store {
    fn allocate(&mut self) -> Option<Handle> {
        let id = self.next;
        self.next = id.checked_add(1)?;
        Some(id)
    }
    fn valid(&self, h: Handle) -> bool {
        h != 0 && self.queries.contains(&h)
    }
}
static mut STORE: Store = Store {
    next: 0x5f000001,
    queries: [0; 16],
    counters: [None; 64],
};
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
fn locked<T>(f: impl FnOnce(&mut Store) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut STORE));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PdhOpenQueryW(source: *const u16, _: usize, out: *mut Handle) -> u32 {
    if out.is_null() {
        return ARGUMENT;
    }
    unsafe { out.write(0) };
    if !source.is_null() {
        return 0xc0000bdd;
    }
    let id = locked(|s| {
        let index = s.queries.iter().position(|q| *q == 0)?;
        let id = s.allocate()?;
        s.queries[index] = id;
        Some(id)
    });
    let Some(id) = id else { return FULL };
    unsafe { out.write(id) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PdhCloseQuery(query: Handle) -> u32 {
    locked(|s| {
        if !s.valid(query) {
            return INVALID;
        }
        for q in &mut s.queries {
            if *q == query {
                *q = 0
            }
        }
        for c in &mut s.counters {
            if c.is_some_and(|c| c.query == query) {
                *c = None
            }
        }
        0
    })
}

fn same(a: &[u16], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(&x, y)| x < 128 && (x as u8).eq_ignore_ascii_case(y))
}
fn parse(path: &[u16]) -> Result<Kind, u32> {
    let text = path.strip_prefix(&[92]).ok_or(BAD_NAME)?;
    if text.starts_with(&[92]) {
        return Err(0x800007d0);
    }
    let split = text.iter().position(|c| *c == 92).ok_or(BAD_NAME)?;
    let object = &text[..split];
    let name = &text[split + 1..];
    if name.is_empty() || object.is_empty() {
        return Err(BAD_NAME);
    }
    if same(object, b"Memory") {
        if same(name, b"Available Bytes") {
            Ok(Kind::Bytes)
        } else if same(name, b"Available MBytes") {
            Ok(Kind::MBytes)
        } else {
            Err(NO_COUNTER)
        }
    } else if same(object, b"System") {
        if same(name, b"System Up Time") {
            Ok(Kind::Uptime)
        } else {
            Err(NO_COUNTER)
        }
    } else {
        Err(NO_OBJECT)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PdhAddEnglishCounterW(
    query: Handle,
    path: *const u16,
    _: usize,
    out: *mut Handle,
) -> u32 {
    if out.is_null() || path.is_null() {
        return ARGUMENT;
    }
    unsafe { out.write(0) };
    let Some(path) = (unsafe { crate::process::units(path, 2048) }) else {
        return BAD_NAME;
    };
    let result = locked(|s| {
        if !s.valid(query) {
            return Err(INVALID);
        }
        let kind = parse(path)?;
        let index = s.counters.iter().position(Option::is_none).ok_or(FULL)?;
        let id = s.allocate().ok_or(FULL)?;
        s.counters[index] = Some(Counter {
            id,
            query,
            kind,
            value: 0,
        });
        Ok(id)
    });
    match result {
        Ok(id) => {
            unsafe { out.write(id) };
            0
        }
        Err(e) => e,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PdhRemoveCounter(id: Handle) -> u32 {
    locked(|s| {
        let Some(c) = s
            .counters
            .iter_mut()
            .find(|c| c.is_some_and(|c| c.id == id))
        else {
            return INVALID;
        };
        *c = None;
        0
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PdhCollectQueryData(query: Handle) -> u32 {
    locked(|s| {
        if !s.valid(query) {
            return INVALID;
        }
        if !s.counters.iter().flatten().any(|c| c.query == query) {
            return NO_DATA;
        }
        let mut status: MemoryStatus = unsafe { core::mem::zeroed() };
        status.size = size_of::<MemoryStatus>() as u32;
        if unsafe { crate::snapshot::GlobalMemoryStatusEx(&mut status) } == 0 {
            return NO_DATA;
        }
        let ticks = unsafe { crate::GetTickCount64() };
        for c in s.counters.iter_mut().flatten().filter(|c| c.query == query) {
            c.value = match c.kind {
                Kind::Bytes => status.available_physical,
                Kind::MBytes => status.available_physical >> 20,
                Kind::Uptime => ticks / 1000,
            };
        }
        0
    })
}

#[repr(C)]
pub struct Formatted {
    status: u32,
    value: u64,
}
const _: () = {
    assert!(size_of::<Formatted>() == 16);
    assert!(core::mem::offset_of!(Formatted, value) == 8);
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PdhGetFormattedCounterValue(
    id: Handle,
    format: u32,
    kind: *mut u32,
    out: *mut Formatted,
) -> u32 {
    if out.is_null() {
        return ARGUMENT;
    }
    let Some(c) = locked(|s| s.counters.iter().flatten().find(|c| c.id == id).copied()) else {
        return INVALID;
    };
    let value = match format {
        0x100 => u64::from(c.value as u32),
        0x200 => (c.value as f64).to_bits(),
        0x400 => c.value,
        _ => return ARGUMENT,
    };
    unsafe {
        if !kind.is_null() {
            kind.write(match c.kind {
                Kind::Uptime => 0x30240500,
                _ => 0x10100,
            })
        }
        out.write(Formatted { status: 0, value });
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PdhEnumObjectsW(
    source: *const u16,
    machine: *const u16,
    out: *mut u16,
    count: *mut u32,
    _detail: u32,
    _refresh: i32,
) -> u32 {
    if count.is_null() {
        return ARGUMENT;
    }
    if !source.is_null() || (!machine.is_null() && unsafe { machine.read() } != 0) {
        return NO_DATA;
    }
    let names = b"Memory\0System\0\0";
    unsafe {
        let capacity = count.read();
        if capacity < names.len() as u32 {
            count.write(names.len() as u32);
            return 0x800007d2; // PDH_MORE_DATA
        }
        if out.is_null() {
            return ARGUMENT;
        }
        for (i, &value) in names.iter().enumerate() {
            out.add(i).write(value.into());
        }
        count.write(names.len() as u32);
    }
    0
}
