//! Verify last-error preservation and a dynamically resolved SIZE_T byte count.
use super::{GetLastError, H, record};
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn IsValidLocaleName(name: *const u16) -> i32;
    fn SetLastError(code: u32);
    fn CreateThread(
        sa: H,
        size: H,
        start: extern "system" fn(H) -> u32,
        arg: H,
        flags: u32,
        id: *mut u32,
    ) -> H;
    fn AcquireSRWLockExclusive(lock: *mut H);
    fn AcquireSRWLockShared(lock: *mut H);
    fn ReleaseSRWLockExclusive(lock: *mut H);
    fn ReleaseSRWLockShared(lock: *mut H);
    fn FlsAlloc(callback: H) -> u32;
    fn FlsGetValue2(index: u32) -> H;
    fn FlsSetValue(index: u32, value: H) -> i32;
    fn FlsFree(index: u32) -> i32;
    fn LoadLibraryExW(name: *const u16, file: H, flags: u32) -> H;
    fn GetModuleHandleW(name: *const u16) -> H;
    fn LoadLibraryA(name: *const u8) -> H;
    fn GetProcAddress(module: H, name: *const u8) -> H;
    fn FreeLibrary(module: H) -> i32;
}
type Callback = unsafe extern "system" fn(H, u32, H);
#[repr(C)]
pub struct Directory {
    start: *const u8,
    end: *const u8,
    index: *mut u32,
    callbacks: *const Option<Callback>,
    zero: u32,
    flags: u32,
}
const _: () = assert!(size_of::<Directory>() == 4 * size_of::<usize>() + 8);
static mut INDEX: u32 = 0;
static INITIAL: u8 = 1;
static CALLBACKS: [Option<Callback>; 2] = [Some(attach), None];
#[unsafe(no_mangle)]
pub static mut _tls_used: Directory = Directory {
    start: &INITIAL,
    end: (&INITIAL as *const u8).wrapping_add(1),
    index: &raw mut INDEX,
    callbacks: CALLBACKS.as_ptr(),
    zero: 0,
    flags: 0,
};

use core::sync::atomic::{AtomicU32, Ordering};
static OBSERVED: AtomicU32 = AtomicU32::new(0);
unsafe fn lock_state() -> u32 {
    unsafe {
        let peb: H;
        let tid: H;
        core::arch::asm!("mov {}, gs:[0x60]","mov {}, gs:[0x48]",out(reg) peb,out(reg) tid,options(nostack,readonly,preserves_flags));
        let lock = ((peb + 0x110) as *const H).read();
        if lock == 0 || tid == 0 {
            return 0;
        }
        let owner = ((lock + 16) as *const H).read_volatile();
        if owner == 0 {
            1
        } else if owner == tid {
            2
        } else {
            4
        }
    }
}
unsafe extern "system" fn attach(_: H, reason: u32, _: H) {
    if (1..=3).contains(&reason) {
        OBSERVED.fetch_or(unsafe { lock_state() } << (4 * reason), Ordering::Relaxed);
    }
}

// Published AMD64 PEB/LDR prefixes. Check circular links, executable
// identity, path and module membership without assuming fixed addresses.
unsafe fn lists(required: H) -> bool {
    unsafe {
        let peb: H;
        core::arch::asm!("mov {}, gs:[0x60]",out(reg) peb,options(nostack,readonly,preserves_flags));
        let word = |a: H| (a as *const H).read_unaligned();
        let base = word(peb + 0x10);
        let ldr = word(peb + 0x18);
        if base == 0 || ldr == 0 {
            return false;
        }
        let mut modules = [0usize; 256];
        let mut bytes = 0;
        if super::K32EnumProcessModules(H::MAX, modules.as_mut_ptr(), 2048, &mut bytes) == 0
            || bytes > 2048
            || bytes % 8 != 0
        {
            return false;
        }
        let live = &modules[..bytes as usize / 8];
        if live.first() != Some(&base) {
            return false;
        }
        for lane in 0..3 {
            let head = ldr + 0x10 + lane * 16;
            let mut last = head;
            let mut node = word(head);
            let mut seen = [false; 256];
            let mut count = 0;
            while node != head {
                if node < 0x10000 || count >= live.len() || word(node + 8) != last {
                    return false;
                }
                let record = node - lane * 16;
                let image = word(record + 0x30);
                let Some(i) = live.iter().position(|&b| b == image) else {
                    return false;
                };
                if seen[i] || (lane == 2 && image == base) {
                    return false;
                }
                if lane < 2 && count == 0 {
                    let mut path = [0u16; 512];
                    let len = super::GetModuleFileNameW(0, path.as_mut_ptr(), 512) as usize;
                    if image != base
                        || len == 0
                        || len >= 512
                        || (record.wrapping_add(0x48) as *const u16).read() as usize != len * 2
                    {
                        return false;
                    }
                    let ptr = word(record + 0x50) as *const u16;
                    if ptr.is_null() || core::slice::from_raw_parts(ptr, len) != &path[..len] {
                        return false;
                    }
                }
                seen[i] = true;
                last = node;
                node = word(node);
                count += 1;
            }
            if word(head + 8) != last || (lane < 2 && count != live.len()) {
                return false;
            }
            if required != 0
                && !live
                    .iter()
                    .enumerate()
                    .any(|(i, &b)| b == required && seen[i])
            {
                return false;
            }
        }
        true
    }
}

