//! Load DLLs whose static TLS templates exceed the space that running threads
//! started with. Build late.dll from late_tls_dll.rs, and wide.dll and
//! wider.dll from the same source with --cfg wide.
#![no_std]
#![no_main]
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicPtr, AtomicU32, Ordering::SeqCst},
};
use win32::*;

type Exchange = unsafe extern "C" fn(u32) -> u32;
type Word = unsafe extern "C" fn(usize) -> u32;
type Fill = unsafe extern "C" fn(u32);
const LAST: usize = 5999;
const THREADS: usize = 6;

static WIDE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static GO: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static READY: AtomicU32 = AtomicU32::new(0);

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn export(library: Handle, name: &core::ffi::CStr) -> *mut c_void {
    let address = unsafe { GetProcAddress(library, name.as_ptr().cast()) };
    require(!address.is_null(), 100);
    address as *mut c_void
}
#[derive(Clone, Copy)]
struct Library {
    handle: Handle,
    exchange: Exchange,
    word: Word,
    fill: Fill,
}
unsafe fn bind(handle: Handle) -> Library {
    unsafe {
        Library {
            handle,
            exchange: core::mem::transmute::<*mut c_void, Exchange>(export(handle, c"Exchange")),
            word: core::mem::transmute::<*mut c_void, Word>(export(handle, c"Word")),
            fill: core::mem::transmute::<*mut c_void, Fill>(export(handle, c"Fill")),
        }
    }
}
unsafe fn load(name: &core::ffi::CStr) -> Library {
    unsafe {
        let handle = LoadLibraryA(name.as_ptr().cast());
        if handle.is_null() {
            // The unmodified error is the exit status.
            ExitProcess(GetLastError())
        }
        bind(handle)
    }
}
/// The calling thread has its own copy of the whole template.
unsafe fn fresh(library: Library, first: u32) -> bool {
    unsafe {
        (library.word)(0) == first
            && (library.word)(LAST) == 77
            && (1..LAST).all(|i| (library.word)(i) == 0)
    }
}

/// A null argument marks a thread that starts after the load. Its attach
/// callback has already added two to the first word.
unsafe extern "system" fn worker(old: *mut c_void) -> u32 {
    unsafe {
        if !old.is_null() {
            READY.fetch_add(1, SeqCst);
            if WaitForSingleObject(GO.load(SeqCst), 30000) != 0 {
                return 1;
            }
        }
        let library = bind(WIDE.load(SeqCst));
        if !fresh(library, if old.is_null() { 42 } else { 40 }) {
            return 2;
        }
        let mark = GetCurrentThreadId();
        (library.fill)(mark);
        Sleep(20);
        u32::from(!(0..=LAST).all(|i| (library.word)(i) == mark)) * 3
    }
}
unsafe fn join(thread: Handle, code: u32) {
    let mut status = 99;
    unsafe {
        require(
            !thread.is_null() && WaitForSingleObject(thread, 30000) == 0,
            code,
        );
        GetExitCodeThread(thread, &mut status);
        require(status == 0, code + status);
        CloseHandle(thread);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        GO.store(CreateEventW(null(), 1, 0, null()), SeqCst);
        let mut threads = [null_mut(); THREADS];
        for thread in &mut threads {
            *thread = CreateThread(null(), 0, Some(worker), 1 as _, 0, null_mut());
        }
        while READY.load(SeqCst) != THREADS as u32 {
            Sleep(1);
        }
        let small = load(c"late.dll");
        require((small.exchange)(80) == 41, 101);

        // Growth reaches every running thread and moves no existing block.
        let wide = load(c"wide.dll");
        require((small.word)(0) == 80, 102);
        require(fresh(wide, 41), 103);
        (wide.fill)(5);
        WIDE.store(wide.handle, SeqCst);
        SetEvent(GO.load(SeqCst));
        for thread in threads {
            join(thread, 110);
        }
        join(
            CreateThread(null(), 0, Some(worker), null_mut(), 0, null_mut()),
            120,
        );

        // A second growth, then a freed block that a later load takes again.
        let wider = load(c"wider.dll");
        require(fresh(wider, 41), 104);
        (wider.fill)(6);
        require((wide.word)(LAST) == 5 && (small.word)(0) == 80, 105);
        WIDE.store(wider.handle, SeqCst);
        join(
            CreateThread(null(), 0, Some(worker), null_mut(), 0, null_mut()),
            130,
        );
        require(FreeLibrary(wide.handle) != 0, 106);
        let wide = load(c"wide.dll");
        require(fresh(wide, 41), 107);
        require((0..=LAST).all(|i| (wider.word)(i) == 6), 108);
        for library in [wide, wider, small] {
            require(FreeLibrary(library.handle) != 0, 109);
        }
        ExitProcess(0)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
