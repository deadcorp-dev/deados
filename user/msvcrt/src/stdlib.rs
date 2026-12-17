//! C allocations use the same process heap as the other CRT-owned buffers.
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicU32, Ordering},
};
use deados_bindings::{GetProcessHeap, HeapAlloc, HeapFree, HeapReAlloc};

pub(crate) fn errno(code: i32) {
    unsafe { crate::_errno().write(code) }
}
fn allocation(p: *mut c_void) -> *mut c_void {
    if p.is_null() {
        errno(12)
    }
    p
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn malloc(n: usize) -> *mut c_void {
    allocation(unsafe { HeapAlloc(GetProcessHeap(), 0, n.max(1)) })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn calloc(n: usize, width: usize) -> *mut c_void {
    let Some(bytes) = n.checked_mul(width) else {
        return allocation(ptr::null_mut());
    };
    allocation(unsafe { HeapAlloc(GetProcessHeap(), 8, bytes.max(1)) })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(p: *mut c_void) {
    if !p.is_null() {
        unsafe {
            HeapFree(GetProcessHeap(), 0, p);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn realloc(p: *mut c_void, n: usize) -> *mut c_void {
    if p.is_null() {
        return unsafe { malloc(n) };
    }
    if n == 0 {
        unsafe { free(p) };
        return ptr::null_mut();
    }
    allocation(unsafe { HeapReAlloc(GetProcessHeap(), 0, p, n) })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strdup(s: *const u8) -> *mut u8 {
    if s.is_null() {
        return ptr::null_mut();
    }
    unsafe {
        let n = crate::strlen(s.cast()) + 1;
        let p = malloc(n).cast::<u8>();
        if !p.is_null() {
            ptr::copy_nonoverlapping(s, p, n)
        }
        p
    }
}

type Compare = unsafe extern "C" fn(*const u8, *const u8) -> i32;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bsearch(
    key: *const u8,
    base: *const u8,
    count: usize,
    width: usize,
    compare: Compare,
) -> *mut u8 {
    if width == 0 || count.checked_mul(width).is_none() {
        errno(22);
        return ptr::null_mut();
    }
    let (mut lo, mut hi) = (0, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let p = unsafe { base.add(mid * width) };
        match unsafe { compare(key, p) }.cmp(&0) {
            core::cmp::Ordering::Equal => return p.cast_mut(),
            core::cmp::Ordering::Less => hi = mid,
            _ => lo = mid + 1,
        }
    }
    ptr::null_mut()
}
// In-place heapsort keeps the C comparator on real elements in the input array.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qsort(base: *mut u8, count: usize, width: usize, compare: Compare) {
    if count < 2 {
        return;
    }
    if width == 0 || base.is_null() || count.checked_mul(width).is_none() {
        errno(22);
        return;
    }
    let at = |i: usize| unsafe { base.add(i * width) };
    let swap = |a, b| unsafe { ptr::swap_nonoverlapping(at(a), at(b), width) };
    let less = |a, b| unsafe { compare(at(a), at(b)) < 0 };
    let sift = |mut root: usize, end: usize| {
        while root < end / 2 {
            let mut child = root * 2 + 1;
            if child + 1 < end && less(child, child + 1) {
                child += 1
            }
            if !less(root, child) {
                break;
            }
            swap(root, child);
            root = child;
        }
    };
    for root in (0..count / 2).rev() {
        sift(root, count)
    }
    for end in (1..count).rev() {
        swap(0, end);
        sift(0, end)
    }
}

// Legacy MSVCRT generator for the single-thread CRT profile.
static SEED: AtomicU32 = AtomicU32::new(1);
#[unsafe(no_mangle)]
pub extern "C" fn srand(seed: u32) {
    SEED.store(seed, Ordering::Relaxed)
}
#[unsafe(no_mangle)]
pub extern "C" fn rand() -> i32 {
    let advance = |x: u32| x.wrapping_mul(214013).wrapping_add(2531011);
    let old = SEED
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |x| Some(advance(x)))
        .unwrap();
    ((advance(old) >> 16) & 32767) as i32
}
