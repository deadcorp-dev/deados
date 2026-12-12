//! KERNEL32 legacy byte and UTF-16 strings.
use core::{ffi::c_void, ptr};
use deados_bindings::{Context, ExceptionRecord};

// Keep caller-buffer reads and writes in the guarded frame. Running the
// accesses themselves under SEH avoids a separate protection check and race.
core::arch::global_asm!(
    include_str!("legacy_strings.S"),
    transfer = sym transfer,
    begin = sym STRING_ACCESS_BEGIN,
    end = sym STRING_ACCESS_END,
    failure = sym STRING_ACCESS_FAILURE,
    handler = sym handle_fault,
    bits = const usize::BITS,
);

unsafe extern "C" {
    /// With a null output, scan only. Otherwise copy through the first NUL or
    /// write one at the last allowed index. On a memory fault, return MAX.
    fn transfer(output: *mut u8, input: *const u8, last: usize, units: usize) -> usize;
    static STRING_ACCESS_BEGIN: u8;
    static STRING_ACCESS_END: u8;
    static STRING_ACCESS_FAILURE: u8;
}

unsafe extern "system" fn handle_fault(
    record: *mut ExceptionRecord,
    _: usize,
    context: *mut Context,
    _: *mut c_void,
) -> i32 {
    let record = unsafe { &*record };
    if record.flags != 0 || !matches!(record.code, 0xc000_0005 | 0xc000_0006 | 0x8000_0001) {
        return 1; // ExceptionContinueSearch
    }

    #[cfg(target_arch = "x86")]
    let ip = unsafe { &mut (*context).eip };
    #[cfg(target_arch = "x86_64")]
    let ip = unsafe { &mut (*context).rip };
    let protected = (&raw const STRING_ACCESS_BEGIN).addr()..(&raw const STRING_ACCESS_END).addr();
    if !protected.contains(&(*ip as usize)) {
        return 1;
    }
    // Resume in the same frame so the common epilogue keeps the ABI and SEH
    // registration balanced. Ordinary exception handlers remain in the chain.
    *ip = (&raw const STRING_ACCESS_FAILURE).addr() as _;
    0 // ExceptionContinueExecution
}

fn scan<T>(string: *const T) -> Option<usize> {
    if string.is_null() {
        return None;
    }
    let count = unsafe {
        transfer(
            ptr::null_mut(),
            string.cast(),
            i32::MAX as usize,
            size_of::<T>(),
        )
    };
    (count != usize::MAX).then_some(count)
}

fn copy<T>(to: *mut T, from: *const T, last: usize) -> bool {
    !to.is_null()
        && !from.is_null()
        && unsafe { transfer(to.cast(), from.cast(), last, size_of::<T>()) } != usize::MAX
}

macro_rules! string_exports {
    ($unit:ty, $len:ident, $cpy:ident, $cpyn:ident, $cat:ident) => {
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $len(string: *const $unit) -> i32 {
            scan(string).map_or(0, |length| length as i32)
        }

        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $cpy(to: *mut $unit, from: *const $unit) -> *mut $unit {
            if copy(to, from, usize::MAX) {
                to
            } else {
                ptr::null_mut()
            }
        }

        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $cpyn(
            to: *mut $unit,
            from: *const $unit,
            capacity: i32,
        ) -> *mut $unit {
            // The observed NT 10 count is unsigned after the zero check.
            if capacity == 0 || copy(to, from, (capacity as u32 - 1) as usize) {
                to
            } else {
                ptr::null_mut()
            }
        }

        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $cat(to: *mut $unit, from: *const $unit) -> *mut $unit {
            if scan(to.cast_const())
                .is_some_and(|count| copy(to.wrapping_add(count), from, usize::MAX))
            {
                to
            } else {
                ptr::null_mut()
            }
        }
    };
}

string_exports!(u8, lstrlenA, lstrcpyA, lstrcpynA, lstrcatA);
string_exports!(u16, lstrlenW, lstrcpyW, lstrcpynW, lstrcatW);
