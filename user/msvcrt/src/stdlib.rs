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
#[inline(always)]
unsafe fn swap_elem(a: *mut u8, b: *mut u8, width: usize) {
    if a == b {
        return;
    }
    unsafe {
        if width == 8 && ((a as usize | b as usize) & 7) == 0 {
            let pa = a.cast::<u64>();
            let pb = b.cast::<u64>();
            let t = *pa;
            *pa = *pb;
            *pb = t;
        } else if width == 4 && ((a as usize | b as usize) & 3) == 0 {
            let pa = a.cast::<u32>();
            let pb = b.cast::<u32>();
            let t = *pa;
            *pa = *pb;
            *pb = t;
        } else {
            ptr::swap_nonoverlapping(a, b, width);
        }
    }
}

unsafe fn heapsort_range(base: *mut u8, count: usize, width: usize, compare: Compare) {
    let at = |i: usize| unsafe { base.add(i * width) };
    let sift = |mut root: usize, end: usize| unsafe {
        while root < end / 2 {
            let mut child = root * 2 + 1;
            if child + 1 < end && compare(at(child), at(child + 1)) < 0 {
                child += 1;
            }
            if compare(at(root), at(child)) >= 0 {
                break;
            }
            swap_elem(at(root), at(child), width);
            root = child;
        }
    };
    for root in (0..count / 2).rev() {
        sift(root, count);
    }
    for end in (1..count).rev() {
        unsafe { swap_elem(at(0), at(end), width) };
        sift(0, end);
    }
}

unsafe fn insertion_sort(base: *mut u8, count: usize, width: usize, compare: Compare) {
    for i in 1..count {
        let mut j = i;
        while j > 0 {
            unsafe {
                let prev = base.add((j - 1) * width);
                let cur = base.add(j * width);
                if compare(cur, prev) >= 0 {
                    break;
                }
                swap_elem(prev, cur, width);
            }
            j -= 1;
        }
    }
}

// In-place introsort (median-of-3 quicksort with heapsort fallback and
// insertion sort for small runs) keeps the C comparator on real array elements
// with zero heap allocations and guaranteed O(N log N) worst-case time.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qsort(
    mut base: *mut u8,
    mut count: usize,
    width: usize,
    compare: Compare,
) {
    if count < 2 {
        return;
    }
    if width == 0 || base.is_null() || count.checked_mul(width).is_none() {
        errno(22);
        return;
    }
    let mut stack = [(ptr::null_mut::<u8>(), 0usize, 0u32); 64];
    let mut sp = 0usize;
    let mut depth = 2 * (usize::BITS - count.leading_zeros());
    loop {
        if count <= 16 {
            unsafe { insertion_sort(base, count, width, compare) };
        } else if depth == 0 {
            unsafe { heapsort_range(base, count, width, compare) };
        } else {
            depth -= 1;
            unsafe {
                let mid = count / 2;
                let p0 = base;
                let pm = base.add(mid * width);
                let pl = base.add((count - 1) * width);
                if compare(pm, p0) < 0 {
                    swap_elem(pm, p0, width);
                }
                if compare(pl, pm) < 0 {
                    swap_elem(pl, pm, width);
                    if compare(pm, p0) < 0 {
                        swap_elem(pm, p0, width);
                    }
                }
                let pivot_idx = count - 2;
                let pivot = base.add(pivot_idx * width);
                swap_elem(pm, pivot, width);
                let mut i = 1usize;
                let mut j = pivot_idx;
                loop {
                    while i < pivot_idx && compare(base.add(i * width), pivot) < 0 {
                        i += 1;
                    }
                    loop {
                        j -= 1;
                        if j <= i || compare(base.add(j * width), pivot) <= 0 {
                            break;
                        }
                    }
                    if i >= j {
                        break;
                    }
                    swap_elem(base.add(i * width), base.add(j * width), width);
                    i += 1;
                }
                swap_elem(base.add(i * width), pivot, width);
                let left_n = i;
                let right_n = count - i - 1;
                let right_base = base.add((i + 1) * width);
                if left_n > right_n {
                    if left_n > 1 {
                        stack[sp] = (base, left_n, depth);
                        sp += 1;
                    }
                    base = right_base;
                    count = right_n;
                } else {
                    if right_n > 1 {
                        stack[sp] = (right_base, right_n, depth);
                        sp += 1;
                    }
                    count = left_n;
                }
                continue;
            }
        }
        if sp == 0 {
            break;
        }
        sp -= 1;
        let (nb, nc, nd) = stack[sp];
        base = nb;
        count = nc;
        depth = nd;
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
