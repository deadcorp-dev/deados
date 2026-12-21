//! Optional UTF-16, module and handle ownership helpers.
use alloc::{string::String, vec::Vec};
use core::{ffi::CStr, ptr::null_mut, slice};
use crate::*;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn string(units: &[u16]) -> String {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// # Safety
/// `ptr` must point to a readable, NUL-terminated UTF-16 string that
/// remains live for the lifetime of the returned slice.
pub unsafe fn units<'a>(ptr: *const u16) -> &'a [u16] {
    if ptr.is_null() {
        return &[];
    }
    let mut length = 0;
    while unsafe { ptr.add(length).read() } != 0 {
        length += 1;
    }
    unsafe { slice::from_raw_parts(ptr, length) }
}

/// Owns a kernel handle returned by a Win32 call.
pub struct OwnedHandle(Handle);

impl OwnedHandle {
    /// # Safety
    /// The caller transfers ownership of a closable handle or an error sentinel.
    pub unsafe fn new(handle: Handle) -> Option<Self> {
        // Construct only for valid handles. Dropping a rejected temporary
        // would call CloseHandle and overwrite the original last error.
        (!handle.is_null() && handle as isize != -1).then(|| Self(handle))
    }

    pub fn raw(&self) -> Handle {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Optional Windows system DLL, resolved without a static PE dependency.
pub struct Library(Handle);

impl Library {
    pub fn system(name: &str) -> Option<Self> {
        const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;
        let name = wide(name);
        let module =
            unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        (!module.is_null()).then_some(Self(module))
    }

    pub fn symbol(&self, name: &CStr) -> *const core::ffi::c_void {
        unsafe { GetProcAddress(self.0, name.as_ptr().cast()) }
    }

    /// # Safety
    /// `F` must be the exact function pointer type of the named export. The
    /// function pointer must be used only while this library remains loaded.
    pub unsafe fn function<F: Copy>(&self, name: &CStr) -> Option<F> {
        let address = self.symbol(name);
        assert_eq!(size_of::<F>(), size_of_val(&address));
        if address.is_null() {
            None
        } else {
            Some(unsafe { core::mem::transmute_copy(&address) })
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.0) };
    }
}
