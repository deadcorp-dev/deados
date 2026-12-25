//! Ownership of the shared executive state across processors.
//!
//! One processor, the owner, drives devices and may stop every other one. It
//! waits as long as needed, but only for the critical section in progress:
//! nobody else enters while it waits. Every other processor bounds its own
//! wait and keeps a way to proceed without the lock, so the owner can hold
//! the lock while it waits for those processors.
use core::sync::atomic::{AtomicBool, Ordering::*};

#[derive(Debug, Default)]
pub struct OwnerLock {
    held: AtomicBool,
    owner_waiting: AtomicBool,
}
impl OwnerLock {
    pub const fn new() -> Self {
        Self {
            held: AtomicBool::new(false),
            owner_waiting: AtomicBool::new(false),
        }
    }
    fn enter(&self) -> bool {
        // Read first, so waiting processors share the line.
        !self.held.load(Relaxed)
            && self
                .held
                .compare_exchange_weak(false, true, Acquire, Relaxed)
                .is_ok()
    }
    /// For the single owner processor only.
    pub fn acquire_as_owner(&self) {
        if self.enter() {
            return;
        }
        self.owner_waiting.store(true, Relaxed);
        while !self.enter() {
            core::hint::spin_loop();
        }
        self.owner_waiting.store(false, Relaxed);
    }
    /// Wait until the lock is free or `give_up` returns true.
    pub fn acquire_unless(&self, mut give_up: impl FnMut() -> bool) -> bool {
        loop {
            if !self.owner_waiting.load(Relaxed) && self.enter() {
                return true;
            }
            if give_up() {
                return false;
            }
            core::hint::spin_loop();
        }
    }
    /// For the holder, once it keeps no reference into the protected state.
    pub fn release(&self) {
        debug_assert!(self.held.load(Relaxed));
        self.held.store(false, Release);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use core::sync::atomic::AtomicU64;
    use std::thread;

    struct Shared {
        lock: OwnerLock,
        // Relaxed words that agree only if critical sections never overlap.
        pair: [AtomicU64; 2],
    }
    impl Shared {
        fn add(&self) {
            let value = self.pair[0].load(Relaxed);
            assert_eq!(self.pair[1].load(Relaxed), value);
            self.pair[0].store(value + 1, Relaxed);
            core::hint::spin_loop();
            self.pair[1].store(value + 1, Relaxed);
            self.lock.release();
        }
    }

    #[test]
    fn owner_and_others_never_overlap_and_the_owner_always_enters() {
        const ROUNDS: u64 = 20_000;
        let shared = Shared {
            lock: OwnerLock::new(),
            pair: [const { AtomicU64::new(0) }; 2],
        };
        let others = AtomicU64::new(0);
        let finished = AtomicBool::new(false);
        thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    while !finished.load(Relaxed) {
                        let mut tries = 0;
                        let entered = shared.lock.acquire_unless(|| {
                            tries += 1;
                            tries > 100
                        });
                        if entered {
                            shared.add();
                            others.fetch_add(1, Relaxed);
                        }
                    }
                });
            }
            for _ in 0..ROUNDS {
                shared.lock.acquire_as_owner();
                shared.add();
            }
            finished.store(true, Relaxed);
        });
        let total = ROUNDS + others.load(Relaxed);
        assert_eq!(shared.pair.each_ref().map(|v| v.load(Relaxed)), [total; 2]);
    }

    #[test]
    fn a_busy_lock_is_given_up_and_a_waiting_owner_goes_first() {
        let lock = OwnerLock::new();
        assert!(lock.acquire_unless(|| panic!("free lock")));
        let mut tries = 0;
        assert!(!lock.acquire_unless(|| {
            tries += 1;
            tries == 3
        }));
        assert_eq!(tries, 3);
        // The owner is waiting when the holder leaves.
        lock.owner_waiting.store(true, Relaxed);
        lock.release();
        assert!(!lock.acquire_unless(|| true));
        lock.acquire_as_owner();
        lock.release();
    }
}
