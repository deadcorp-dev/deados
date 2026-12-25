//! A lock for state that several harts change.
use super::hart;
use core::{
    cell::UnsafeCell,
    ops::{Deref, DerefMut},
};
use deados_kernel::executive::OwnerLock;

pub(super) struct Lock<T> {
    held: OwnerLock,
    value: UnsafeCell<T>,
}

// SAFETY: `lock` lends the value to one hart at a time.
unsafe impl<T: Send> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            held: OwnerLock::new(),
            value: UnsafeCell::new(value),
        }
    }

    /// The kernel runs with interrupts masked, so nothing on this hart can
    /// need the lock before its guard is gone.
    pub fn lock(&self) -> Guard<'_, T> {
        self.held.acquire_unless(|| {
            // The holder may wait for this hart to leave an address space.
            hart::answer();
            false
        });
        Guard(self)
    }
}

pub(super) struct Guard<'a, T>(&'a Lock<T>);

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: this guard holds the lock.
        unsafe { &*self.0.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: this guard holds the lock.
        unsafe { &mut *self.0.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        self.0.held.release();
    }
}
