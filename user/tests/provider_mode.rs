//! An ordinary imported PE: exercise real DLL calls and execute an exact copy
//! of this file from the writable volume. It links no DeadOS client provider.
#![no_std]
#![no_main]

extern crate alloc;
extern crate deados_startup;
// Use the original application's GlobalAlloc adapter and process panic handler.
extern crate win32;
use core::ffi::c_void;
#[repr(C)]
struct ProcessInfo {
    process: usize,
    thread: usize,
    pid: u32,
    tid: u32,
}
#[repr(C, align(8))]
struct Startup([u8; 104]);
#[repr(C)]
struct Version {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    service_pack: [u16; 128],
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn GetCurrentProcessId() -> u32;
    fn GetCommandLineW() -> *const u16;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: *const c_void,
        disposition: u32,
        attributes: u32,
        template: usize,
    ) -> usize;
    fn ReadFile(
        file: usize,
        data: *mut u8,
        size: u32,
        read: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn WriteFile(
        file: usize,
        data: *const u8,
        size: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn FlushFileBuffers(file: usize) -> i32;
    fn CloseHandle(file: usize) -> i32;
    fn CreateProcessW(
        application: *const u16,
        line: *mut u16,
        process_security: *const c_void,
        thread_security: *const c_void,
        inherit: i32,
        flags: u32,
        environment: *const c_void,
        directory: *const u16,
        startup: *const Startup,
        output: *mut ProcessInfo,
    ) -> i32;
    fn WaitForSingleObject(handle: usize, milliseconds: u32) -> u32;
    fn GetExitCodeProcess(handle: usize, code: *mut u32) -> i32;
    fn DeleteFileW(path: *const u16) -> i32;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, bytes: usize) -> *mut c_void;
    fn HeapFree(heap: usize, flags: u32, memory: *mut c_void) -> i32;
    fn HeapReAlloc(heap: usize, flags: u32, memory: *mut c_void, bytes: usize) -> *mut c_void;
    fn HeapSize(heap: usize, flags: u32, memory: *const c_void) -> usize;
}
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlGetVersion(output: *mut Version) -> i32;
    fn NtAllocateVirtualMemory(
        process: usize,
        base: *mut *mut c_void,
        zero: usize,
        bytes: *mut usize,
        kind: u32,
        protection: u32,
    ) -> i32;
    fn NtFreeVirtualMemory(
        process: usize,
        base: *mut *mut c_void,
        bytes: *mut usize,
        kind: u32,
    ) -> i32;
}
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "C" {
    fn memset(destination: *mut c_void, value: i32, bytes: usize) -> *mut c_void;
    fn memcpy(destination: *mut c_void, source: *const c_void, bytes: usize) -> *mut c_void;
}
static mut CONTENTS: [u8; 131072] = [0; 131072];
static mut COPIED: [u8; 131072] = [0; 131072];
static mut HEAP_LIVE: usize = 0;
unsafe fn heap_check() {
    unsafe {
        let mut words = alloc::vec::Vec::new();
        for n in 0..4096u32 {
            words.push(n ^ 0x5a5a);
        }
        require(
            words
                .iter()
                .enumerate()
                .all(|(n, word)| *word == n as u32 ^ 0x5a5a),
            232,
        );
        #[repr(align(128))]
        struct Aligned([u8; 257]);
        let aligned = alloc::boxed::Box::new(Aligned([0x35; 257]));
        require(
            (&*aligned as *const Aligned as usize) & 127 == 0 && aligned.0 == [0x35; 257],
            233,
        );
        drop(aligned);
        drop(words);
        let heap = GetProcessHeap();
        require(heap != 0, 201);
        let mut blocks = [0usize; 96];
        for (i, slot) in blocks.iter_mut().enumerate() {
            let bytes = 1 + (i * 37) % 513;
            let p = HeapAlloc(heap, 8, bytes).cast::<u8>();
            require(!p.is_null(), 202);
            require(p as usize & 15 == 0, 231);
            for n in 0..bytes {
                require(p.add(n).read_volatile() == 0, 203);
                p.add(n).write_volatile(i as u8);
            }
            *slot = p as usize;
        }
        for (i, p) in blocks.iter().enumerate() {
            for n in 0..1 + (i * 37) % 513 {
                require((*p as *const u8).add(n).read_volatile() == i as u8, 204);
            }
        }
        for i in (0..96).step_by(2) {
            require(HeapFree(heap, 0, blocks[i] as *mut c_void) != 0, 205);
        }
        for i in (0..96).step_by(2) {
            let p = HeapAlloc(heap, 8, 17).cast::<u8>();
            require(!p.is_null(), 206);
            for n in 0..17 {
                require(p.add(n).read_volatile() == 0, 207);
            }
            blocks[i] = p as usize;
        }
        for p in blocks {
            require(HeapFree(heap, 0, p as *mut c_void) != 0, 208);
        }
        let p = HeapAlloc(heap, 8, 33).cast::<u8>();
        require(!p.is_null(), 209);
        for n in 0..33 {
            p.add(n).write_volatile(0x5a);
        }
        require(HeapFree(heap, 0, p.add(1).cast()) == 0, 210);
        require(HeapAlloc(heap + 16, 0, 16).is_null(), 211);
        let p = HeapReAlloc(heap, 8, p.cast(), 200000).cast::<u8>();
        require(!p.is_null() && HeapSize(heap, 0, p.cast()) >= 200000, 212);
        for n in 0..200000 {
            require(
                p.add(n).read_volatile() == if n < 33 { 0x5a } else { 0 },
                213,
            );
        }
        require(
            HeapReAlloc(heap, 0, p.cast(), usize::MAX).is_null() && p.read_volatile() == 0x5a,
            214,
        );
        require(
            HeapFree(heap, 0, p.cast()) != 0 && HeapFree(heap, 0, p.cast()) == 0,
            215,
        );
        require(HeapFree(heap, 0, core::ptr::null_mut()) != 0, 216);
        let zero = HeapAlloc(heap, 0, 0);
        require(
            !zero.is_null() && zero as usize & 15 == 0 && HeapFree(heap, 0, zero) != 0,
            217,
        );
        let mut base = core::ptr::null_mut();
        let mut size = 12289usize;
        require(
            NtAllocateVirtualMemory(usize::MAX, &mut base, 0, &mut size, 0x2000, 4) == 0
                && size == 16384,
            218,
        );
        let reservation = base;
        let mut page = base.cast::<u8>().add(4097).cast();
        let mut bytes = 1usize;
        require(
            NtAllocateVirtualMemory(usize::MAX, &mut page, 0, &mut bytes, 0x1000, 4) == 0
                && bytes == 4096
                && page as usize == base as usize + 4096,
            219,
        );
        require(page.cast::<u8>().read_volatile() == 0, 220);
        page.cast::<u8>().write_volatile(0x6b);
        require(
            NtAllocateVirtualMemory(usize::MAX, &mut page, 0, &mut bytes, 0x1000, 4) == 0
                && page.cast::<u8>().read_volatile() == 0x6b,
            221,
        );
        require(
            NtFreeVirtualMemory(usize::MAX, &mut page, &mut bytes, 0x4000) == 0,
            222,
        );
        require(
            NtAllocateVirtualMemory(usize::MAX, &mut page, 0, &mut bytes, 0x1000, 4) == 0
                && page.cast::<u8>().read_volatile() == 0,
            223,
        );
        size = 0;
        require(
            NtFreeVirtualMemory(usize::MAX, &mut base, &mut size, 0x8000) == 0
                && base == reservation
                && size == 16384,
            224,
        );
        size = 4096;
        require(
            NtAllocateVirtualMemory(usize::MAX, &mut base, 0, &mut size, 0x1000, 4) < 0,
            225,
        );
        let p = HeapAlloc(heap, 0, 65536).cast::<u8>();
        require(!p.is_null(), 226);
        for n in 0..65536 {
            p.add(n).write_volatile(0xa6);
        }
        HEAP_LIVE = p as usize;
    }
}
const fn wide<const N: usize>(text: &str) -> [u16; N] {
    assert!(N == text.len() + 1);
    let mut result = [0; N];
    let mut i = 0;
    while i < text.len() {
        result[i] = text.as_bytes()[i] as u16;
        i += 1;
    }
    result
}
macro_rules! w {
    ($text:literal) => {{
        const TEXT: [u16; $text.len() + 1] = wide($text);
        &TEXT
    }};
}
fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}
mod args_mode;
#[path = "combo_mode.rs"]
mod combo_mode;
mod crt_lifetime_mode;
mod crt_mode;
mod crt_policy_mode;
#[path = "edit_mode.rs"]
mod edit_mode;
mod error_services_mode;
mod exit_mode;
#[path = "filedialog_mode.rs"]
mod filedialog_mode;
mod gdi_mode;
mod init_mode;
mod menu_mode;
#[path = "messagebox_mode.rs"]
mod messagebox_mode;
mod process_services_mode;
mod resource_mode;
mod shell_run_mode;
mod stack_mode;
mod time_services_mode;
mod unwind_services_mode;
#[path = "window_mode.rs"]
mod window_mode;
unsafe fn module_check() {
    use win32::{FreeLibrary, GetLastError, GetModuleHandleW, GetProcAddress, LoadLibraryExW};
    unsafe {
        let null = core::ptr::null_mut();
        require(GetModuleHandleW(w!("dyn_math.dll").as_ptr()).is_null(), 301);
        let a = LoadLibraryExW(w!("dyn_math").as_ptr(), null, 0x800);
        require(!a.is_null(), 302);
        let b = LoadLibraryExW(w!("DYN_MATH.DLL").as_ptr(), null, 0x800);
        require(
            a == b && GetModuleHandleW(w!("dyn_math").as_ptr()) == a,
            303,
        );
        require(
            GetModuleHandleW(w!("C:\\Windows\\System32\\dyn_math").as_ptr()) == a,
            304,
        );
        let full = LoadLibraryExW(w!("C:\\Windows\\System32\\dyn_math").as_ptr(), null, 0);
        require(full == a && FreeLibrary(full) != 0, 337);
        let address = GetProcAddress(a, c"Add".as_ptr().cast());
        require(
            !address.is_null() && GetProcAddress(a, 7usize as *const u8) == address,
            305,
        );
        let add: unsafe extern "system" fn(u64, u64) -> u64 = core::mem::transmute(address);
        require(add(2, 3) == 132, 306);
        require(
            GetProcAddress(a, c"add".as_ptr().cast()).is_null() && GetLastError() == 127,
            307,
        );
        require(GetProcAddress(a, 8usize as *const u8).is_null(), 308);
        let swap: unsafe extern "system" fn(u64) -> u64 =
            core::mem::transmute(GetProcAddress(a, c"Swap".as_ptr().cast()));
        require(swap(7) == 100 && swap(9) == 7, 309);
        require(
            FreeLibrary(a) != 0 && GetModuleHandleW(w!("dyn_math.dll").as_ptr()) == b,
            310,
        );
        require(
            FreeLibrary(b) != 0 && GetModuleHandleW(w!("dyn_math.dll").as_ptr()).is_null(),
            311,
        );
        require(
            GetProcAddress(a, c"Add".as_ptr().cast()).is_null() && FreeLibrary(a) == 0,
            312,
        );
        let front = LoadLibraryExW(w!("dyn_forward.dll").as_ptr(), null, 0x800);
        require(
            !front.is_null() && GetModuleHandleW(w!("dyn_math.dll").as_ptr()).is_null(),
            313,
        );
        let add: unsafe extern "system" fn(u64, u64) -> u64 =
            core::mem::transmute(GetProcAddress(front, c"Add".as_ptr().cast()));
        require(
            add(4, 5) == 136 && !GetModuleHandleW(w!("dyn_math.dll").as_ptr()).is_null(),
            314,
        );
        let bridge = LoadLibraryExW(w!("dyn_bridge.dll").as_ptr(), null, 0x800);
        require(!bridge.is_null(), 315);
        let triple: unsafe extern "system" fn(u64) -> u64 =
            core::mem::transmute(GetProcAddress(bridge, c"Triple".as_ptr().cast()));
        require(triple(5) == 142 && FreeLibrary(front) != 0, 316);
        require(
            !GetModuleHandleW(w!("dyn_math.dll").as_ptr()).is_null() && triple(6) == 145,
            317,
        );
        let math = LoadLibraryExW(w!("dyn_math.dll").as_ptr(), null, 0x800);
        require(
            !math.is_null()
                && FreeLibrary(bridge) != 0
                && !GetModuleHandleW(w!("dyn_math.dll").as_ptr()).is_null(),
            318,
        );
        require(
            FreeLibrary(math) != 0 && GetModuleHandleW(w!("dyn_math.dll").as_ptr()).is_null(),
            319,
        );
        require(
            LoadLibraryExW(w!("dyn_unresolved.dll").as_ptr(), null, 0x800).is_null()
                && GetLastError() == 127,
            320,
        );
        require(
            GetModuleHandleW(w!("dyn_unresolved.dll").as_ptr()).is_null()
                && GetModuleHandleW(w!("dyn_math.dll").as_ptr()).is_null(),
            321,
        );
        require(
            LoadLibraryExW(w!("dyn_missing_import.dll").as_ptr(), null, 0x800).is_null()
                && GetLastError() == 126,
            322,
        );
        let initialized = LoadLibraryExW(w!("dyn_entry.dll").as_ptr(), null, 0x800);
        require(!initialized.is_null(), 323);
        let initialized_ready = GetProcAddress(initialized, c"Ready".as_ptr().cast());
        require(!initialized_ready.is_null(), 349);
        let ready: unsafe extern "system" fn() -> u64 = core::mem::transmute(initialized_ready);
        require(ready() == 0x100000001, 350);
        let again = LoadLibraryExW(w!("dyn_entry.dll").as_ptr(), null, 0x800);
        require(
            again == initialized
                && ready() == 0x100000001
                && FreeLibrary(again) != 0
                && ready() == 0x100000001,
            351,
        );
        require(FreeLibrary(initialized) != 0, 352);
        require(
            GetModuleHandleW(w!("dyn_entry.dll").as_ptr()).is_null(),
            324,
        );
        let core = LoadLibraryExW(w!("kernel32.dll").as_ptr(), null, 0x800);
        require(
            !core.is_null()
                && FreeLibrary(core) != 0
                && GetModuleHandleW(w!("kernel32.dll").as_ptr()) == core,
            325,
        );
        let source = CreateFileW(
            w!("C:\\Windows\\System32\\dyn_math.dll").as_ptr(),
            0x80000000,
            3,
            core::ptr::null(),
            3,
            0,
            0,
        );
        require(source != usize::MAX, 326);
        let mut bytes = 0;
        require(
            ReadFile(
                source,
                (&raw mut CONTENTS).cast(),
                131072,
                &mut bytes,
                core::ptr::null_mut(),
            ) != 0
                && bytes > 65536
                && CloseHandle(source) != 0,
            327,
        );
        let path = w!("C:\\Users\\Default\\AppData\\Local\\dyn_math.dll");
        let target = CreateFileW(path.as_ptr(), 0x40000000, 3, core::ptr::null(), 2, 0, 0);
        let mut written = 0;
        require(
            target != usize::MAX
                && WriteFile(
                    target,
                    (&raw const CONTENTS).cast(),
                    bytes,
                    &mut written,
                    core::ptr::null_mut(),
                ) != 0
                && written == bytes
                && FlushFileBuffers(target) != 0
                && CloseHandle(target) != 0,
            328,
        );
        let reread = CreateFileW(path.as_ptr(), 0x80000000, 3, core::ptr::null(), 3, 0, 0);
        let mut count = 0;
        require(
            reread != usize::MAX
                && ReadFile(
                    reread,
                    (&raw mut COPIED).cast(),
                    131072,
                    &mut count,
                    core::ptr::null_mut(),
                ) != 0
                && count == bytes
                && CloseHandle(reread) != 0,
            329,
        );
        for i in 0..bytes as usize {
            require(
                (&raw const COPIED).cast::<u8>().add(i).read()
                    == (&raw const CONTENTS).cast::<u8>().add(i).read(),
                330,
            );
        }
        // Image loading obeys ordinary file sharing before it captures bytes.
        let exclusive = CreateFileW(path.as_ptr(), 0x80000000, 0, core::ptr::null(), 3, 0, 0);
        require(exclusive != usize::MAX, 348);
        require(
            LoadLibraryExW(path.as_ptr(), null, 0).is_null() && GetLastError() == 32,
            349,
        );
        require(CloseHandle(exclusive) != 0, 350);
        let writer = CreateFileW(path.as_ptr(), 0x40000000, 7, core::ptr::null(), 3, 0, 0);
        require(writer != usize::MAX, 351);
        require(
            LoadLibraryExW(path.as_ptr(), null, 0).is_null() && GetLastError() == 32,
            352,
        );
        require(CloseHandle(writer) != 0, 353);
        let mut reservation = 0x190000000usize as *mut c_void;
        let mut reserved = 65536usize;
        require(
            NtAllocateVirtualMemory(usize::MAX, &mut reservation, 0, &mut reserved, 0x2000, 4) == 0,
            331,
        );
        // More captured DLL bytes than the complete source arena: every unload
        // must release source identity as well as mappings, for hole reuse.
        for _ in 0..40 {
            let module = LoadLibraryExW(path.as_ptr(), null, 0);
            require(!module.is_null() && module as usize != 0x190000000, 332);
            require(GetModuleHandleW(path.as_ptr()) == module, 333);
            let add: unsafe extern "system" fn(u64, u64) -> u64 =
                core::mem::transmute(GetProcAddress(module, c"Add".as_ptr().cast()));
            let swap: unsafe extern "system" fn(u64) -> u64 =
                core::mem::transmute(GetProcAddress(module, c"Swap".as_ptr().cast()));
            require(add(1, 2) == 130 && swap(42) == 100, 334);
            let reader = CreateFileW(path.as_ptr(), 0x80000000, 0, core::ptr::null(), 3, 0, 0);
            require(reader != usize::MAX, 354);
            let same = LoadLibraryExW(path.as_ptr(), null, 0);
            require(
                same == module && FreeLibrary(same) != 0 && CloseHandle(reader) != 0,
                355,
            );
            require(
                CreateFileW(path.as_ptr(), 0x40000000, 7, core::ptr::null(), 3, 0, 0) == usize::MAX
                    && GetLastError() == 32,
                356,
            );
            require(DeleteFileW(path.as_ptr()) == 0 && GetLastError() == 5, 357);
            require(
                FreeLibrary(module) != 0 && GetModuleHandleW(path.as_ptr()).is_null(),
                335,
            );
            let writer = CreateFileW(path.as_ptr(), 0x40000000, 7, core::ptr::null(), 3, 0, 0);
            require(writer != usize::MAX && CloseHandle(writer) != 0, 358);
        }
        reserved = 0;
        require(
            NtFreeVirtualMemory(usize::MAX, &mut reservation, &mut reserved, 0x8000) == 0
                && DeleteFileW(path.as_ptr()) != 0,
            336,
        );
        // Fill the bounded process mapping owner, then leave enough pages for
        // the first DLL but not its dependency. A failed graph map must give
        // every staged page back before either module is published.
        let mut pressure = core::ptr::null_mut();
        let mut extent = 16 * 1024 * 1024usize;
        require(
            NtAllocateVirtualMemory(usize::MAX, &mut pressure, 0, &mut extent, 0x2000, 4) == 0,
            338,
        );
        let mut committed = 0usize;
        for step in [1024 * 1024usize, 65536, 4096] {
            loop {
                let mut page = pressure.cast::<u8>().add(committed).cast();
                let mut bytes = step;
                if NtAllocateVirtualMemory(usize::MAX, &mut page, 0, &mut bytes, 0x1000, 4) < 0 {
                    break;
                }
                committed += step;
                require(committed < extent, 339);
            }
        }
        require(committed >= 32768, 340);
        let mut tail = pressure.cast::<u8>().add(committed - 32768).cast();
        let mut bytes = 32768usize;
        require(
            NtFreeVirtualMemory(usize::MAX, &mut tail, &mut bytes, 0x4000) == 0,
            341,
        );
        require(
            LoadLibraryExW(w!("dyn_bridge.dll").as_ptr(), null, 0x800).is_null()
                && GetLastError() == 8,
            342,
        );
        require(
            GetModuleHandleW(w!("dyn_bridge.dll").as_ptr()).is_null()
                && GetModuleHandleW(w!("dyn_math.dll").as_ptr()).is_null(),
            343,
        );
        require(
            NtAllocateVirtualMemory(usize::MAX, &mut tail, 0, &mut bytes, 0x1000, 4) == 0,
            344,
        );
        extent = 0;
        require(
            NtFreeVirtualMemory(usize::MAX, &mut pressure, &mut extent, 0x8000) == 0,
            345,
        );
        let bridge = LoadLibraryExW(w!("dyn_bridge.dll").as_ptr(), null, 0x800);
        require(!bridge.is_null(), 346);
        let triple: unsafe extern "system" fn(u64) -> u64 =
            core::mem::transmute(GetProcAddress(bridge, c"Triple".as_ptr().cast()));
        require(triple(7) == 148 && FreeLibrary(bridge) != 0, 347);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        require(GetModuleHandleW(core::ptr::null()) != 0, 101);
        let pid = GetCurrentProcessId();
        require(pid != 0 && pid % 4 == 0, 102);
        let mut version = Version {
            size: 276,
            major: 0,
            minor: 0,
            build: 0,
            platform: 0,
            service_pack: [0; 128],
        };
        require(
            RtlGetVersion(&mut version) == 0 && version.major != 0 && version.platform == 2,
            116,
        );
        let line = GetCommandLineW();
        let mut child = false;
        let mut reference_winver = false;
        let mut reference_edit = false;
        let mut reference_combo = false;
        let mut reference_messagebox = false;
        let mut reference_filedialog = false;
        let mut reference_recovery = false;
        let mut reference_arguments = false;
        for i in 0..512 {
            if *line.add(i) == 0 {
                break;
            }
            if *line.add(i) == b'/' as u16 {
                child = *line.add(i + 1) == b'c' as u16;
                reference_combo = child && *line.add(i + 2) == b'o' as u16;
                reference_messagebox = *line.add(i + 1) == b'm' as u16;
                reference_filedialog = *line.add(i + 1) == b'f' as u16;
                reference_recovery = *line.add(i + 1) == b'r' as u16;
                reference_arguments = *line.add(i + 1) == b'a' as u16;
                child &= !reference_combo;
                reference_winver = *line.add(i + 1) == b'w' as u16;
                reference_edit = *line.add(i + 1) == b'e' as u16;
                break;
            }
        }
        if reference_arguments {
            let actual = win32::runtime::units(line);
            require(
                actual.iter().copied().eq(
                    "\"C:\\Windows\\System32\\provider-probe.exe\" /arguments /x \"two words\""
                        .encode_utf16(),
                ),
                700,
            );
            let mut value = [0; 128];
            let count = win32::GetEnvironmentVariableW(
                w!("SystemRoot").as_ptr(),
                value.as_mut_ptr(),
                value.len() as u32,
            ) as usize;
            require(
                value[..count]
                    .iter()
                    .copied()
                    .eq("C:\\Windows".encode_utf16()),
                701,
            );
            let count =
                win32::GetCurrentDirectoryW(value.len() as u32, value.as_mut_ptr()) as usize;
            require(
                value[..count]
                    .iter()
                    .copied()
                    .eq("C:\\Windows\\System32".encode_utf16()),
                702,
            );
            ExitProcess(0);
        }
        if reference_recovery {
            filedialog_mode::recovered();
            ExitProcess(0);
        }
        if reference_filedialog {
            filedialog_mode::interactive();
            ExitProcess(0);
        }
        if reference_edit {
            edit_mode::interactive();
            ExitProcess(0);
        }
        if reference_messagebox {
            messagebox_mode::interactive();
            ExitProcess(0);
        }
        if reference_combo {
            combo_mode::interactive();
            ExitProcess(0);
        }
        if child {
            edit_mode::child();
            let p = HeapAlloc(GetProcessHeap(), 8, 8192).cast::<u8>();
            require(!p.is_null() && p.read_volatile() == 0, 227);
            p.write_volatile(0x17);
            require(HeapFree(GetProcessHeap(), 0, p.cast()) != 0, 228);
            ExitProcess(0);
        }
        if !reference_winver {
            heap_check();
            module_check();
            init_mode::check();
            stack_mode::check();
            crt_mode::check();
            args_mode::check();
            exit_mode::check();
            crt_lifetime_mode::check();
            process_services_mode::check();
            time_services_mode::check();
            unwind_services_mode::check();
            error_services_mode::check();
            crt_policy_mode::check();
            resource_mode::check();
            shell_run_mode::check();
            window_mode::check();
            edit_mode::check();
            combo_mode::check();
            messagebox_mode::invalid();
        }
        let input = CreateFileW(
            if reference_winver {
                w!("C:\\Windows\\System32\\winver.exe").as_ptr()
            } else {
                w!("C:\\Windows\\System32\\provider-probe.exe").as_ptr()
            },
            0x80000000,
            3,
            core::ptr::null(),
            3,
            0,
            0,
        );
        require(input != usize::MAX, 103);
        let mut bytes = 0;
        require(
            ReadFile(
                input,
                (&raw mut CONTENTS).cast(),
                131072,
                &mut bytes,
                core::ptr::null_mut(),
            ) != 0
                && bytes > 0,
            104,
        );
        require(CloseHandle(input) != 0, 105);
        let path: &[u16] = if reference_winver {
            w!("C:\\Users\\Default\\AppData\\Local\\winver.exe")
        } else {
            w!("C:\\Users\\Default\\AppData\\Local\\provider-probe.exe")
        };
        let output = CreateFileW(path.as_ptr(), 0x40000000, 0, core::ptr::null(), 2, 0, 0);
        require(output != usize::MAX, 106);
        let mut written = 0;
        require(
            WriteFile(
                output,
                (&raw const CONTENTS).cast(),
                bytes,
                &mut written,
                core::ptr::null_mut(),
            ) != 0
                && written == bytes,
            107,
        );
        require(
            FlushFileBuffers(output) != 0 && CloseHandle(output) != 0,
            108,
        );
        let copied = CreateFileW(path.as_ptr(), 0x80000000, 3, core::ptr::null(), 3, 0, 0);
        require(copied != usize::MAX, 117);
        let mut reread = 0;
        require(
            ReadFile(
                copied,
                (&raw mut COPIED).cast(),
                131072,
                &mut reread,
                core::ptr::null_mut(),
            ) != 0
                && reread == bytes,
            118,
        );
        for i in 0..bytes as usize {
            require(
                (&raw const COPIED).cast::<u8>().add(i).read()
                    == (&raw const CONTENTS).cast::<u8>().add(i).read(),
                119,
            );
        }
        require(CloseHandle(copied) != 0, 120);
        let mut startup = Startup([0; 104]);
        startup.0[..4].copy_from_slice(&104u32.to_le_bytes());
        let mut process = ProcessInfo {
            process: 0,
            thread: 0,
            pid: 0,
            tid: 0,
        };
        let mut command = [0u16; 128];
        let count = path.len() - 1;
        command[..count].copy_from_slice(&path[..count]);
        if !reference_winver {
            command[count..count + 7].copy_from_slice(&[32, 47, 99, 104, 105, 108, 100]);
        }
        for (access, share) in [(0x80000000, 0), (0x40000000, 7)] {
            let blocker = CreateFileW(path.as_ptr(), access, share, core::ptr::null(), 3, 0, 0);
            require(blocker != usize::MAX, 359);
            require(
                CreateProcessW(
                    path.as_ptr(),
                    command.as_mut_ptr(),
                    core::ptr::null(),
                    core::ptr::null(),
                    0,
                    0,
                    core::ptr::null(),
                    core::ptr::null(),
                    &startup,
                    &mut process,
                ) == 0
                    && win32::GetLastError() == 32
                    && process.process == 0
                    && process.thread == 0,
                360,
            );
            require(CloseHandle(blocker) != 0, 361);
        }
        require(
            CreateProcessW(
                path.as_ptr(),
                command.as_mut_ptr(),
                core::ptr::null(),
                core::ptr::null(),
                0,
                0,
                core::ptr::null(),
                core::ptr::null(),
                &startup,
                &mut process,
            ) != 0,
            109,
        );
        require(
            process.pid != pid && process.pid != 0 && process.tid != 0,
            110,
        );
        require(
            CreateFileW(path.as_ptr(), 0x40000000, 7, core::ptr::null(), 3, 0, 0) == usize::MAX
                && win32::GetLastError() == 32
                && DeleteFileW(path.as_ptr()) == 0
                && win32::GetLastError() == 5,
            362,
        );
        require(WaitForSingleObject(process.process, u32::MAX) == 0, 111);
        let mut code = u32::MAX;
        require(
            GetExitCodeProcess(process.process, &mut code) != 0 && code == 0,
            112,
        );
        // Image views are gone after exit even while process/thread handles
        // still retain their objects and the original source arena.
        let writer = CreateFileW(path.as_ptr(), 0x40000000, 7, core::ptr::null(), 3, 0, 0);
        require(writer != usize::MAX && CloseHandle(writer) != 0, 363);
        require(
            CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
            113,
        );
        require(DeleteFileW(path.as_ptr()) != 0, 114);
        // An ordinary file has the same identity with OPEN_REPARSE_POINT.
        let open_entry = |disposition, flags: u32| {
            CreateFileW(
                path.as_ptr(),
                0xc0000000,
                7,
                core::ptr::null(),
                disposition,
                0x0020_0000 | flags,
                0,
            )
        };
        let fresh = open_entry(1, 0);
        require(fresh != usize::MAX && CloseHandle(fresh) != 0, 364);
        require(
            open_entry(1, 0) == usize::MAX && win32::GetLastError() == 80,
            365,
        );
        let reopened = open_entry(3, 0x0200_0000);
        require(reopened != usize::MAX && CloseHandle(reopened) != 0, 366);
        require(DeleteFileW(path.as_ptr()) != 0, 367);
        require(
            open_entry(3, 0) == usize::MAX && win32::GetLastError() == 2,
            368,
        );
        if !reference_winver {
            let p = HEAP_LIVE as *mut u8;
            for n in 0..65536 {
                require(p.add(n).read_volatile() == 0xa6, 229);
            }
            require(HeapFree(GetProcessHeap(), 0, p.cast()) != 0, 230);
        }
        // Exercise both declared CRT imports rather than relying solely on
        // compiler decisions about whether to emit those calls.
        let set: unsafe extern "C" fn(*mut c_void, i32, usize) -> *mut c_void = memset;
        let copy: unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> *mut c_void = memcpy;
        let mut copied = [0u8; 16];
        core::hint::black_box(set)(copied.as_mut_ptr().cast(), 42, copied.len());
        let mut original = [0u8; 16];
        core::hint::black_box(copy)(
            original.as_mut_ptr().cast(),
            copied.as_ptr().cast(),
            copied.len(),
        );
        require(original == [42; 16], 115);
        ExitProcess(0)
    }
}
