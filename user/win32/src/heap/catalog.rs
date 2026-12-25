//! Heap handles identify stable slots. Only a slot's owner can follow or
//! mutate its segment list. The public lock participates in the same recursion
//! count as HeapAlloc and the inspection APIs. A contended lock spins briefly,
//! then waits on its owner word, so a waiting thread never holds the CPU that
//! the owner needs to finish.
use super::*;
use core::cell::UnsafeCell;
use core::sync::atomic::AtomicUsize;
use deados_abi as abi;

/// Brief contention resolves while spinning; longer holds wait.
const SPINS: usize = 64;

pub(super) const BINS: usize = 64;

pub(super) struct HeapState {
    pub(super) free_mask: u64,
    pub(super) bins: [usize; BINS],
    pub(super) segments: usize,
    pub(super) last_seg_base: usize,
    pub(super) last_seg_end: usize,
    pub(super) last_seg_first: usize,
}

impl HeapState {
    const fn new() -> Self {
        Self {
            free_mask: 0,
            bins: [0; BINS],
            segments: 0,
            last_seg_base: 0,
            last_seg_end: 0,
            last_seg_first: 0,
        }
    }

    pub(super) fn reset(&mut self) {
        self.free_mask = 0;
        self.bins = [0; BINS];
        self.segments = 0;
        self.last_seg_base = 0;
        self.last_seg_end = 0;
        self.last_seg_first = 0;
    }
}

#[repr(align(16))]
pub(super) struct Heap {
    pub(super) first: AtomicUsize,
    pub(super) cookie: usize,
    pub(super) fixed: AtomicBool,
    pub(super) generate_exceptions: AtomicBool,
    live: AtomicBool,
    owner: AtomicUsize,
    depth: AtomicUsize,
    waiters: AtomicUsize,
    /// Guarded exclusively by `owner`/`depth` (only accessed while `Guard` is held).
    state: UnsafeCell<HeapState>,
}

// SAFETY: Every access to `state` is serialized by the `owner` lock acquired via `Guard`.
unsafe impl Sync for Heap {}

impl Heap {
    const fn new(live: bool) -> Self {
        Self {
            first: AtomicUsize::new(0),
            cookie: COOKIE,
            fixed: AtomicBool::new(false),
            generate_exceptions: AtomicBool::new(false),
            live: AtomicBool::new(live),
            owner: AtomicUsize::new(0),
            depth: AtomicUsize::new(0),
            waiters: AtomicUsize::new(0),
            state: UnsafeCell::new(HeapState::new()),
        }
    }

    #[inline(always)]
    pub(super) unsafe fn state_mut(&self) -> &mut HeapState {
        unsafe { &mut *self.state.get() }
    }

    #[inline(always)]
    fn id(&self) -> Handle {
        ptr::from_ref(self).addr()
    }

    #[inline(always)]
    fn try_enter(&'static self, id: usize) -> Option<Guard> {
        if id == 0 {
            return None;
        }
        if let Err(other) = self
            .owner
            .compare_exchange(0, id, Ordering::Acquire, Ordering::Relaxed)
        {
            if other != id {
                return None;
            }
        }
        // Only the thread owning `self.owner == id` reads or mutates `depth`,
        // avoiding a redundant `lock` prefix on every alloc/free.
        let depth = self.depth.load(Ordering::Relaxed);
        self.depth.store(depth + 1, Ordering::Relaxed);
        Some(Guard(self, id))
    }

    #[inline(always)]
    fn leave_with_id(&self, id: usize) -> bool {
        if id == 0 || self.owner.load(Ordering::Relaxed) != id {
            return false;
        }
        let depth = self.depth.load(Ordering::Relaxed);
        let next = depth - 1;
        self.depth.store(next, Ordering::Relaxed);
        if next == 0 {
            self.owner.store(0, Ordering::SeqCst);
            if self.waiters.load(Ordering::SeqCst) != 0 {
                let owner = (&raw const self.owner) as u64;
                unsafe { ntdll::invoke(abi::ADDRESS_WAKE_SERVICE, owner, 0, 0, 0, 0, 0) };
            }
        }
        true
    }

    fn leave(&self) -> bool {
        let id = unsafe { crate::GetCurrentThreadId() } as usize;
        self.leave_with_id(id)
    }

    /// Sleep until the owner word may have changed from a nonzero owner.
    /// The wait service compares the word itself, so a release between the
    /// load and the wait returns at once. Last error is left untouched.
    #[cold]
    fn wait(&self) {
        self.waiters.fetch_add(1, Ordering::SeqCst);
        let owner = self.owner.load(Ordering::SeqCst);
        if owner != 0 {
            let address = (&raw const self.owner) as u64;
            let compare = (&raw const owner) as u64;
            let size = size_of::<usize>() as u64;
            unsafe {
                ntdll::invoke(
                    abi::ADDRESS_WAIT_SERVICE,
                    address,
                    compare,
                    size,
                    u64::from(u32::MAX),
                    0,
                    0,
                )
            };
        }
        self.waiters.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) static HEAP: Heap = Heap::new(true);
static PRIVATE: [Heap; 32] = [const { Heap::new(false) }; 32];

#[inline(always)]
pub(super) fn handle() -> Handle {
    HEAP.id()
}

#[cold]
#[inline(never)]
fn slot_private(h: Handle) -> Option<&'static Heap> {
    let base = PRIVATE.as_ptr().addr();
    let stride = size_of::<Heap>();
    let offset = h.checked_sub(base)?;
    if offset < PRIVATE.len() * stride && offset % stride == 0 {
        Some(&PRIVATE[offset / stride])
    } else {
        None
    }
}