pub unsafe fn test() -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        use super::w;
        SetLastError(4242);
        check!(
            "locale.installed",
            IsValidLocaleName(w(b"EN-us\0").as_ptr()) != 0
                && IsValidLocaleName(w(b"en\0").as_ptr()) != 0
                && IsValidLocaleName(w(b"\0").as_ptr()) != 0
        );
        SetLastError(4242);
        check!(
            "locale.selectors",
            IsValidLocaleName(core::ptr::null()) == 0
                && IsValidLocaleName(w(b"!x-sys-default-locale\0").as_ptr()) == 0
                && IsValidLocaleName(w(b"abc~\0").as_ptr()) == 0
                && GetLastError() == 4242
        );
        let index = FlsAlloc(0);
        check!(
            "fls2.set",
            index != u32::MAX && FlsSetValue(index, 123) != 0
        );
        SetLastError(4242);
        check!(
            "fls2.get",
            FlsGetValue2(index) == 123 && GetLastError() == 4242
        );
        SetLastError(4242);
        check!(
            "fls2.invalid",
            FlsGetValue2(u32::MAX) == 0 && GetLastError() == 4242
        );
        check!("fls2.free", FlsFree(index) != 0);
        let observed = OBSERVED.load(Ordering::Relaxed);
        record("ldr.observed", observed);
        check!("ldr.lock", observed == 0x2210 && lock_state() != 2);
        check!("ldr.before", lists(0));
        let module = LoadLibraryA(c"bcryptprimitives.dll".as_ptr().cast());
        let addr = if module != 0 {
            GetProcAddress(module, c"ProcessPrng".as_ptr().cast())
        } else {
            0
        };
        check!("prng.resolve", addr != 0);
        check!("ldr.loaded", lists(module));
        if addr != 0 {
            let generate: unsafe extern "system" fn(*mut u8, usize) -> i32 =
                core::mem::transmute(addr);
            let mut bytes = [0x55u8; 259];
            check!(
                "prng.empty",
                generate(bytes.as_mut_ptr(), 0) != 0 && bytes[0] == 0x55
            );
            check!(
                "prng.fill",
                generate(bytes.as_mut_ptr().add(1), 257) != 0
                    && bytes[0] == 0x55
                    && bytes[258] == 0x55
                    && bytes[1..258].iter().any(|b| *b != 0x55)
            );
        }
        check!("prng.free", module != 0 && FreeLibrary(module) != 0);
        let name = w(b"dwrite.dll\0");
        let dw = LoadLibraryExW(name.as_ptr(), 0, 0x1000);
        check!(
            "load.default.resolve",
            dw != 0 && GetProcAddress(dw, c"DWriteCreateFactory".as_ptr().cast()) != 0
        );
        if dw != 0 {
            let again = LoadLibraryExW(name.as_ptr(), 0, 0x1000);
            check!(
                "load.default.retain",
                again == dw && FreeLibrary(again) != 0 && GetModuleHandleW(name.as_ptr()) == dw
            );
            check!("load.default.release", FreeLibrary(dw) != 0);
        }
        check!(
            "load.default.missing",
            LoadLibraryExW(w(b"deados_missing_library.dll\0").as_ptr(), 0, 0x1000) == 0
                && GetLastError() == 126
        );
        check!("ldr.after", lists(0));
        let mut path = [0u16; 512];
        let n = super::GetModuleFileNameW(0, path.as_mut_ptr(), 512) as usize;
        let parent = path[..n.min(512)]
            .iter()
            .rposition(|v| *v == 92)
            .map_or(0, |i| i + 1);
        let suffix = w(b"altered\\deados_private_top.dll\0");
        let dependency = w(b"deados_private_dep.dll\0");
        if parent > 0 && parent + suffix.len() <= path.len() {
            path[parent..parent + suffix.len()].copy_from_slice(&suffix);
            check!(
                "load.dir.relative",
                LoadLibraryExW(dependency.as_ptr(), 0, 0x1100) == 0 && GetLastError() == 87
            );
            let dir = LoadLibraryExW(path.as_ptr(), 0, 0x1100);
            check!(
                "load.dir.dependencies",
                dir != 0 && GetModuleHandleW(dependency.as_ptr()) != 0
            );
            if dir != 0 {
                let again = LoadLibraryExW(path.as_ptr(), 0, 0x1100);
                check!(
                    "load.dir.retain",
                    again == dir
                        && FreeLibrary(again) != 0
                        && GetModuleHandleW(dependency.as_ptr()) != 0
                );
                check!(
                    "load.dir.release",
                    FreeLibrary(dir) != 0 && GetModuleHandleW(dependency.as_ptr()) == 0
                );
            }
            let top = LoadLibraryExW(path.as_ptr(), 0, 8);
            check!(
                "altered.load",
                top != 0 && GetModuleHandleW(dependency.as_ptr()) != 0
            );
            if top != 0 {
                let target = GetProcAddress(top, c"ReadPrivateValue".as_ptr().cast());
                check!(
                    "altered.call",
                    target != 0
                        && core::mem::transmute::<H, unsafe extern "system" fn() -> u32>(target)()
                            == 42
                );
                check!(
                    "altered.release",
                    FreeLibrary(top) != 0 && GetModuleHandleW(dependency.as_ptr()) == 0
                );
            }
        } else {
            check!("altered.path", false);
        }
    }
    check!("fls.concurrent", concurrent_storage());
    check!(
        "srw.concurrent",
        LOCK_PASSES.load(Ordering::Acquire) == WORKERS
    );
    failures
}

