// SPDX-License-Identifier: GPL-3.0-or-later
// Loader prefixes adapted from Wine include/winternl.h, copyright the Wine
// project, commit 4e9b98f157d13c5a8c86a0eeaf239e1f25553018.
// GPL-3.0-or-later election under LGPL-2.1 section 3, licenses/wine/NOTICE.md.
//! Process-local PEB lists. The kernel catalog owns all mapping and lifetime
//! decisions. Never follow pointers from these writable compatibility records.
use crate::{arch, process_images::image, snapshot::call};
use core::mem::{offset_of, size_of};
use deados_bindings::SrwLock;
const CAP: usize = deados_abi::PROCESS_MODULE_CAPACITY;

// The kernel serializes transactions. Callbacks also run under the normal
// user critical section, exposing the owning thread in the process PEB.
static mut LOADER_LOCK: deados_bindings::CriticalSection = deados_bindings::CriticalSection {
    debug_info: 0,
    lock_count: -1,
    recursion_count: 0,
    owning_thread: 0,
    lock_semaphore: 0,
    spin_count: 0,
};

pub(crate) fn initialize_lock() {
    unsafe {
        arch::peb()
            .add(arch::offsets::PEB_LOADER_LOCK)
            .cast::<usize>()
            .write(&raw mut LOADER_LOCK as usize);
    }
}

pub(crate) struct CallbackGuard(());
pub(crate) fn enter() -> CallbackGuard {
    unsafe { crate::EnterCriticalSection(&raw mut LOADER_LOCK) };
    CallbackGuard(())
}
impl Drop for CallbackGuard {
    fn drop(&mut self) {
        unsafe { crate::LeaveCriticalSection(&raw mut LOADER_LOCK) };
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Links {
    next: usize,
    prev: usize,
}
#[repr(C)]
struct Loader {
    length: u32,
    initialized: u8,
    session: usize,
    lists: [Links; 3],
    active: usize,
    shutdown: u8,
    thread: usize,
}
#[repr(C)]
struct Name {
    bytes: u16,
    capacity: u16,
    address: usize,
}
#[repr(C)]
struct Entry {
    links: [Links; 3],
    base: usize,
    entry: usize,
    bytes: u32,
    full: Name,
    leaf: Name,
}
const _: () = {
    let wide = size_of::<usize>() == 8;
    assert!(size_of::<Loader>() == if wide { 0x58 } else { 0x30 });
    assert!(offset_of!(Loader, lists) == if wide { 0x10 } else { 0xc });
    assert!(offset_of!(Entry, base) == if wide { 0x30 } else { 0x18 });
    assert!(offset_of!(Entry, full) == if wide { 0x48 } else { 0x24 });
    assert!(offset_of!(Entry, leaf) == if wide { 0x58 } else { 0x2c });
    assert!(size_of::<Entry>() == if wide { 0x68 } else { 0x34 });
};
struct Table {
    loader: Loader,
    entries: [Entry; CAP],
    paths: [[u16; 513]; CAP],
    bases: [u64; CAP],
}
static mut TABLE: Table = unsafe { core::mem::zeroed() };
static mut LOCK: SrwLock = SrwLock { ptr: 0 };

fn name(text: &[u16]) -> Name {
    let bytes = (text.len() * 2) as u16;
    Name {
        bytes,
        capacity: bytes + 2,
        address: text.as_ptr() as usize,
    }
}
impl Table {
    fn link(&mut self, which: usize, order: &[u64]) {
        let head = &raw mut self.loader.lists[which] as usize;
        let mut previous = head;
        let mut tail = None;
        self.loader.lists[which] = Links {
            next: head,
            prev: head,
        };
        for &base in order {
            let Some(index) = self.bases.iter().position(|&b| b == base) else {
                continue;
            };
            let address = &raw mut self.entries[index].links[which] as usize;
            if let Some(i) = tail {
                let i: usize = i;
                self.entries[i].links[which].next = address;
            } else {
                self.loader.lists[which].next = address;
            }
            self.entries[index].links[which] = Links {
                prev: previous,
                next: head,
            };
            previous = address;
            tail = Some(index);
        }
        self.loader.lists[which].prev = previous;
    }
    fn update(&mut self) -> Result<(), u32> {
        let mut loaded = [0u64; CAP];
        let count = call(11, u64::MAX, loaded.as_mut_ptr() as u64, CAP as u64)? as usize;
        if count == 0 || count > CAP {
            return Err(299);
        }
        let order = &loaded[..count];
        if self.bases == loaded && self.loader.initialized != 0 {
            return Ok(());
        }
        let mut init = [0u64; CAP];
        let n = call(21, init.as_mut_ptr() as u64, 0, 0)? as usize;
        if n + 1 != count {
            return Err(299);
        }
        // Keep addresses stable across removals, even when the kernel compacts
        // catalog indices. Reuse a record only once its module has disappeared.
        for b in &mut self.bases {
            if !order.contains(b) {
                *b = 0;
            }
        }
        for &base in order {
            if self.bases.contains(&base) {
                continue;
            }
            let i = self.bases.iter().position(|b| *b == 0).ok_or(299u32)?;
            let m = image(15, u64::MAX, base as usize)?;
            let path = &mut self.paths[i];
            let len = m.path.iter().position(|&v| v == 0).unwrap_or(m.path.len());
            path[..len].copy_from_slice(&m.path[..len]);
            path[len] = 0;
            let full = &path[..len];
            let leaf = full.rsplit(|&v| v == 92).next().unwrap_or_default();
            let record = &mut self.entries[i];
            record.base = base as usize;
            record.entry = m.entry as usize;
            record.bytes = m.bytes;
            record.full = name(full);
            record.leaf = name(leaf);
            self.bases[i] = base;
        }
        self.link(0, order);
        self.link(1, order);
        self.link(2, &init[..n]);
        self.loader.length = size_of::<Loader>() as u32;
        self.loader.initialized = 1;
        unsafe {
            arch::peb()
                .add(arch::offsets::PEB_LDR)
                .cast::<usize>()
                .write(&raw mut self.loader as usize);
        }
        Ok(())
    }
}
pub(crate) fn refresh() -> Result<(), u32> {
    unsafe {
        crate::AcquireSRWLockExclusive(&raw mut LOCK);
        let result = (&mut *(&raw mut TABLE)).update();
        crate::ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}
