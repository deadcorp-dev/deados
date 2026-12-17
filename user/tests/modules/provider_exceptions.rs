//! AMD64. No executable allocation is needed to exercise a table lookup.
use super::{H, record};
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
#[repr(C)]
struct Pointers {
    record: *mut u32,
    context: *mut u8,
}
type Filter = unsafe extern "system" fn(*mut Pointers) -> i32;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AddVectoredExceptionHandler(first: u32, callback: Filter) -> H;
    fn RemoveVectoredExceptionHandler(id: H) -> u32;
    fn DebugBreak();
    fn RaiseException(code: u32, flags: u32, count: u32, params: H);
    fn RtlAddFunctionTable(ptr: *mut u32, n: u32, base: H) -> u8;
    fn RtlDeleteFunctionTable(ptr: *mut u32) -> u8;
    fn RtlLookupFunctionEntry(pc: H, base: *mut H, history: H) -> *mut u32;
}
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlAddGrowableFunctionTable(
        out: *mut H,
        entries: *mut u32,
        count: u32,
        capacity: u32,
        base: H,
        end: H,
    ) -> u32;
    fn RtlGrowFunctionTable(key: H, count: u32);
    fn RtlDeleteGrowableFunctionTable(key: H);
}
static STEP: AtomicU32 = AtomicU32::new(0);
const TEST: u32 = 0xe1000001;
unsafe extern "system" fn first(p: *mut Pointers) -> i32 {
    if unsafe { *(*p).record } == TEST {
        STEP.store(1, SeqCst)
    }
    0
}
unsafe extern "system" fn last(p: *mut Pointers) -> i32 {
    match unsafe { *(*p).record } {
        TEST => {
            STEP.fetch_add(1, SeqCst);
            -1
        }
        0x80000003 => {
            // AMD64 CONTEXT.Rip is at 248. Resume past the single INT3.
            unsafe { *(*p).context.add(248).cast::<u64>() += 1 };
            STEP.store(3, SeqCst);
            -1
        }
        _ => 0,
    }
}
pub(super) unsafe fn test(mem: H) -> u32 {
    let mut failures = 0;
    let mut check = |tag: &str, ok: bool| {
        record(tag, ok as u32);
        failures += u32::from(!ok)
    };
    unsafe {
        let mut table = [0x100u32, 0x120, 0x200, 0x180, 0x190, 0x200];
        let ptr = table.as_mut_ptr();
        let mut base = 0;
        let added = RtlAddFunctionTable(ptr, 2, mem) != 0;
        check("table-add", added);
        if added {
            check(
                "table-hit",
                RtlLookupFunctionEntry(mem + 0x182, &mut base, 0) == ptr.add(3) && base == mem,
            );
            check(
                "table-gap",
                RtlLookupFunctionEntry(mem + 0x120, &mut base, 0).is_null(),
            );
            check(
                "table-delete",
                RtlDeleteFunctionTable(ptr) != 0
                    && RtlLookupFunctionEntry(mem + 0x182, &mut base, 0).is_null(),
            );
        }
        let mut key = 0;
        let status = RtlAddGrowableFunctionTable(&mut key, ptr, 0, 2, mem, mem + 0x1000);
        check("grow-add", status == 0 && key != 0);
        if status == 0 {
            check(
                "grow-empty",
                RtlLookupFunctionEntry(mem + 0x100, &mut base, 0).is_null(),
            );
            RtlGrowFunctionTable(key, 1);
            check(
                "grow-first",
                RtlLookupFunctionEntry(mem + 0x100, &mut base, 0) == ptr && base == mem,
            );
            check(
                "grow-hidden",
                RtlLookupFunctionEntry(mem + 0x180, &mut base, 0).is_null(),
            );
            RtlGrowFunctionTable(key, 2);
            check(
                "grow-second",
                RtlLookupFunctionEntry(mem + 0x18f, &mut base, 0) == ptr.add(3),
            );
            check(
                "grow-end",
                RtlLookupFunctionEntry(mem + 0x190, &mut base, 0).is_null(),
            );
            RtlDeleteGrowableFunctionTable(key);
            check(
                "grow-delete",
                RtlLookupFunctionEntry(mem + 0x100, &mut base, 0).is_null(),
            );
        }
        let tail = AddVectoredExceptionHandler(0, last);
        let head = AddVectoredExceptionHandler(1, first);
        check("vectored-add", tail != 0 && head != 0);
        if tail != 0 && head != 0 {
            RaiseException(TEST, 0, 0, 0);
            check("vectored-order", STEP.load(SeqCst) == 2);
            check("vectored-remove", RemoveVectoredExceptionHandler(head) != 0);
            DebugBreak();
            check("break", STEP.load(SeqCst) == 3);
            check("vectored-last", RemoveVectoredExceptionHandler(tail) != 0);
        }
    }
    failures
}