static STARTED: AtomicU32 = AtomicU32::new(0);
static PASSED: AtomicU32 = AtomicU32::new(0);
const WORKERS: u32 = 58;
static mut LOCK: H = 0;
static HOLDERS: AtomicU32 = AtomicU32::new(0);
static LOCK_PASSES: AtomicU32 = AtomicU32::new(0);

extern "system" fn fls_worker(arg: H) -> u32 {
    unsafe {
        let slot = (arg >> 32) as u32;
        let ok = FlsSetValue(slot, arg) != 0;
        STARTED.fetch_add(1, Ordering::Release);
        for _ in 0..500 {
            if STARTED.load(Ordering::Acquire) == WORKERS {
                let lock = &raw mut LOCK;
                // Compete in both modes. Keep the first holder across a
                // scheduling boundary so another worker has to wait.
                AcquireSRWLockExclusive(lock);
                let previous = HOLDERS.swap(1 << 16, Ordering::Relaxed);
                if LOCK_PASSES.load(Ordering::Relaxed) == 0 {
                    super::SleepEx(10, 0);
                }
                let exclusive = HOLDERS.swap(0, Ordering::Relaxed) == 1 << 16 && previous == 0;
                ReleaseSRWLockExclusive(lock);
                AcquireSRWLockShared(lock);
                let shared = HOLDERS.fetch_add(1, Ordering::Relaxed) < WORKERS;
                HOLDERS.fetch_sub(1, Ordering::Relaxed);
                ReleaseSRWLockShared(lock);
                if exclusive && shared {
                    LOCK_PASSES.fetch_add(1, Ordering::Release);
                }
                if ok && FlsGetValue2(slot) == arg {
                    PASSED.fetch_add(1, Ordering::Release);
                }
                break;
            }
            super::SleepEx(10, 0);
        }
    }
    0
}

fn concurrent_storage() -> bool {
    unsafe {
        let slot = FlsAlloc(0);
        if slot == u32::MAX {
            return false;
        }
        let mut threads = [0; WORKERS as usize];
        for (i, h) in threads.iter_mut().enumerate() {
            let arg = ((slot as H) << 32) | (i + 1);
            *h = CreateThread(0, 0, fls_worker, arg, 0, core::ptr::null_mut());
        }
        let mut ok = true;
        for h in threads {
            if h != 0 {
                ok &= super::WaitForSingleObject(h, 10000) == 0;
                super::CloseHandle(h);
            }
        }
        FlsFree(slot) != 0 && ok && PASSED.load(Ordering::Acquire) == WORKERS
    }
}
