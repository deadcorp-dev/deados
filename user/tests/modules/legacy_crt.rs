//! AMD64 black-box probe for legacy MSVCRT and its companion APIs.
//! Run as a freestanding PE from a disposable directory with stdout captured.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr};
type File = *mut u8;
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
#[unsafe(no_mangle)]
static _fltused: i32 = 0;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, p: *const u8, n: u32, written: *mut u32, ov: usize) -> i32;
    fn OutputDebugStringA(s: *const u8);
    fn ExitProcess(n: u32) -> !;
    fn GetModuleFileNameA(m: usize, p: *mut u8, n: u32) -> u32;
    fn GetCurrentProcessId() -> u32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> usize;
    fn Process32First(h: usize, entry: *mut u64) -> i32;
    fn Process32Next(h: usize, entry: *mut u64) -> i32;
    fn CloseHandle(h: usize) -> i32;
    fn IsDBCSLeadByteEx(page: u32, byte: u8) -> i32;
}
#[link(name = "psapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn EnumProcesses(ids: *mut u32, n: u32, used: *mut u32) -> i32;
}
#[link(name = "winmm", kind = "raw-dylib")]
unsafe extern "system" {
    fn timeGetDevCaps(caps: *mut u32, n: u32) -> u32;
}
#[link(name = "msvcrt", kind = "raw-dylib")]
#[allow(dead_code)]
unsafe extern "C" {
    fn memset(p: *mut c_void, value: i32, n: usize) -> *mut c_void;
    fn memcpy(p: *mut c_void, src: *const c_void, n: usize) -> *mut c_void;
    fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32;
    fn __getmainargs(
        argc: *mut i32,
        argv: *mut *mut *mut u8,
        env: *mut *mut *mut u8,
        glob: i32,
        startup: *const i32,
    ) -> i32;
    static _acmdln: *mut u8;
    static __initenv: *mut *mut u8;
    static _sys_nerr: i32;
    fn _putenv(s: *const u8) -> i32;
    fn getenv(s: *const u8) -> *mut u8;
    fn strcmp(a: *const u8, b: *const u8) -> i32;
    fn _stricmp(a: *const u8, b: *const u8) -> i32;
    fn _strdup(a: *const u8) -> *mut u8;
    fn _strrev(a: *mut u8) -> *mut u8;
    fn _itoa(n: i32, out: *mut u8, base: i32) -> *mut u8;
    fn strtol(s: *const u8, end: *mut *mut u8, base: i32) -> i32;
    fn atof(s: *const u8) -> f64;
    fn rand() -> i32;
    fn srand(seed: u32);
    fn _controlfp(value: u32, mask: u32) -> u32;
    fn calloc(n: usize, w: usize) -> *mut u8;
    fn realloc(p: *mut u8, n: usize) -> *mut u8;
    fn free(p: *mut u8);
    fn qsort(
        a: *mut i32,
        n: usize,
        w: usize,
        cmp: unsafe extern "C" fn(*const i32, *const i32) -> i32,
    );
    fn bsearch(
        key: *const i32,
        a: *const i32,
        n: usize,
        w: usize,
        cmp: unsafe extern "C" fn(*const i32, *const i32) -> i32,
    ) -> *mut i32;
    fn sprintf(p: *mut u8, f: *const u8, ...) -> i32;
    fn _snwprintf(p: *mut u16, n: usize, f: *const u16, ...) -> i32;
    fn _vsnprintf(p: *mut u8, n: usize, f: *const u8, args: *const u64) -> i32;
    fn sscanf(p: *const u8, f: *const u8, ...) -> i32;
    fn _gmtime64(t: *const i64) -> *mut i32;
    fn asctime(tm: *const i32) -> *mut u8;
    fn _time64(t: *mut i64) -> i64;
    fn _getcwd(p: *mut u8, n: i32) -> *mut u8;
    fn _stat64(p: *const u8, st: *mut u64) -> i32;
    fn _findfirst64(p: *const u8, d: *mut u64) -> isize;
    fn _findnext64(h: isize, d: *mut u64) -> i32;
    fn _findclose(h: isize) -> i32;
    fn fopen(path: *const u8, mode: *const u8) -> File;
    fn _fileno(p: File) -> i32;
    fn _read(fd: i32, dst: *mut u8, n: u32) -> i32;
    fn _filelengthi64(fd: i32) -> i64;
    fn fclose(p: File) -> i32;
    fn fread(dst: *mut u8, w: usize, n: usize, p: File) -> usize;
    fn fwrite(src: *const u8, w: usize, n: usize, p: File) -> usize;
    fn fseek(p: File, offset: i32, origin: i32) -> i32;
    fn ftell(p: File) -> i32;
    fn fgetpos(p: File, at: *mut i64) -> i32;
    fn fsetpos(p: File, at: *const i64) -> i32;
    fn ferror(p: File) -> i32;
    fn feof(p: File) -> i32;
    fn ungetc(c: i32, p: File) -> i32;
    fn getc(p: File) -> i32;
    fn setvbuf(p: File, buf: *mut u8, mode: i32, size: usize) -> i32;
    fn fflush(p: File) -> i32;
    fn remove(path: *const u8) -> i32;
    fn rename(a: *const u8, b: *const u8) -> i32;
    fn _setjmp(buf: *mut u8, frame: usize) -> i32;
    fn longjmp(buf: *mut u8, value: i32) -> !;
    fn _lock(n: i32);
    fn _unlock(n: i32);
    fn signal(sig: i32, action: usize) -> usize;
    fn raise(sig: i32) -> i32;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}
