//! Win32 fixed allocations and movable memory objects in the process heap.
use super::{Block, Guard, allocate, locate_block, release, resize};
use crate::{Handle, SetLastError};
use core::{ffi::c_void, ptr};

const MOVEABLE: u32 = 0x02;
const ZEROINIT: u32 = 0x40;
const MODIFY: u32 = 0x80;
const DISCARDED: u32 = 0x4000;
const INVALID_FLAGS: u32 = 0x8000;
const INVALID_HANDLE: u32 = 6;
const NOT_ENOUGH_MEMORY: u32 = 8;
const INVALID_PARAMETER: u32 = 87;
const ERROR_DISCARDED: u32 = 157;
const NOT_LOCKED: u32 = 158;

// Heap payload addresses are 16-byte aligned. The tag distinguishes an
// opaque movable object from a pointer returned by a fixed allocation.
const HANDLE_TAG: usize = 1;
struct Movable {
    next: *mut Movable,
    data: *mut c_void,
    locks: u8,
}

// The heap guard owns the list and both allocations of each live entry.
// Validate membership before dereferencing any caller-supplied handle.
static mut MOVABLE: *mut Movable = ptr::null_mut();

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Global,
    Local,
}

impl Family {
    fn alloc_flags(self) -> u32 {
        match self {
            Self::Global => 0x7f72, // GMEM_VALID_FLAGS
            Self::Local => 0x0f72,  // LMEM_VALID_FLAGS
        }
    }

    fn realloc_flags(self, flags: u32) -> u32 {
        if flags & MODIFY != 0 {
            return self.alloc_flags() | MODIFY;
        }
        match self {
            Self::Global => self.alloc_flags() & !0x0100,
            Self::Local => 0x0072,
        }
    }
}

fn tagged(node: *mut Movable) -> Handle {
    node.addr() | HANDLE_TAG
}

unsafe fn find_link(value: Handle) -> *mut *mut Movable {
    let node_address = value & !HANDLE_TAG;
    let mut link = &raw mut MOVABLE;
    while let Some(node) = unsafe { (*link).as_mut() } {
        if (node as *mut Movable).addr() == node_address {
            return link;
        }
        link = &raw mut node.next;
    }
    ptr::null_mut()
}

unsafe fn data_owner(value: Handle) -> *mut Movable {
    let mut current = unsafe { MOVABLE };
    while let Some(node) = unsafe { current.as_ref() } {
        if node.data.addr() == value {
            return current;
        }
        current = node.next;
    }
    ptr::null_mut()
}

unsafe fn live_block(memory: Handle) -> Result<(usize, usize, Block), u32> {
    if !unsafe { find_link(memory) }.is_null() {
        return Err(INVALID_HANDLE);
    }
    unsafe { locate_block(&super::HEAP, memory) }
        .filter(|found| found.2.busy != 0)
        .ok_or(INVALID_HANDLE)
}

unsafe fn movable_handle(value: Handle) -> Result<*mut *mut Movable, u32> {
    let link = unsafe { find_link(value) };
    if link.is_null() {
        Err(INVALID_HANDLE)
    } else {
        Ok(link)
    }
}

unsafe fn new_movable(data: *mut c_void) -> Result<Handle, u32> {
    let memory = unsafe { allocate(&super::HEAP, size_of::<Movable>(), false) }.cast::<Movable>();
    if memory.is_null() {
        return Err(NOT_ENOUGH_MEMORY);
    }
    unsafe {
        memory.write(Movable {
            next: MOVABLE,
            data,
            locks: 0,
        });
        MOVABLE = memory;
    }
    Ok(tagged(memory))
}

fn report<T>(result: Result<T, u32>, failure: T) -> T {
    result.unwrap_or_else(|error| {
        unsafe { SetLastError(error) };
        failure
    })
}