#[inline(always)]
fn slot(h: Handle) -> Option<&'static Heap> {
    if h == handle() {
        Some(&HEAP)
    } else {
        slot_private(h)
    }
}

pub(super) fn valid(h: Handle) -> bool {
    slot(h).is_some_and(|p| p.live.load(Ordering::Acquire))
}

pub(super) struct Guard(pub(super) &'static Heap, usize);

impl Guard {
    #[inline(always)]
    pub(super) fn lock(h: Handle) -> Option<Self> {
        let p = slot(h)?;
        let id = unsafe { crate::GetCurrentThreadId() } as usize;
        if id == 0 {
            return None;
        }
        let mut spins = 0;
        while p.live.load(Ordering::Acquire) {
            if let Some(guard) = p.try_enter(id) {
                return p.live.load(Ordering::Acquire).then_some(guard);
            }
            if spins < SPINS {
                spins += 1;
                core::hint::spin_loop();
            } else {
                p.wait();
            }
        }
        None
    }

    pub(super) fn enter() -> Self {
        Self::lock(handle()).unwrap()
    }
}

impl Drop for Guard {
    #[inline(always)]
    fn drop(&mut self) {
        self.0.leave_with_id(self.1);
    }
}

fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapCreate(flags: u32, initial: usize, maximum: usize) -> Handle {
    if flags & !(1 | super::GENERATE_EXCEPTIONS) != 0 {
        return fail(50) as Handle;
    }
    if maximum != 0 && initial > maximum {
        return fail(87) as Handle;
    }
    let Some(bytes) = initial
        .max(maximum)
        .max(1)
        .checked_add(4095)
        .map(|v| v & !4095)
    else {
        return fail(8) as Handle;
    };
    let tid = unsafe { crate::GetCurrentThreadId() } as usize;
    for heap in &PRIVATE {
        if heap.live.load(Ordering::Acquire) {
            continue;
        }
        let Some(_guard) = heap.try_enter(tid) else {
            continue;
        };
        if heap.live.load(Ordering::Acquire) {
            continue;
        }
        let Some((base, len)) = allocate_heap_region(bytes) else {
            return fail(8) as Handle;
        };
        let address = base.addr();
        let first_off = first_block_offset(len);
        if len < first_off + HEADER + 16 {
            unsafe { VirtualFree(base, 0, 0x8000) };
            return fail(8) as Handle;
        }
        unsafe {
            let st = heap.state_mut();
            st.reset();
            (base as *mut Segment).write(Segment {
                bytes: len,
                next: 0,
                cookie: COOKIE ^ address,
                first_block: first_off,
            });
            let first_addr = address + first_off;
            let total = len - first_off;
            bitmap_set(address, first_off, first_addr);
            write_block(first_addr, total, 0, 0, false);
            free_push(st, first_addr, total);
            st.segments = 1;
            st.last_seg_base = address;
            st.last_seg_end = address + len;
            st.last_seg_first = first_off;
        }
        heap.first.store(address, Ordering::Relaxed);
        heap.fixed.store(maximum != 0, Ordering::Relaxed);
        heap.generate_exceptions
            .store(flags & super::GENERATE_EXCEPTIONS != 0, Ordering::Relaxed);
        heap.live.store(true, Ordering::Release);
        return heap.id();
    }
    fail(8) as Handle
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapDestroy(heap: Handle) -> i32 {
    if heap == handle() {
        return fail(87);
    }
    let Some(guard) = Guard::lock(heap) else {
        return fail(87);
    };
    let p = guard.0;
    if p.depth.load(Ordering::Relaxed) != 1 {
        return fail(170);
    }
    loop {
        let address = p.first.load(Ordering::Relaxed);
        if address == 0 {
            break;
        }
        let Some(region) = (unsafe { segment(address) }) else {
            return fail(13);
        };
        if unsafe { VirtualFree(address as *mut _, 0, 0x8000) } == 0 {
            return 0;
        }
        p.first.store(region.next, Ordering::Relaxed);
    }
    unsafe { p.state_mut().reset() };
    p.live.store(false, Ordering::Release);
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapLock(heap: Handle) -> i32 {
    let Some(guard) = Guard::lock(heap) else {
        return fail(87);
    };
    core::mem::forget(guard);
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapUnlock(heap: Handle) -> i32 {
    if slot(heap).is_some_and(Heap::leave) {
        1
    } else {
        fail(158)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessHeaps(count: u32, handles: *mut Handle) -> u32 {
    let mut list = [0; 33];
    list[0] = unsafe { GetProcessHeap() };
    let mut used = 1;
    for heap in &PRIVATE {
        if heap.live.load(Ordering::Acquire) {
            list[used] = heap.id();
            used += 1
        }
    }
    if count as usize >= used {
        if handles.is_null() {
            return fail(87) as u32;
        }
        unsafe { ptr::copy_nonoverlapping(list.as_ptr(), handles, used) };
    }
    used as u32
}