unsafe extern "C" fn cmp(a: *const i32, b: *const i32) -> i32 {
    unsafe { *a - *b }
}
static mut HANDLED: i32 = 0;
unsafe extern "C" fn handler(n: i32) {
    unsafe { HANDLED = n }
}

// Keep the returns-twice continuation entirely in assembly. The frame
// has 32 bytes of home space, 256 for the jump buffer and alignment.
#[unsafe(naked)]
unsafe extern "C" fn transfer() -> i32 {
    core::arch::naked_asm!(
 "sub rsp,296","lea rcx,[rsp+32]","xor edx,edx","call {save}",
 "test eax,eax","jnz 2f","lea rcx,[rsp+32]","xor edx,edx","call {restore}",
 "2:","add rsp,296","ret",save=sym _setjmp,restore=sym longjmp)
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut failures = 0;
    let mut check = |label: &str, ok: bool| {
        let mut line = [0u8; 64];
        let n = label.len();
        line[..n].copy_from_slice(label.as_bytes());
        line[n] = 61;
        line[n + 1] = 48 + ok as u8;
        line[n + 2] = 10;
        unsafe {
            OutputDebugStringA(line.as_ptr());
            WriteFile(
                GetStdHandle(-11i32 as u32),
                line.as_ptr(),
                (n + 3) as u32,
                &mut 0,
                0,
            );
        }
        failures += u32::from(!ok);
    };
    unsafe {
        let mut n = 0;
        let (mut argv, mut env) = (ptr::null_mut(), ptr::null_mut());
        check(
            "argv",
            __getmainargs(&mut n, &mut argv, &mut env, 0, &0) == 0
                && n >= 1
                && !argv.is_null()
                && (*argv.add(n as usize)).is_null()
                && !env.is_null()
                && !_acmdln.is_null()
                && !__initenv.is_null()
                && _sys_nerr == 43,
        );
        let key = b"DEADOS_CRT_PROBE\0".as_ptr();
        let set = _putenv(b"DEADOS_CRT_PROBE=one\0".as_ptr());
        let var = getenv(key);
        check(
            "putenv",
            set == 0 && !var.is_null() && strcmp(var, b"one\0".as_ptr()) == 0,
        );
        check(
            "unset",
            _putenv(b"DEADOS_CRT_PROBE=\0".as_ptr()) == 0 && getenv(key).is_null(),
        );
        let a = calloc(8, 4);
        check(
            "calloc",
            !a.is_null() && a.cast::<u64>().read() == 0 && *a.add(31) == 0,
        );
        if !a.is_null() {
            *a = 45;
            let b = realloc(a, 220);
            check("realloc", !b.is_null() && *b == 45);
            free(if b.is_null() { a } else { b })
        }
        let copy = _strdup(b"xYz\0".as_ptr());
        check(
            "strings",
            !copy.is_null() && _stricmp(_strrev(copy), b"zyx\0".as_ptr()) == 0,
        );
        free(copy);
        let mut bytes = [0u8; 512];
        let out = bytes.as_mut_ptr();
        let mut end = ptr::null_mut();
        check(
            "numbers",
            strcmp(_itoa(-154, out, 10), b"-154\0".as_ptr()) == 0
                && strtol(b" -0x2ax\0".as_ptr(), &mut end, 0) == -42
                && *end == 120
                && atof(b" 1.25e2!\0".as_ptr()) == 125.0,
        );
        let mut list = [4, -2, 7, 0, 3, -2];
        qsort(list.as_mut_ptr(), 6, 4, cmp);
        check(
            "sort",
            list == [-2, -2, 0, 3, 4, 7]
                && bsearch(&3, list.as_ptr(), 6, 4, cmp) == list.as_mut_ptr().add(3),
        );
        srand(1);
        check("rand", rand() == 41 && rand() == 18467);
        let old = _controlfp(0, 0);
        check(
            "round",
            _controlfp(0x100, 0x300) & 0x300 == 0x100 && _controlfp(old, 0x300) == old,
        );
        _lock(8);
        _lock(8);
        _unlock(8);
        _unlock(8);
        check("longjmp", transfer() == 1);
        let prev = signal(15, handler as *const () as usize);
        check(
            "raise",
            prev != usize::MAX && raise(15) == 0 && HANDLED == 15,
        );
        signal(15, prev);
        let expected = b"ok -42 000a 2.50 4294967297 %\0";
        let used = sprintf(
            out,
            b"%s %d %04x %.2f %I64u %%\0".as_ptr(),
            b"ok\0".as_ptr(),
            -42i32,
            10u32,
            2.5f64,
            4294967297u64,
        );
        check(
            "sprintf",
            used == expected.len() as i32 - 1 && strcmp(out, expected.as_ptr()) == 0,
        );
        let mut w = [0u16; 12];
        check(
            "wide",
            _snwprintf(w.as_mut_ptr(), 12, [37u16, 100, 0].as_ptr(), 345i32) == 3
                && w[..4] == [51, 52, 53, 0],
        );
        let fmt = b"%d\0".as_ptr();
        let args = [1234u64];
        bytes.fill(0xff);
        check(
            "exact",
            _vsnprintf(out, 4, fmt, args.as_ptr()) == 4 && bytes[..5] == [49, 50, 51, 52, 255],
        );
        bytes.fill(0xff);
        check(
            "truncated",
            _vsnprintf(out, 3, fmt, args.as_ptr()) == -1 && bytes[..4] == [49, 50, 51, 255],
        );
        let mut value = 0i32;
        let mut real = 0f32;
        check(
            "sscanf",
            sscanf(
                b"42 2.5 xyz\0".as_ptr(),
                b"%d %f %3s\0".as_ptr(),
                &raw mut value,
                &raw mut real,
                out,
            ) == 3
                && value == 42
                && real == 2.5
                && bytes[..4] == *b"xyz\0",
        );
        let mut t = 0;
        check("time", _time64(&mut t) > 0 && t > 0);
        let tm = _gmtime64(&0);
        check(
            "gmtime",
            !tm.is_null() && strcmp(asctime(tm), b"Thu Jan 01 00:00:00 1970\n\0".as_ptr()) == 0,
        );
        let cwd = _getcwd(ptr::null_mut(), 0);
        check("cwd", !cwd.is_null() && *cwd != 0);
        free(cwd);
        let mut st = [0u64; 7];
        let mut d = [0u64; 38];
        let len = GetModuleFileNameA(0, out, 512);
        check(
            "stat",
            len > 0 && len < 512 && _stat64(out, st.as_mut_ptr()) == 0 && st[3] > 0,
        );
        let h = _findfirst64(out, d.as_mut_ptr());
        check(
            "find",
            h != -1 && d[4] == st[3] && _findnext64(h, d.as_mut_ptr()) == -1,
        );
        check("closefind", h != -1 && _findclose(h) == 0);
        // Read a known prefix through separate streams. The AMD64 legacy
        // FILE stores the next byte pointer at 0 and the unread count at 8.
        let mut prefix = [0u8; 64];
        let f = fopen(out, b"rb\0".as_ptr());
        check("prefix_open", !f.is_null());
        if !f.is_null() {
            check(
                "prefix",
                fread(prefix.as_mut_ptr(), 1, prefix.len(), f) == prefix.len(),
            );
            check("prefix_close", fclose(f) == 0);
        }
        let f = fopen(out, b"rb\0".as_ptr());
        check("reopen", !f.is_null());
        if !f.is_null() {
            let mut caller = [0xccu8; 18];
            let buf = caller.as_mut_ptr().add(1);
            check(
                "read_ahead",
                setvbuf(f, buf, 0, 16) == 0
                    && getc(f) == 77
                    && f.cast::<*mut u8>().read() == buf.add(1)
                    && f.add(8).cast::<i32>().read() == 15
                    && caller[1..17] == prefix[..16],
            );
            let mut tmp = [0u8; 48];
            check(
                "cross_buffer",
                fread(tmp.as_mut_ptr(), 3, 7, f) == 7
                    && tmp[..21] == prefix[1..22]
                    && ftell(f) == 22,
            );
            check(
                "relative_seek",
                fseek(f, -10, 1) == 0 && ftell(f) == 12 && getc(f) == prefix[12] as i32,
            );
            check(
                "push_seek",
                ungetc(88, f) == 88
                    && ftell(f) == 12
                    && fseek(f, 2, 1) == 0
                    && getc(f) == prefix[14] as i32,
            );
            check(
                "bulk_tail",
                fread(tmp.as_mut_ptr(), 1, 48, f) == 48 && tmp == prefix[15..63] && ftell(f) == 63,
            );
            check(
                "short_item",
                fseek(f, -3, 2) == 0
                    && fread(tmp.as_mut_ptr(), 2, 2, f) == 1
                    && feof(f) != 0
                    && ferror(f) == 0
                    && ftell(f) as u64 == st[3],
            );
            check(
                "reset_eof",
                fseek(f, 0, 0) == 0 && feof(f) == 0 && getc(f) == 77,
            );
            check(
                "caller_close",
                fclose(f) == 0 && caller[0] == 0xcc && caller[17] == 0xcc,
            );
        }
        let f = fopen(out, b"rb\0".as_ptr());
        check("unbuffered_open", !f.is_null());
        if !f.is_null() {
            check("unbuffered_mode", setvbuf(f, ptr::null_mut(), 4, 0) == 0);
            check(
                "unbuffered",
                getc(f) == 77 && ftell(f) == 1 && getc(f) == 90,
            );
            let mut byte = 0;
            check(
                "descriptor",
                _read(_fileno(f), &mut byte, 1) == 1 && byte == prefix[2],
            );
            check("unbuffered_close", fclose(f) == 0);
        }
        let f = fopen(out, b"rb\0".as_ptr());
        check(
            "open",
            !f.is_null() && _filelengthi64(_fileno(f)) == st[3] as i64,
        );
        if !f.is_null() {
            let mut pos = 0;
            check(
                "read",
                fread(out, 1, 2, f) == 2
                    && bytes[..2] == *b"MZ"
                    && fgetpos(f, &mut pos) == 0
                    && pos == 2,
            );
            check("default_buffer", f.add(8).cast::<i32>().read() > 0);
            check(
                "invalid_seek",
                fseek(f, 1, 3) != 0 && ftell(f) == 2 && getc(f) == prefix[2] as i32,
            );
            check(
                "seek",
                fseek(f, 0, 2) == 0
                    && ftell(f) == st[3] as i32
                    && getc(f) == -1
                    && feof(f) != 0
                    && ferror(f) == 0,
            );
            check(
                "pushback",
                fsetpos(f, &pos) == 0
                    && feof(f) == 0
                    && ungetc(65, f) == 65
                    && getc(f) == 65
                    && ftell(f) == 2,
            );
            check("close", fclose(f) == 0);
        }
        // Place private scratch files beside this executable in the test directory.
        let mut path = [0u8; 512];
        let mut dest = [0u8; 512];
        let length = GetModuleFileNameA(0, path.as_mut_ptr(), 512) as usize;
        let at = path[..length].iter().rposition(|&b| b == 92).unwrap() + 1;
        dest[..at].copy_from_slice(&path[..at]);
        path[at..at + 10].copy_from_slice(b"probe.tmp\0");
        dest[at..at + 10].copy_from_slice(b"probe.out\0");
        let a = path.as_ptr();
        let b = dest.as_ptr();
        if _stat64(a, st.as_mut_ptr()) != 0 && _stat64(b, st.as_mut_ptr()) != 0 {
            let f = fopen(a, b"w+b\0".as_ptr());
            check("create", !f.is_null());
            if !f.is_null() {
                check(
                    "buffer",
                    setvbuf(f, ptr::null_mut(), 0, 512) == 0
                        && fwrite(b"abc".as_ptr(), 1, 3, f) == 3
                        && fflush(f) == 0
                        && fseek(f, 0, 0) == 0
                        && fread(out, 1, 3, f) == 3
                        && bytes[..3] == *b"abc",
                );
                check(
                    "update",
                    fseek(f, 0, 0) == 0
                        && getc(f) == 97
                        && fseek(f, 0, 1) == 0
                        && fwrite(b"Z".as_ptr(), 1, 1, f) == 1
                        && fseek(f, 0, 0) == 0
                        && fread(out, 1, 3, f) == 3
                        && bytes[..3] == *b"aZc",
                );
                check(
                    "text_fixture",
                    fseek(f, 0, 0) == 0 && fwrite(b"x\r\ny\rz\x1aq".as_ptr(), 1, 8, f) == 8,
                );
                check("update_close", fclose(f) == 0);
                let f = fopen(a, b"rt\0".as_ptr());
                check("text_open", !f.is_null());
                if !f.is_null() {
                    check(
                        "text_boundary",
                        setvbuf(f, ptr::null_mut(), 0, 2) == 0
                            && fread(out, 1, 8, f) == 5
                            && bytes[..5] == *b"x\ny\rz"
                            && feof(f) != 0,
                    );
                    check("text_close", fclose(f) == 0);
                }
                let renamed = rename(a, b) == 0;
                check("rename", renamed);
                check("remove", remove(if renamed { b } else { a }) == 0);
            }
        }
        let mut caps = [0; 2];
        check(
            "timer",
            timeGetDevCaps(caps.as_mut_ptr(), 4) == 97
                && timeGetDevCaps(caps.as_mut_ptr(), 8) == 0
                && caps == [1, 1000000],
        );
        let mut ids = [0; 1024];
        let mut used = 0;
        let pid = GetCurrentProcessId();
        check(
            "psapi",
            EnumProcesses(ids.as_mut_ptr(), 4096, &mut used) != 0
                && used <= 4096
                && used % 4 == 0
                && ids[..used as usize / 4].contains(&pid),
        );
        let snap = CreateToolhelp32Snapshot(2, 0);
        let mut entry = [0u64; 38];
        entry[0] = 304;
        let mut found = false;
        let mut ok = Process32First(snap, entry.as_mut_ptr());
        while ok != 0 {
            if entry[1] as u32 == pid {
                found = true;
                break;
            }
            ok = Process32Next(snap, entry.as_mut_ptr())
        }
        check("toolhelp", CloseHandle(snap) != 0 && found);
        check("cp1252", IsDBCSLeadByteEx(1252, 0x81) == 0);
        ExitProcess(failures)
    }
}