fn alloc(family: Family, flags: u32, mut bytes: usize) -> Result<Handle, u32> {
    if flags & !family.alloc_flags() != 0 {
        return Err(INVALID_PARAMETER);
    }
    let _guard = Guard::enter();
    let zero = flags & ZEROINIT != 0;
    if flags & MOVEABLE == 0 {
        if family == Family::Global {
            bytes = bytes.max(1);
        }
        let data = unsafe { allocate(&super::HEAP, bytes, zero) };
        return if data.is_null() {
            Err(NOT_ENOUGH_MEMORY)
        } else {
            Ok(data.addr())
        };
    }
    let data = if bytes == 0 {
        ptr::null_mut()
    } else {
        let data = unsafe { allocate(&super::HEAP, bytes, zero) };
        if data.is_null() {
            return Err(NOT_ENOUGH_MEMORY);
        }
        data
    };
    let result = unsafe { new_movable(data) };
    if result.is_err() && !data.is_null() {
        unsafe { release(&super::HEAP, data.addr()) };
    }
    result
}

fn free(value: Handle) -> Result<Handle, u32> {
    if value == 0 {
        return Ok(0);
    }
    let _guard = Guard::enter();
    unsafe {
        if value & HANDLE_TAG == 0 {
            if !data_owner(value).is_null() {
                return Err(INVALID_HANDLE);
            }
            live_block(value)?;
            return if release(&super::HEAP, value) {
                Ok(0)
            } else {
                Err(INVALID_HANDLE)
            };
        }
        let link = movable_handle(value)?;
        let node = *link;
        if !(*node).data.is_null() && !release(&super::HEAP, (*node).data.addr()) {
            return Err(INVALID_HANDLE);
        }
        *link = (*node).next;
        release(&super::HEAP, node.addr());
    }
    Ok(0)
}

fn lock(value: Handle) -> Result<*mut c_void, u32> {
    if value == 0 {
        return Ok(ptr::null_mut());
    }
    let _guard = Guard::enter();
    unsafe {
        if value & HANDLE_TAG == 0 {
            live_block(value)?;
            return Ok(ptr::with_exposed_provenance_mut(value));
        }
        let entry = &mut **movable_handle(value)?;
        if entry.data.is_null() {
            return Err(ERROR_DISCARDED);
        }
        entry.locks = entry.locks.saturating_add(1);
        Ok(entry.data)
    }
}

fn unlock(family: Family, value: Handle) -> Result<i32, u32> {
    let _guard = Guard::enter();
    unsafe {
        if value & HANDLE_TAG == 0 {
            if value != 0 {
                live_block(value)?;
            }
            return if family == Family::Global {
                Ok(1)
            } else {
                Err(NOT_LOCKED)
            };
        }
        let entry = &mut **movable_handle(value)?;
        if entry.locks == 0 {
            return Err(NOT_LOCKED);
        }
        entry.locks -= 1;
        if entry.locks == 0 {
            SetLastError(0);
        }
        Ok(i32::from(entry.locks != 0))
    }
}

fn size(value: Handle) -> Result<usize, u32> {
    let _guard = Guard::enter();
    unsafe {
        let data = if value & HANDLE_TAG == 0 {
            value
        } else {
            let data = (**movable_handle(value)?).data;
            if data.is_null() {
                return Ok(0);
            }
            data.addr()
        };
        live_block(data).map(|found| found.2.requested)
    }
}

fn flags(value: Handle) -> Result<u32, u32> {
    let _guard = Guard::enter();
    unsafe {
        let node = if value & HANDLE_TAG == 0 {
            live_block(value)?;
            data_owner(value)
        } else {
            *movable_handle(value)?
        };
        Ok(node.as_ref().map_or(0, |entry| {
            u32::from(entry.locks) | if entry.data.is_null() { DISCARDED } else { 0 }
        }))
    }
}

