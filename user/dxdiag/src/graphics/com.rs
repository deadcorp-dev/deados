//! Owned Direct3D and DXGI interfaces.
use super::TestResult;
use alloc::format;
use win32::Handle;

pub(super) struct Com(pub(super) Handle);
impl Com {
    pub(super) fn new(ptr: Handle) -> TestResult<Self> {
        if ptr.is_null() {
            Err("Missing Direct3D interface".into())
        } else {
            Ok(Self(ptr))
        }
    }
}

// Callers must supply the signature of the specified interface slot. The
// owning Com keeps the interface alive until the call has returned.
macro_rules! method {
    ($obj:expr, $slot:expr, ($($arg:ty),*) -> $ret:ty) => {{
        let table = *$obj.0.cast::<*const *const core::ffi::c_void>();
        core::mem::transmute::<*const core::ffi::c_void,unsafe extern "system" fn(Handle,$($arg),*) -> $ret>(*table.add($slot))
    }};
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            method!(self,2,()->u32)(self.0);
        }
    }
}

pub(super) fn check(stage: &str, hr: i32) -> TestResult<()> {
    if hr == 0 {
        Ok(())
    } else {
        Err(format!("{stage} (0x{hr:08X})"))
    }
}
