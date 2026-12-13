//! Shared WinMM callback routing and buffer identity checks.
use crate::Handle;
use core::sync::atomic::{AtomicUsize, Ordering};

pub(super) const BAD_DEVICE: u32 = 2;
pub(super) const ALLOCATED: u32 = 4;
pub(super) const INVALID_HANDLE: u32 = 5;
pub(super) const UNSUPPORTED: u32 = 8;
pub(super) const INVALID: u32 = 11;
pub(super) const PREPARED: u32 = 2;
pub(super) const DONE: u32 = 1;
pub(super) const LIMIT: usize = 64;

#[derive(Clone, Copy)]
pub(super) struct Callback {
    pub id: Handle,
    mode: u32,
    target: usize,
    user: usize,
}
impl Callback {
    pub const EMPTY: Self = Self {
        id: 0,
        mode: 0,
        target: 0,
        user: 0,
    };
    pub fn new(flags: u32, target: usize, user: usize) -> Result<Self, u32> {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let mode = (flags >> 16) & 7;
        if !matches!(mode, 0 | 1 | 3 | 5) {
            return Err(UNSUPPORTED);
        }
        if mode != 0 && target == 0 {
            return Err(INVALID);
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        if id == 0 {
            return Err(4);
        }
        Ok(Self {
            id,
            mode,
            target,
            user,
        })
    }
    pub unsafe fn notify(self, message: u32, param: usize, time: usize) {
        unsafe {
            match self.mode {
                1 => {
                    crate::PostMessageW(self.target, message, self.id, param as isize);
                }
                3 => {
                    let f: unsafe extern "system" fn(Handle, u32, usize, usize, usize) =
                        core::mem::transmute(self.target);
                    f(self.id, message, self.user, param, time);
                }
                5 => {
                    crate::SetEvent(self.target);
                }
                _ => (),
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Headers {
    pub list: [usize; LIMIT],
    pub len: usize,
}
impl Headers {
    pub const EMPTY: Self = Self {
        list: [0; LIMIT],
        len: 0,
    };
    pub fn contains(&self, address: usize) -> bool {
        self.list[..self.len].contains(&address)
    }
    pub fn add(&mut self, address: usize) -> bool {
        if self.len == LIMIT {
            return false;
        }
        self.list[self.len] = address;
        self.len += 1;
        true
    }
    pub fn remove(&mut self, address: usize) {
        if let Some(i) = self.list[..self.len].iter().position(|v| *v == address) {
            self.list.copy_within(i + 1..self.len, i);
            self.len -= 1;
        }
    }
    pub fn first(&self) -> Option<usize> {
        self.list[..self.len].first().copied()
    }
    pub fn pop(&mut self) -> Option<usize> {
        let id = self.first()?;
        self.remove(id);
        Some(id)
    }
}