fn handle(memory: *const c_void) -> Result<Handle, u32> {
    let _guard = Guard::enter();
    let value = memory.addr();
    unsafe {
        live_block(value)?;
        let owner = data_owner(value);
        Ok(if owner.is_null() {
            value
        } else {
            tagged(owner)
        })
    }
}

fn realloc(family: Family, value: Handle, bytes: usize, flags: u32) -> Result<Handle, u32> {
    if flags & !family.realloc_flags(flags) != 0 {
        return Err(INVALID_PARAMETER);
    }
    if value == 0 {
        return Err(NOT_ENOUGH_MEMORY);
    }
    let _guard = Guard::enter();
    let zero = flags & ZEROINIT != 0;
    let can_move = flags & MOVEABLE != 0;
    let heap_zero = if zero { 8 } else { 0 };
    unsafe {
        if value & HANDLE_TAG == 0 {
            if !data_owner(value).is_null() {
                return Err(INVALID_HANDLE);
            }
            let found = live_block(value)?;
            let data = ptr::with_exposed_provenance_mut(value);
            if flags & MODIFY != 0 {
                return if can_move && family == Family::Global {
                    new_movable(data)
                } else {
                    Ok(value)
                };
            }
            let heap_flags = heap_zero | if can_move { 0 } else { 0x10 };
            let data = resize(&super::HEAP, data, heap_flags, bytes, found);
            return if data.is_null() {
                Err(NOT_ENOUGH_MEMORY)
            } else {
                Ok(data.addr())
            };
        }

        let entry = &mut **movable_handle(value)?;
        if flags & MODIFY != 0 {
            return Ok(value);
        }
        if bytes == 0 {
            if !can_move || entry.locks != 0 {
                return Ok(0);
            }
            if !entry.data.is_null() && !release(&super::HEAP, entry.data.addr()) {
                return Err(INVALID_HANDLE);
            }
            entry.data = ptr::null_mut();
            return Ok(value);
        }
        let data = if entry.data.is_null() {
            allocate(&super::HEAP, bytes, zero)
        } else {
            let found = live_block(entry.data.addr())?;
            let heap_flags = heap_zero
                | if can_move || entry.locks == 0 {
                    0
                } else {
                    0x10
                };
            resize(&super::HEAP, entry.data, heap_flags, bytes, found)
        };
        if data.is_null() {
            return Err(NOT_ENOUGH_MEMORY);
        }
        entry.data = data;
        Ok(value)
    }
}

macro_rules! memory_exports {
    ($family:ident, $alloc:ident, $free:ident, $lock:ident, $unlock:ident,
     $size:ident, $flags:ident, $handle:ident, $realloc:ident) => {
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $alloc(flags: u32, bytes: usize) -> Handle {
            report(alloc(Family::$family, flags, bytes), 0)
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $free(memory: Handle) -> Handle {
            report(free(memory), memory)
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $lock(memory: Handle) -> *mut c_void {
            report(lock(memory), ptr::null_mut())
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $unlock(memory: Handle) -> i32 {
            report(unlock(Family::$family, memory), 0)
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $size(memory: Handle) -> usize {
            report(size(memory), 0)
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $flags(memory: Handle) -> u32 {
            report(flags(memory), INVALID_FLAGS)
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $handle(memory: *const c_void) -> Handle {
            report(handle(memory), 0)
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $realloc(memory: Handle, bytes: usize, flags: u32) -> Handle {
            report(realloc(Family::$family, memory, bytes, flags), 0)
        }
    };
}

memory_exports!(
    Global,
    GlobalAlloc,
    GlobalFree,
    GlobalLock,
    GlobalUnlock,
    GlobalSize,
    GlobalFlags,
    GlobalHandle,
    GlobalReAlloc
);
memory_exports!(
    Local,
    LocalAlloc,
    LocalFree,
    LocalLock,
    LocalUnlock,
    LocalSize,
    LocalFlags,
    LocalHandle,
    LocalReAlloc
);
