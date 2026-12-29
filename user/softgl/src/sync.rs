//! Fence names are opaque pointer-sized tokens. The WGL provider serializes
//! calls and resolves display lists before entering these methods. A
//! published object may reference an unfinished GPU batch. Both server
//! waits and later draws use the same ordered device queue.
use crate::stream::{Completion, Fence};
use crate::{Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY, flush_device};
use core::sync::atomic::{AtomicUsize, Ordering};

const GPU_COMMANDS_COMPLETE: u32 = 0x9117;
const ALREADY_SIGNALED: u32 = 0x911a;
const WAIT_FAILED: u32 = 0x911d;
const FLUSH_COMMANDS_BIT: u32 = 1;

// Share groups have disjoint namespaces. Never turn a deleted name into a
// reference to a later fence, including after context destruction.
static NEXT: AtomicUsize = AtomicUsize::new(1);

impl Context {
    pub fn finish_commands(&mut self) -> bool {
        if !self.outside() {
            return false;
        }
        if !flush_device() {
            self.error(INVALID_OPERATION);
            return false;
        }
        true
    }

    pub fn fence_sync(&mut self, condition: u32, flags: u32) -> usize {
        self.fence_sync_with(condition, flags, || Ok(None))
    }

    pub fn fence_sync_with(
        &mut self,
        condition: u32,
        flags: u32,
        capture: impl FnOnce() -> Result<Option<Fence>, ()>,
    ) -> usize {
        if !self.outside() {
            return 0;
        }
        if condition != GPU_COMMANDS_COMPLETE {
            self.error(INVALID_ENUM);
            return 0;
        }
        if flags != 0 {
            self.error(INVALID_VALUE);
            return 0;
        }
        if self.fences.try_reserve(1).is_err() {
            self.error(OUT_OF_MEMORY);
            return 0;
        }
        if !self.finish_commands() {
            return 0;
        }
        let Ok(fence) = capture() else {
            self.error(INVALID_OPERATION);
            return 0;
        };
        let Ok(name) =
            NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        else {
            self.error(OUT_OF_MEMORY);
            return 0;
        };
        self.fences.push((name, fence));
        name
    }

    pub fn is_sync(&mut self, name: usize) -> bool {
        self.outside() && self.fences.binary_search_by_key(&name, |f| f.0).is_ok()
    }

    fn sync_index(&mut self, name: usize) -> Option<usize> {
        if !self.outside() {
            return None;
        }
        self.fences
            .binary_search_by_key(&name, |f| f.0)
            .map_err(|_| self.error(INVALID_VALUE))
            .ok()
    }

    pub fn delete_sync(&mut self, name: usize) {
        if name == 0 {
            self.outside();
        } else if let Some(i) = self.sync_index(name) {
            self.fences.remove(i);
        }
    }

    fn completion(&mut self, i: usize, timeout: u64) -> Option<Completion> {
        let Some(fence) = self.fences[i].1 else {
            return Some(Completion::Ready);
        };
        let Ok(state) = fence.wait(timeout) else {
            self.error(INVALID_OPERATION);
            return None;
        };
        if state != Completion::Pending {
            self.fences[i].1 = None;
        }
        Some(state)
    }

    pub fn client_wait_sync(&mut self, name: usize, flags: u32, timeout: u64) -> u32 {
        let Some(i) = self.sync_index(name) else {
            return WAIT_FAILED;
        };
        if flags & !FLUSH_COMMANDS_BIT != 0 {
            self.error(INVALID_VALUE);
            return WAIT_FAILED;
        }
        // Fence insertion already flushed the recorder, even without
        // SYNC_FLUSH_COMMANDS_BIT. A zero timeout never suspends the caller.
        match self.completion(i, timeout) {
            Some(Completion::Ready) => ALREADY_SIGNALED,
            Some(Completion::Pending) => 0x911b,
            Some(Completion::Satisfied) => 0x911c,
            None => WAIT_FAILED,
        }
    }

    pub fn wait_sync(&mut self, name: usize, flags: u32, timeout: u64) {
        if self.sync_index(name).is_some() && (flags != 0 || timeout != u64::MAX) {
            self.error(INVALID_VALUE);
        }
    }

    pub fn sync_value(&mut self, name: usize, property: u32, size: i32) -> Option<i32> {
        let i = self.sync_index(name)?;
        if size < 0 {
            self.error(INVALID_VALUE);
            return None;
        }
        match property {
            0x9112 => Some(0x9116), // OBJECT_TYPE = SYNC_FENCE
            0x9113 => Some(GPU_COMMANDS_COMPLETE as i32),
            0x9114 => Some(if self.completion(i, 0)? == Completion::Pending {
                0x9118
            } else {
                0x9119
            }),
            0x9115 => Some(0),
            _ => {
                self.error(INVALID_ENUM);
                None
            }
        }
    }
}
