//! Device children with at most one binding slot. External COM
//! references hold the device alive. A binding alone only retains the
//! object, so releasing the device cannot leave a reference cycle.
use super::*;

pub(super) trait Interface {
    const IID: Guid;
    const BLOCKS_RESET: bool = false;
    fn methods() -> &'static [Method];
}

#[repr(C)]
pub(super) struct Child<T> {
    table: *const Method,
    refs: AtomicU32,
    pub(super) device: *mut Device,
    bound: bool,
    pub(super) value: T,
}

impl<T: Interface> Child<T> {
    pub(super) unsafe fn create(
        device: *mut Device,
        value: T,
        bound: bool,
    ) -> Result<*mut Self, i32> {
        unsafe {
            let this = alloc(Layout::new::<Self>()).cast::<Self>();
            if this.is_null() {
                return Err(MEMORY);
            }
            this.write(Self {
                table: T::methods().as_ptr(),
                refs: AtomicU32::new(u32::from(!bound)),
                device,
                bound,
                value,
            });
            // Reset-sensitive children are created and destroyed under
            // the device lock. Like default-pool resources they must be
            // released before Reset can replace the device targets.
            if T::BLOCKS_RESET {
                (*device).defaults += 1;
            }
            if !bound {
                device::add(device);
            }
            Ok(this)
        }
    }

    unsafe fn destroy(this: *mut Self) {
        unsafe {
            if T::BLOCKS_RESET {
                (*(*this).device).defaults -= 1;
            }
            ptr::drop_in_place(this);
            dealloc(this.cast(), Layout::new::<Self>());
        }
    }

    // The device lock protects slot changes and transitions to/from zero
    // external references. Teardown owns the device exclusively.
    pub(super) unsafe fn replace(
        device: *mut Device,
        slot: &mut *mut Self,
        next: *mut Self,
    ) -> i32 {
        unsafe {
            if *slot == next {
                return OK;
            }
            if !next.is_null() {
                if (*next).table != T::methods().as_ptr() || (*next).device != device {
                    return INVALID;
                }
                (*next).bound = true;
            }
            let old = core::mem::replace(slot, next);
            if !old.is_null() {
                (*old).bound = false;
                if (*old).refs.load(Ordering::Acquire) == 0 {
                    Self::destroy(old);
                }
            }
        }
        OK
    }

    pub(super) unsafe fn get(this: *mut Self, out: *mut *mut Self) -> i32 {
        if out.is_null() {
            return INVALID;
        }
        unsafe {
            if !this.is_null() {
                Self::add(this);
            }
            out.write(this);
        }
        OK
    }

    pub(super) unsafe extern "system" fn query(
        this: *mut Self,
        id: *const Guid,
        out: *mut *mut Self,
    ) -> i32 {
        if out.is_null() {
            return POINTER;
        }
        unsafe {
            out.write(ptr::null_mut());
            if id.is_null() || ![UNKNOWN, T::IID].contains(&id.read_unaligned()) {
                return NO_INTERFACE;
            }
            Self::get(this, out)
        }
    }

    pub(super) unsafe extern "system" fn add(this: *mut Self) -> u32 {
        unsafe {
            let old = (*this).refs.fetch_add(1, Ordering::Relaxed);
            if old == 0 {
                device::add((*this).device);
            }
            old + 1
        }
    }

    pub(super) unsafe extern "system" fn release(this: *mut Self) -> u32 {
        unsafe {
            let device = (*this).device;
            let left = {
                let _guard = device::lock(device);
                let n = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
                if n == 0 && !(*this).bound {
                    Self::destroy(this);
                }
                n
            };
            if left == 0 {
                device::release(device);
            }
            left
        }
    }

    pub(super) unsafe extern "system" fn get_device(this: *mut Self, out: *mut *mut Device) -> i32 {
        if out.is_null() {
            return INVALID;
        }
        unsafe {
            device::add((*this).device);
            out.write((*this).device);
        }
        OK
    }
}
