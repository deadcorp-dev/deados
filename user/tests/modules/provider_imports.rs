//! Standalone AMD64 probe. Link provider_version.rc into this executable.
//! Capture stdout on Windows and debug strings in the guest.
#![no_std]
#![no_main]
mod provider_exceptions;
mod provider_cert;
mod provider_jobs;
mod provider_midi;
mod provider_native;
mod provider_sockets;
mod provider_apartment;
mod provider_threads;
mod provider_volumes;
mod provider_completion;
mod provider_toolchain;
mod provider_pipes;
mod provider_serial;
mod provider_directory;
mod provider_local_process;
mod provider_console;
mod provider_dwrite;
mod provider_internet;
mod provider_bootstrap;
mod provider_access;
mod provider_argv;
mod provider_token;
mod provider_description;
mod provider_station;
mod provider_tracing;
mod provider_message;
mod provider_window_store;
mod provider_userenv;
mod provider_shell_features;
mod provider_winrt;
mod provider_dpi;
mod provider_automation;
mod provider_iphelper;
mod provider_session;
mod provider_digitizer;
mod provider_monitors;
mod provider_dispatcher_capacity;
mod provider_raw_input;
mod provider_notifications;
mod provider_known_folders;
mod provider_power_info;
mod provider_accounts;
mod provider_legacy_system;
mod provider_tbs;
mod provider_keyboard;
mod provider_display_dc;
mod provider_gui_count;
mod provider_restart;
mod provider_screen_dc;
mod provider_interrupt_time;
mod provider_netapi;
mod provider_regions;
mod provider_pdh;
mod provider_setup;
mod provider_inherit;
mod provider_dxgi;
mod provider_spec;
mod provider_ansi_load;
mod provider_tree;
mod provider_association;
mod provider_dib;
mod provider_classic;
mod provider_hash;
mod provider_waits;
mod provider_wave;
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
use core::ptr::{null, null_mut};
type H = usize;
#[link(name = "winmm", kind = "raw-dylib")]
unsafe extern "system" {
    fn timeBeginPeriod(ms: u32) -> u32;
    fn timeEndPeriod(ms: u32) -> u32;
    fn timeGetTime() -> u32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn ExitProcess(code: u32) -> !;
    fn GetStdHandle(which: u32) -> H;
    fn WriteFile(h: H, p: *const u8, n: u32, written: *mut u32, ov: H) -> i32;
    fn OutputDebugStringA(s: *const u8);
    fn GetLastError() -> u32;
    fn CloseHandle(h: H) -> i32;
    fn GetWindowsDirectoryA(s: *mut u8, n: u32) -> u32;
    fn GetWindowsDirectoryW(s: *mut u16, n: u32) -> u32;
    fn GetTempPathA(n: u32, s: *mut u8) -> u32;
    fn GetTempFileNameA(d: *const u8, p: *const u8, id: u32, o: *mut u8) -> u32;
    fn DeleteFileA(p: *const u8) -> i32;
    fn FindFirstFileExA(p: *const u8, l: u32, out: *mut u32, k: u32, f: H, flags: u32) -> H;
    fn FindNextFileA(h: H, out: *mut u32) -> i32;
    fn FindClose(h: H) -> i32;
    fn SetEnvironmentVariableA(k: *const u8, v: *const u8) -> i32;
    fn GetEnvironmentVariableA(k: *const u8, v: *mut u8, n: u32) -> u32;
    fn QueryFullProcessImageNameW(h: H, f: u32, out: *mut u16, n: *mut u32) -> i32;
    fn QueryFullProcessImageNameA(h: H, f: u32, out: *mut u8, n: *mut u32) -> i32;
    fn QueryProcessCycleTime(h: H, cycles: *mut u64) -> i32;
    fn ProcessIdToSessionId(pid: u32, id: *mut u32) -> i32;
    fn WTSGetActiveConsoleSessionId() -> u32;
    fn QueryDosDeviceW(name: *const u16, out: *mut u16, len: u32) -> u32;
    fn GetPackagesByPackageFamily(
        family: *const u16,
        count: *mut u32,
        names: H,
        len: *mut u32,
        buf: H,
    ) -> i32;
    fn GetPackagePathByFullName(name: *const u16, len: *mut u32, out: H) -> i32;
    fn EnumResourceNamesW(
        h: H,
        kind: H,
        callback: unsafe extern "system" fn(H, H, H, *mut u32) -> i32,
        user: *mut u32,
    ) -> i32;
    fn GetProcessId(h: H) -> u32;
    fn GetCurrentProcessId() -> u32;
    fn IsWow64Process(h: H, v: *mut i32) -> i32;
    fn CheckRemoteDebuggerPresent(h: H, v: *mut i32) -> i32;
    fn GetProcessHandleCount(h: H, v: *mut u32) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> H;
    fn Module32FirstW(h: H, m: *mut u64) -> i32;
    fn Module32NextW(h: H, m: *mut u64) -> i32;
    fn K32EnumProcessModules(h: H, l: *mut H, cb: u32, n: *mut u32) -> i32;
    fn K32GetModuleInformation(h: H, base: H, m: *mut H, cb: u32) -> i32;
    fn K32GetMappedFileNameW(h: H, addr: H, p: *mut u16, n: u32) -> u32;
    fn K32GetModuleFileNameExW(h: H, base: H, v: *mut u16, n: u32) -> u32;
    fn RtlPcToFileHeader(pc: H, out: *mut H) -> H;
    fn GetModuleHandleA(name: *const u8) -> H;
    fn GetModuleHandleExA(flags: u32, name: *const u8, result: *mut H) -> i32;
    fn GetModuleFileNameW(h: H, p: *mut u16, n: u32) -> u32;
    fn CreateFileMappingA(h: H, sa: H, protect: u32, hi: u32, lo: u32, name: *const u8) -> H;
    fn GetProcessInformation(process: H, class: u32, out: *mut u32, len: u32) -> i32;
    fn SetProcessInformation(process: H, class: u32, value: *const u32, len: u32) -> i32;
    fn SetThreadInformation(thread: H, class: u32, value: *const u32, len: u32) -> i32;
    fn GetProcessMitigationPolicy(process: H, class: u32, out: *mut u32, len: usize) -> i32;
    fn SetProcessMitigationPolicy(class: u32, value: *const u32, len: usize) -> i32;
    fn SetProcessShutdownParameters(level: u32, flags: u32) -> i32;
    fn GetProductInfo(major: u32, minor: u32, sp: u32, spminor: u32, out: *mut u32) -> i32;
    fn PowerCreateRequest(reason: *const H) -> H;
    fn PowerSetRequest(handle: H, kind: u32) -> i32;
    fn PowerClearRequest(handle: H, kind: u32) -> i32;
    fn DuplicateHandle(
        source: H,
        h: H,
        dest: H,
        out: *mut H,
        access: u32,
        inherit: i32,
        flags: u32,
    ) -> i32;
    fn GetSystemFirmwareTable(provider: u32, id: u32, data: *mut u8, len: u32) -> u32;
    fn GetSystemPowerStatus(out: *mut u32) -> i32;
    fn VirtualLock(address: H, bytes: usize) -> i32;
    fn VirtualUnlock(address: H, bytes: usize) -> i32;
    fn DiscardVirtualMemory(address: H, bytes: usize) -> u32;
    fn PrefetchVirtualMemory(
        process: H,
        count: usize,
        ranges: *const [usize; 2],
        flags: u32,
    ) -> i32;
    fn K32QueryWorkingSetEx(process: H, out: *mut [usize; 2], bytes: u32) -> i32;
    fn VirtualAllocEx(h: H, p: H, n: usize, flags: u32, protect: u32) -> H;
    fn VirtualFreeEx(h: H, p: H, n: usize, flags: u32) -> i32;
    fn GetGeoInfoW(id: i32, kind: u32, out: *mut u16, n: i32, lang: u16) -> i32;
    fn GetUserGeoID(class: u32) -> i32;
    fn FoldStringW(flags: u32, src: *const u16, n: i32, out: *mut u16, cap: i32) -> i32;
    fn GetNumberFormatEx(
        locale: *const u16,
        flags: u32,
        src: *const u16,
        style: *const u64,
        out: *mut u16,
        n: i32,
    ) -> i32;
    fn GetCurrencyFormatEx(
        locale: *const u16,
        flags: u32,
        src: *const u16,
        style: *const u64,
        out: *mut u16,
        n: i32,
    ) -> i32;
    fn CompareStringOrdinal(a: *const u16, n: i32, b: *const u16, m: i32, ignore: i32) -> i32;
    fn GetUserDefaultLocaleName(out: *mut u16, n: i32) -> i32;
    fn GetSystemDefaultLCID() -> u32;
    fn GetUserDefaultLangID() -> u16;
    fn GetUserDefaultUILanguage() -> u16;
    fn GetThreadLocale() -> u32;
    fn LCIDToLocaleName(id: u32, out: *mut u16, n: i32, f: u32) -> i32;
    fn LocaleNameToLCID(name: *const u16, f: u32) -> u32;
    fn ResolveLocaleName(name: *const u16, out: *mut u16, n: i32) -> i32;
    fn EnumSystemLocalesEx(
        cb: unsafe extern "system" fn(*mut u16, u32, isize) -> i32,
        f: u32,
        p: isize,
        r: H,
    ) -> i32;
    fn GetUserPreferredUILanguages(f: u32, n: *mut u32, out: *mut u16, cap: *mut u32) -> i32;
    fn GetThreadPreferredUILanguages(f: u32, n: *mut u32, out: *mut u16, cap: *mut u32) -> i32;
    fn GetDateFormatEx(
        name: *const u16,
        f: u32,
        t: *const u16,
        fmt: *const u16,
        out: *mut u16,
        n: i32,
        cal: H,
    ) -> i32;
    fn GetTimeFormatEx(
        name: *const u16,
        f: u32,
        t: *const u16,
        fmt: *const u16,
        out: *mut u16,
        n: i32,
    ) -> i32;
    fn GetCurrentThreadStackLimits(low: *mut H, high: *mut H);
    fn GetLogicalProcessorInformation(p: *mut u8, n: *mut u32) -> i32;
    fn GetLogicalProcessorInformationEx(rel: u32, p: *mut u8, n: *mut u32) -> i32;
    fn GetActiveProcessorCount(group: u16) -> u32;
    fn GetMaximumProcessorCount(group: u16) -> u32;
    fn GetMaximumProcessorGroupCount() -> u16;
    fn GetFirmwareType(out: *mut u32) -> i32;
    fn GetComputerNameW(out: *mut u16, len: *mut u32) -> i32;
    fn GetComputerNameExW(k: u32, out: *mut u16, len: *mut u32) -> i32;
    fn GetProcessHeaps(n: u32, out: *mut H) -> u32;
    fn GetProcessHeap() -> H;
    fn HeapCreate(flags: u32, initial: usize, maximum: usize) -> H;
    fn HeapDestroy(heap: H) -> i32;
    fn HeapLock(heap: H) -> i32;
    fn HeapUnlock(heap: H) -> i32;
    fn HeapAlloc(heap: H, flags: u32, n: usize) -> *mut u8;
    fn HeapReAlloc(heap: H, flags: u32, p: *mut u8, n: usize) -> *mut u8;
    fn HeapSize(heap: H, flags: u32, p: *mut u8) -> usize;
    fn HeapFree(heap: H, flags: u32, p: *mut u8) -> i32;
    fn SleepEx(ms: u32, alert: i32) -> u32;
    fn InitOnceBeginInitialize(o: *mut H, f: u32, pending: *mut i32, ctx: *mut H) -> i32;
    fn InitOnceComplete(o: *mut H, f: u32, ctx: H) -> i32;
    fn CreateWaitableTimerExW(sa: H, name: *const u16, flags: u32, access: u32) -> H;
    fn SetWaitableTimer(h: H, due: *const i64, period: i32, cb: H, ctx: H, resume: i32) -> i32;
    fn WaitForSingleObject(h: H, ms: u32) -> u32;
    fn LocalFileTimeToFileTime(local: *const u64, utc: *mut u64) -> i32;
    fn FileTimeToLocalFileTime(utc: *const u64, local: *mut u64) -> i32;
}
#[link(name = "version", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetFileVersionInfoSizeW(p: *const u16, h: *mut u32) -> u32;
    fn GetFileVersionInfoW(p: *const u16, h: u32, n: u32, b: *mut u8) -> i32;
    fn VerQueryValueW(b: *const u8, p: *const u16, val: *mut *const u8, len: *mut u32) -> i32;
}
fn record(key: &str, n: u32) {
    let mut line = [0u8; 72];
    for (i, c) in key.bytes().enumerate() {
        line[i] = c;
    }
    let i = key.len();
    line[i] = b'=';
    for j in 0..8 {
        line[i + 1 + j] = b"0123456789abcdef"[((n >> (28 - j * 4)) & 15) as usize];
    }
    line[i + 9] = 10;
    unsafe {
        OutputDebugStringA(line.as_ptr());
        let h = GetStdHandle(-11i32 as u32);
        if h != 0 && h != usize::MAX {
            WriteFile(h, line.as_ptr(), (i + 10) as u32, &mut 0, 0);
        }
    }
}
const fn w<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut v = [0; N];
    let mut i = 0;
    while i < N {
        v[i] = s[i] as u16;
        i += 1;
    }
    v
}
unsafe extern "system" fn locale(name: *mut u16, _: u32, p: isize) -> i32 {
    unsafe {
        if !name.is_null() {
            *(p as *mut u32) += 1;
        }
    }
    0
}

unsafe extern "system" fn resource(_: H, kind: H, name: H, user: *mut u32) -> i32 {
    if kind == 16 && name == 1 {
        unsafe {
            *user += 1;
        }
    }
    1
}
unsafe fn run() -> ! {
    unsafe {
        let cmd = GetCommandLineW();
        let mut length = 0;
        while cmd.add(length).read_volatile() != 0 {
            length += 1;
        }
        if length == 33 && *cmd.add(32) == 105 && *cmd.add(31) == 32 {
            ExitProcess(provider_inherit::child(cmd.add(7)));
        }
        if length >= 2 && *cmd.add(length - 2) == 32 && *cmd.add(length - 1) == 99 {
            ExitProcess(provider_console::child());
        }
        if length >= 2 && *cmd.add(length - 2) == 32 && *cmd.add(length - 1) == 113 {
            ExitProcess(provider_jobs::child());
        }
        if length == 8 && core::slice::from_raw_parts(cmd,8)==w(b"ct.exe r") {
            ExitProcess(provider_station::child());
        }
        if length >= 2 && *cmd.add(length - 2) == 32 && *cmd.add(length - 1) == 106 {
            SleepEx(15000, 0);
            ExitProcess(3);
        }
        let mut out = [0u16; 520];
        let p = out.as_mut_ptr();
        let mut a = [0u8; 520];
        let b = a.as_mut_ptr();
        let mut n: u32;
        let mut h = 0;
        let mut count = 0;
        let mut result = 0;
        macro_rules! check {
            ($k:expr,$e:expr) => {{
                let ok = $e;
                record($k, ok as u32);
                if !ok {
                    result += 1;
                }
            }};
        }
        let mut size = 0;
        let mut topology = [0u64; 4096];
        let buf = topology.as_mut_ptr().cast::<u8>();
        let active = GetActiveProcessorCount(0);
        check!(
            "cpu-size",
            GetLogicalProcessorInformation(null_mut(), &mut size) == 0
                && GetLastError() == 122
                && size > 0
                && size % 32 == 0
        );
        check!(
            "cpu-info",
            size <= 32768
                && GetLogicalProcessorInformation(buf, &mut size) != 0
                && topology[..size as usize / 8]
                    .chunks_exact(4)
                    .filter(|r| r[1] as u32 == 0)
                    .fold(0u64, |m, r| m | r[0])
                    .count_ones()
                    == active
        );
        size = 0;
        check!(
            "core-size",
            GetLogicalProcessorInformationEx(0, null_mut(), &mut size) == 0
                && GetLastError() == 122
                && size > 0
                && size % 48 == 0
        );
        check!(
            "core-mask",
            size <= 32768
                && GetLogicalProcessorInformationEx(0, buf, &mut size) != 0
                && topology[..size as usize / 8]
                    .chunks_exact(6)
                    .filter(|r| r[0] == 48u64 << 32)
                    .fold(0u64, |m, r| m | r[4])
                    .count_ones()
                    == active
        );
        size = 32768;
        check!(
            "group",
            GetLogicalProcessorInformationEx(4, buf, &mut size) != 0
                && size >= 80
                && (topology[4] >> 8) as u8 as u32 == active
                && topology[9].count_ones() == active
        );
        size = 32768;
        check!(
            "all-cpu",
            GetLogicalProcessorInformationEx(65535, buf, &mut size) != 0 && size >= 176
        );
        let tick = timeGetTime();
        check!(
            "period",
            timeBeginPeriod(1) == 0
                && timeBeginPeriod(1) == 0
                && timeEndPeriod(1) == 0
                && timeEndPeriod(1) == 0
                && timeEndPeriod(1) == 97
        );
        check!(
            "period-zero",
            timeBeginPeriod(0) == 97 && timeEndPeriod(0) == 97
        );
        check!(
            "elapsed",
            SleepEx(20, 0) == 0 && timeGetTime().wrapping_sub(tick) > 0
        );
        let region = GetUserGeoID(16);
        check!(
            "home-geo",
            region > 0 && GetGeoInfoW(region, 4, p, 520, 0) == 3
        );
        check!(
            "geo",
            GetGeoInfoW(244, 5, p, 520, 0) == 4 && out.starts_with(&w(b"USA\0"))
        );
        let en = w(b"en-US\0");
        let text = w(b"-9876.545\0");
        let s = text.as_ptr();
        let loc = en.as_ptr();
        check!(
            "number",
            GetNumberFormatEx(loc, 0, s, null(), null_mut(), 0) == 10
                && GetNumberFormatEx(loc, 0, s, null(), p, 10) == 10
                && out.starts_with(&w(b"-9,876.55\0"))
        );
        check!(
            "currency",
            GetCurrencyFormatEx(loc, 0, s, null(), p, 520) == 12
                && out.starts_with(&w(b"($9,876.55)\0"))
        );
        check!(
            "round-carry",
            GetNumberFormatEx(loc, 0, w(b"999.999\0").as_ptr(), null(), p, 520) == 9
                && out.starts_with(&w(b"1,000.00\0"))
        );
        check!(
            "negative-zero",
            GetNumberFormatEx(loc, 0, w(b"-.004\0").as_ptr(), null(), p, 520) == 5
                && out.starts_with(&w(b"0.00\0"))
        );
        let dot = w(b".\0");
        let comma = w(b",\0");
        let custom = [
            2u64 | (1 << 32),
            32,
            dot.as_ptr() as u64,
            comma.as_ptr() as u64,
            1,
        ];
        check!(
            "grouping",
            GetNumberFormatEx(loc, 0, w(b"12345678\0").as_ptr(), custom.as_ptr(), p, 520) == 15
                && out.starts_with(&w(b"1,23,45,678.00\0"))
        );
        check!(
            "number-invalid",
            GetNumberFormatEx(loc, 0, w(b"1,2\0").as_ptr(), null(), p, 520) == 0
                && GetLastError() == 87
        );
        check!(
            "currency-short",
            GetCurrencyFormatEx(loc, 0, s, null(), p, 2) == 0 && GetLastError() == 122
        );
        check!(
            "fold-compose",
            FoldStringW(32, [101u16, 0x301, 0].as_ptr(), -1, p, 520) == 2
                && out[0] == 0xe9
                && out[1] == 0
        );
        check!(
            "fold-decompose",
            FoldStringW(64, [0xe9u16].as_ptr(), 1, p, 520) == 2 && out[0] == 101 && out[1] == 0x301
        );
        check!(
            "fold-ligature",
            FoldStringW(0x2000, [0xc6u16, 0xdf, 0].as_ptr(), -1, p, 520) == 5
                && out.starts_with(&w(b"AEss\0"))
        );
        check!(
            "fold-digits",
            FoldStringW(0x80, [0x662u16, 0xff13, 0].as_ptr(), -1, p, 520) == 3
                && out.starts_with(&w(b"23\0"))
        );
        check!(
            "fold-conflict",
            FoldStringW(0x60, s, -1, p, 520) == 0 && GetLastError() == 1004
        );
        let size = GetWindowsDirectoryW(null_mut(), 0);
        check!(
            "windir",
            size > 1
                && GetWindowsDirectoryW(p, 520) + 1 == size
                && GetWindowsDirectoryA(b, 520) + 1 == size
        );
        let name = c"DEADOS_PROVIDER_TEST".as_ptr().cast();
        check!(
            "env-set",
            SetEnvironmentVariableA(name, c"abc".as_ptr().cast()) != 0
        );
        check!("env-small", GetEnvironmentVariableA(name, b, 1) == 4);
        check!(
            "env-read",
            GetEnvironmentVariableA(name, b, 4) == 3 && a[0] == 97 && a[3] == 0
        );
        check!(
            "env-del",
            SetEnvironmentVariableA(name, null()) != 0
                && GetEnvironmentVariableA(name, b, 4) == 0
                && GetLastError() == 203
        );
        let base = GetModuleHandleA(null());
        check!(
            "module",
            base != 0 && GetModuleHandleExA(6, base as _, &mut h) != 0 && h == base
        );
        let me = H::MAX;
        let pid = GetCurrentProcessId();
        let mut sid = u32::MAX;
        check!(
            "session",
            ProcessIdToSessionId(pid, &mut sid) != 0 && sid == WTSGetActiveConsoleSessionId()
        );
        let mut cycles = 0;
        check!(
            "process-cycles",
            QueryProcessCycleTime(me, &mut cycles) != 0 && cycles > 0
        );
        let mut len = 520;
        check!(
            "process-image",
            QueryFullProcessImageNameW(me, 0, p, &mut len) != 0
                && len > 3
                && out[1] == 58
                && out[len as usize] == 0
        );
        let mut ansi_len = 520;
        check!(
            "process-ansi",
            QueryFullProcessImageNameA(me, 0, b, &mut ansi_len) != 0
                && ansi_len > 3
                && a[1] == 58
                && a[ansi_len as usize] == 0
        );
        let drive = [out[0], 58, 0];
        let devices = QueryDosDeviceW(drive.as_ptr(), p, 520);
        check!(
            "drive-target",
            devices > 3 && out.starts_with(&w(br"\Device\")) && out[devices as usize - 1] == 0
        );
        len = 520;
        check!(
            "process-native",
            QueryFullProcessImageNameW(me, 1, p, &mut len) != 0
                && out.starts_with(&w(br"\Device\"))
        );
        let (mut packages, mut capacity) = (0, 0);
        check!(
            "package-empty",
            GetPackagesByPackageFamily(
                w(b"DeadOS.Fixture_8wekyb3d8bbwe\0").as_ptr(),
                &mut packages,
                0,
                &mut capacity,
                0
            ) == 0
                && packages == 0
                && capacity == 0
        );
        check!(
            "package-missing",
            GetPackagePathByFullName(
                w(b"DeadOS.Fixture_1.2.3.4_x64__8wekyb3d8bbwe\0").as_ptr(),
                &mut capacity,
                0
            ) == 1168
        );
        check!(
            "package-invalid",
            GetPackagePathByFullName(w(b"invalid\0").as_ptr(), &mut capacity, 0) == 87
        );
        let mut resources = 0;
        check!(
            "resource-list",
            EnumResourceNamesW(base, 16, resource, &mut resources) != 0 && resources == 1
        );
        let mut flag = -1;
        check!("pid", GetProcessId(me) == pid && pid != 0);
        check!("bad-pid", GetProcessId(0) == 0 && GetLastError() == 6);
        check!("wow64", IsWow64Process(me, &mut flag) != 0 && flag == 0);
        flag = -1;
        check!(
            "debug",
            CheckRemoteDebuggerPresent(me, &mut flag) != 0 && flag == 0
        );
        let mut handles = 0;
        check!("handle-count", GetProcessHandleCount(me, &mut handles) != 0);
        let mut bytes = 0;
        let mut first = 0;
        check!(
            "enum-mod",
            K32EnumProcessModules(me, &mut first, 8, &mut bytes) != 0 && bytes > 8 && first == base
        );
        let mut info = [0usize; 3];
        let ok = K32GetModuleInformation(me, base, info.as_mut_ptr(), 8);
        record("small-module", if ok == 0 { GetLastError() } else { 0 });
        check!(
            "image",
            K32GetModuleInformation(me, base, info.as_mut_ptr(), 24) != 0
                && info[0] == base
                && info[1] as u32 > 0
                && info[2] >= base
                && info[2] < base + (info[1] as u32 as usize)
        );
        let mut file = 0;
        check!(
            "file-header",
            RtlPcToFileHeader(start as *const () as H, &mut file) == base && file == base
        );
        let mut image_name = [0u16; 520];
        let size = GetModuleFileNameW(base, p, 520);
        check!(
            "module-name",
            size > 0
                && K32GetModuleFileNameExW(me, base, image_name.as_mut_ptr(), 520) == size
                && (0..size as usize).all(|i| image_name[i] == out[i])
        );
        let mapped = K32GetMappedFileNameW(me, base + 1, image_name.as_mut_ptr(), 520);
        check!(
            "mapped-name",
            mapped > 8 && image_name.starts_with(&w(b"\\Device\\"))
        );
        let snap = CreateToolhelp32Snapshot(8, pid);
        check!("snapshot", snap != H::MAX);
        if snap != H::MAX {
            let mut now = 0;
            check!(
                "handle-added",
                GetProcessHandleCount(me, &mut now) != 0 && now > handles
            );
            let mut m = [0u64; 135];
            m[0] = 1080;
            let ok = Module32FirstW(snap, m.as_mut_ptr());
            check!(
                "mod-first",
                ok != 0
                    && m[1] as u32 == pid
                    && m[3] as H == base
                    && m[4] as u32 == info[1] as u32
                    && m[5] as H == base
            );
            record("mod-id", (m[0] >> 32) as u32);
            record("mod-usage", (m[1] >> 32) as u32);
            let mut total = 1;
            while total < 1024 && Module32NextW(snap, m.as_mut_ptr()) != 0 {
                total += 1
            }
            check!("mod-next", total > 1 && GetLastError() == 18);
            check!(
                "mod-rewind",
                Module32FirstW(snap, m.as_mut_ptr()) != 0
                    && m[5] as H == base
                    && CloseHandle(snap) != 0
            );
        }
        check!("temp-path", GetTempPathA(520, b) > 0);
        let mut temp = [0u8; 260];
        let path = temp.as_mut_ptr();
        let created = GetTempFileNameA(b, c"pt".as_ptr().cast(), 0, path);
        check!("temp-create", created != 0);
        if created != 0 {
            let mut data = [0u32; 80];
            let f = FindFirstFileExA(path, 1, data.as_mut_ptr(), 0, 0, 0);
            check!("find", f != usize::MAX && data[11] != 0);
            if f != usize::MAX {
                check!(
                    "find-end",
                    FindNextFileA(f, data.as_mut_ptr()) == 0 && GetLastError() == 18
                );
                check!("find-close", FindClose(f) != 0);
            }
            check!("delete", DeleteFileA(path) != 0);
        }
        let map = CreateFileMappingA(usize::MAX, 0, 4, 0, 4096, null());
        check!("mapping", map != 0 && CloseHandle(map) != 0);
        let mem = VirtualAllocEx(usize::MAX, 0, 8192, 0x3000, 4);
        if mem != 0 {
            let ranges = [[mem, 4096], [mem + 4096, 4096]];
            check!(
                "page-prefetch",
                PrefetchVirtualMemory(H::MAX, 2, ranges.as_ptr(), 0) != 0
            );
            check!(
                "page-lock",
                VirtualLock(mem + 4095, 2) != 0 && VirtualLock(mem, 1) != 0
            );
            let mut entries = [[mem, 0], [mem + 4096, 0], [0, 0]];
            let bits = 1 | 1 << 22;
            check!(
                "page-query",
                K32QueryWorkingSetEx(H::MAX, entries.as_mut_ptr(), 48) != 0
                    && entries[0][1] & bits == bits
                    && entries[1][1] & bits == bits
                    && entries[2][1] & 1 == 0
            );
            check!("page-unlock", VirtualUnlock(mem, 8192) != 0);
            check!(
                "page-twice",
                VirtualUnlock(mem, 8192) == 0 && GetLastError() == 158
            );
            (mem as *mut u32).write_volatile(145);
            check!("page-discard", DiscardVirtualMemory(mem, 4096) == 0);
            (mem as *mut u32).write_volatile(0);
            result += provider_exceptions::test(mem);
        }
        check!(
            "virtual",
            mem != 0 && *(mem as *const u32) == 0 && VirtualFreeEx(usize::MAX, mem, 0, 0x8000) != 0
        );
        let en = w(b"en-US\0");
        check!(
            "ordinal",
            CompareStringOrdinal(en.as_ptr(), -1, w(b"EN-us\0").as_ptr(), -1, 1) == 2
                && CompareStringOrdinal(en.as_ptr(), 2, en.as_ptr(), 3, 0) == 1
        );
        check!(
            "locale",
            LCIDToLocaleName(0x409, p, 520, 0) == 6
                && LocaleNameToLCID(p, 0) == 0x409
                && ResolveLocaleName(w(b"en\0").as_ptr(), p, 520) == 6
        );
        check!(
            "defaults",
            GetUserDefaultLocaleName(p, 520) > 0
                && GetSystemDefaultLCID() != 0
                && GetUserDefaultLangID() != 0
                && GetUserDefaultUILanguage() != 0
                && GetThreadLocale() != 0
        );
        check!(
            "enum",
            EnumSystemLocalesEx(locale, 0, (&raw mut count) as isize, 0) != 0 && count == 1
        );
        for f in [8, 4, 0x38, 0x34, 0x48] {
            let mut cap = 0;
            let ok = GetThreadPreferredUILanguages(f, &mut count, null_mut(), &mut cap);
            record("mui-flags", f);
            record("mui", if ok == 0 { 0 } else { (count << 16) | cap });
            if ok != 0
                && cap <= 520
                && GetThreadPreferredUILanguages(f, &mut count, p, &mut cap) != 0
            {
                let mut hash = 0u32;
                for &v in &out[..cap as usize] {
                    hash = hash.wrapping_mul(31).wrapping_add(v as u32);
                }
                record("mui-content", hash);
            }
        }
        n = 520;
        check!(
            "user-mui",
            GetUserPreferredUILanguages(8, &mut count, p, &mut n) != 0
                && count > 0
                && n >= 2
                && out[n as usize - 2] == 0
                && out[n as usize - 1] == 0
        );
        let t = [2026, 1, 1, 12, 16, 30, 1, 0];
        check!(
            "date",
            GetDateFormatEx(
                en.as_ptr(),
                0,
                t.as_ptr(),
                w(b"yyyy-MM-dd\0").as_ptr(),
                p,
                520,
                0
            ) == 11
                && out[3] == 54
        );
        check!(
            "time",
            GetTimeFormatEx(
                en.as_ptr(),
                0,
                t.as_ptr(),
                w(b"HH:mm:ss\0").as_ptr(),
                p,
                520
            ) == 9
                && out[1] == 54
        );
        let (mut low, mut high) = (0, 0);
        GetCurrentThreadStackLimits(&mut low, &mut high);
        let addr = (&raw const low) as H;
        check!("stack", addr >= low && addr < high);
        check!(
            "cpus",
            GetMaximumProcessorGroupCount() >= 1 && GetMaximumProcessorCount(0) > 0
        );
        check!("firmware", GetFirmwareType(&mut n) != 0 && n != 0);
        n = 520;
        check!("computer", GetComputerNameW(p, &mut n) != 0 && n > 0);
        n = 0;
        check!(
            "computer-ex",
            GetComputerNameExW(1, null_mut(), &mut n) == 0
                && GetLastError() == 234
                && n > 1
                && GetComputerNameExW(1, p, &mut n) != 0
        );
        let mut heaps = [0; 64];
        let k = GetProcessHeaps(64, heaps.as_mut_ptr());
        check!(
            "heaps",
            k > 0 && k <= 64 && heaps[..k as usize].contains(&GetProcessHeap())
        );
        let private = HeapCreate(0, 4096, 0);
        let fixed = HeapCreate(0, 4096, 65536);
        let total = GetProcessHeaps(64, heaps.as_mut_ptr());
        check!(
            "private-list",
            private != 0
                && fixed != 0
                && total == k + 2
                && total <= 64
                && heaps[..total as usize].contains(&private)
                && heaps[..total as usize].contains(&fixed)
        );
        if private != 0 && fixed != 0 {
            check!("fixed-limit", HeapAlloc(fixed, 0, 131072).is_null());
            check!("lock", HeapLock(private) != 0 && HeapLock(private) != 0);
            let block = HeapAlloc(private, 8, 32);
            if !block.is_null() {
                block.write(99);
                let larger = HeapReAlloc(private, 8, block, 131072);
                check!(
                    "grow-locked",
                    !larger.is_null()
                        && larger.read() == 99
                        && larger.add(131071).read() == 0
                        && HeapSize(private, 0, larger) >= 131072
                        && HeapFree(private, 0, larger) != 0
                );
            } else {
                check!("allocate", false)
            }
            check!(
                "unlock",
                HeapUnlock(private) != 0 && HeapUnlock(private) != 0
            );
            check!(
                "heap-teardown",
                !HeapAlloc(fixed, 0, 64).is_null()
                    && HeapDestroy(fixed) != 0
                    && HeapDestroy(private) != 0
                    && GetProcessHeaps(0, null_mut()) == k
            );
        }
        check!("sleep", SleepEx(1, 1) == 0 && SleepEx(0, 0) == 0);
        let mut once = 0;
        let mut pending = 0;
        let ok = InitOnceBeginInitialize(&mut once, 1, &mut pending, &mut h);
        let err = GetLastError();
        record("once-check", if ok != 0 { 0 } else { err });
        check!(
            "once-retry",
            InitOnceBeginInitialize(&mut once, 0, &mut pending, &mut h) != 0
                && pending != 0
                && InitOnceComplete(&mut once, 4, 0) != 0
        );
        check!(
            "once",
            InitOnceBeginInitialize(&mut once, 0, &mut pending, &mut h) != 0
                && pending != 0
                && InitOnceComplete(&mut once, 0, 16) != 0
                && InitOnceBeginInitialize(&mut once, 1, &mut pending, &mut h) != 0
                && pending == 0
                && h == 16
        );
        once = 0;
        check!(
            "async",
            InitOnceBeginInitialize(&mut once, 2, &mut pending, &mut h) != 0
                && InitOnceComplete(&mut once, 2, 32) != 0
                && InitOnceComplete(&mut once, 2, 48) == 0
        );
        let timer = CreateWaitableTimerExW(0, null(), 1, 0x1f0003);
        check!(
            "timer",
            timer != 0
                && SetWaitableTimer(timer, &-10000, 0, 0, 0, 0) != 0
                && WaitForSingleObject(timer, 1000) == 0
                && CloseHandle(timer) != 0
        );
        let epoch = 133800000000000000u64;
        let (mut local, mut utc) = (0, 0);
        check!(
            "localtime",
            FileTimeToLocalFileTime(&epoch, &mut local) != 0
                && LocalFileTimeToFileTime(&local, &mut utc) != 0
                && utc == epoch
        );
        let mut info = [0u32; 768];
        let data = info.as_mut_ptr().cast::<u8>();
        let mut value = null();
        GetModuleFileNameW(0, p, 520);
        let size = GetFileVersionInfoSizeW(p, &mut n);
        check!(
            "version",
            size != 0 && size <= 3072 && GetFileVersionInfoW(p, 0, size, data) != 0
        );
        if size != 0 && size <= 3072 {
            check!(
                "fixed",
                VerQueryValueW(data, w(b"\\\0").as_ptr(), &mut value, &mut n) != 0
                    && n == 52
                    && (value as *const u32).read_unaligned() == 0xfeef04bd
            );
            check!(
                "product",
                VerQueryValueW(
                    data,
                    w(b"\\StringFileInfo\\040904B0\\ProductName\0").as_ptr(),
                    &mut value,
                    &mut n
                ) != 0
                    && n >= 13
                    && value.read() == 80
            );
            check!(
                "translation",
                VerQueryValueW(
                    data,
                    w(b"\\VarFileInfo\\Translation\0").as_ptr(),
                    &mut value,
                    &mut n
                ) != 0
                    && n == 4
                    && value.cast::<u16>().read_unaligned() == 0x409
            );
            check!(
                "missing",
                VerQueryValueW(data, w(b"\\Missing\0").as_ptr(), &mut value, &mut n) == 0
            );
        }
        let base = w(b"kernelbase.dll\0");
        let kernel = w(b"kernel32.dll\0");
        for (tag, path) in [("version.base", base.as_ptr()), ("version.kernel", kernel.as_ptr())] {
            info.fill(0);
            let bytes = GetFileVersionInfoSizeW(path, &mut n);
            check!(tag, (52..=3072).contains(&bytes)
                && GetFileVersionInfoW(path, 0, bytes, data) != 0
                && VerQueryValueW(data, w(b"\\\0").as_ptr(), &mut value, &mut n) != 0
                && n == 52
                && value.cast::<u32>().read_unaligned() == 0xfeef04bd
                && value.cast::<u32>().add(2).read_unaligned() == 10 << 16);
        }
        result += provider_apartment::test();
        result += provider_threads::test();
        let cmd = GetCommandLineW();
        let mut n = 0;
        while cmd.add(n).read_volatile() != 0 {
            n += 1;
        }
        let guest = n >= 2 && *cmd.add(n - 2) == 32 && *cmd.add(n - 1) == 103;
        result += provider_dpi::test();
        result += provider_sockets::test(guest);
        result += provider_internet::test();
        result += provider_wave::test(guest);
        result += provider_midi::test(guest);
        result += provider_native::test();
        result += provider_volumes::test();
        result += provider_cert::test();
        result += provider_jobs::test();
        result += provider_completion::test();
        result += provider_toolchain::test();
        result += provider_pipes::test();
        result += provider_serial::test(guest);
        result += provider_directory::test();
        result += provider_local_process::test();
        result += provider_console::test(guest);
        result += provider_dwrite::test();
        result += provider_bootstrap::test();
        result += provider_access::test();
        result += provider_argv::test();
        result += provider_token::test();
        result += provider_description::test();
        result += provider_station::test();
        result += provider_tracing::test();
        result += provider_message::test();
        result += provider_userenv::test(guest);
        result += provider_shell_features::test();
        result += provider_winrt::test();
        result += provider_automation::test();
        result += provider_iphelper::test(guest);
        result += provider_session::test();
        result += provider_digitizer::test();
        result += provider_monitors::test();
        result += provider_dispatcher_capacity::test();
        result += provider_raw_input::test();
        result += provider_notifications::test();
        result += provider_known_folders::test();
        result += provider_power_info::test();
        result += provider_accounts::test();
        result += provider_legacy_system::test();
        result += provider_tbs::test();
        result += provider_keyboard::test();
        result += provider_display_dc::test();
        result += provider_gui_count::test();
        result += provider_restart::test();
        result += provider_screen_dc::test();
        result += provider_interrupt_time::test();
        result += provider_netapi::test();
        result += provider_regions::test();
        result += provider_pdh::test();
        result += provider_setup::test();
        result += provider_inherit::test();
        result += provider_dxgi::test();
        result += provider_spec::test();
        result += provider_ansi_load::test();
        result += provider_tree::test();
        result += provider_association::test(guest);
        result += provider_dib::test();
        result += provider_classic::test();
        result += provider_hash::test();
        result += provider_waits::test();
        let current = H::MAX;
        let mut machine = [0u32; 2];
        check!(
            "process-machine",
            GetProcessInformation(current, 9, machine.as_mut_ptr(), 8) != 0
                && machine[0] & 65535 == 0x8664
        );
        let mut priority = 0;
        check!(
            "process-memory",
            GetProcessInformation(current, 0, &mut priority, 4) != 0 && (1..=5).contains(&priority)
        );
        let mut actual = 0;
        check!(
            "process-priority",
            SetProcessInformation(current, 0, &3, 4) != 0
                && GetProcessInformation(current, 0, &mut actual, 4) != 0
                && actual == 3
                && SetProcessInformation(current, 0, &priority, 4) != 0
        );
        check!(
            "thread-memory",
            SetThreadInformation(current - 1, 0, &3, 4) != 0
                && SetThreadInformation(current - 1, 0, &5, 4) != 0
        );
        check!(
            "priority-invalid",
            SetThreadInformation(current - 1, 0, &6, 4) == 0
                && SetProcessInformation(current, 0, &6, 4) == 0
        );
        check!(
            "shutdown-order",
            SetProcessShutdownParameters(0x270, 1) != 0
                && SetProcessShutdownParameters(0x280, 0) != 0
        );
        let mut product = u32::MAX;
        check!(
            "product-info",
            GetProductInfo(10, 0, 0, 0, &mut product) != 0 && product != u32::MAX
        );
        let mut power = [0xababababu32; 3];
        check!(
            "power-status",
            GetSystemPowerStatus(power.as_mut_ptr()) != 0
                && matches!(power[0] & 255, 0 | 1 | 255)
                && matches!((power[0] >> 16) & 255, 0..=100 | 255)
        );
        let reason = w(b"Provider test\0");
        let context = [1usize << 32, reason.as_ptr() as H, 0, 0];
        let request = PowerCreateRequest(context.as_ptr());
        let mut copy = 0;
        check!(
            "power-request",
            request != H::MAX
                && request != 0
                && PowerSetRequest(request, 1) != 0
                && PowerSetRequest(request, 1) != 0
        );
        check!(
            "power-copy-denied",
            DuplicateHandle(current, request, current, &mut copy, 0, 0, 2) == 0
                && GetLastError() == 5
        );
        check!(
            "power-release",
            PowerClearRequest(request, 1) != 0
                && PowerClearRequest(request, 1) != 0
                && CloseHandle(request) != 0
        );
        check!("power-stale", PowerSetRequest(request, 1) == 0);
        let provider = u32::from_be_bytes(*b"ACPI");
        let id = u32::from_le_bytes(*b"FACP");
        let mut table = [0u8; 4096];
        let required = GetSystemFirmwareTable(provider, id, core::ptr::null_mut(), 0);
        check!(
            "firmware-size",
            (36..=4096).contains(&required)
                && GetSystemFirmwareTable(provider, id, table.as_mut_ptr(), 8) == required
        );
        check!(
            "firmware-checksum",
            required <= 4096
                && GetSystemFirmwareTable(provider, id, table.as_mut_ptr(), 4096) == required
                && table.as_ptr().cast::<u32>().read_unaligned() == id
                && table.as_ptr().add(4).cast::<u32>().read_unaligned() == required
                && table[..required as usize]
                    .iter()
                    .fold(0u8, |sum, c| sum.wrapping_add(*c))
                    == 0
        );
        let mut mask=[0u32;5];
        mask[2]=u32::MAX;
        check!("policy-mask-eight",GetProcessMitigationPolicy(current,5,mask.as_mut_ptr(),8)!=0 &&
            mask[0]&1!=0 && mask[2]==u32::MAX);
        mask=[0,0,0,0,u32::MAX];
        check!("policy-mask-full",GetProcessMitigationPolicy(current,5,mask.as_mut_ptr(),16)!=0 &&
            mask[0]&1!=0 && mask[4]==u32::MAX);
        check!("policy-mask-short",GetProcessMitigationPolicy(current,5,mask.as_mut_ptr(),4)==0);
        record("policy-mask-error",GetLastError());
        let mut dynamic = 0;
        check!(
            "policy-read",
            GetProcessMitigationPolicy(current, 2, &mut dynamic, 4) != 0 && dynamic & 1 == 0
        );
        check!(
            "policy-set",
            SetProcessMitigationPolicy(2, &1, 4) != 0
                && GetProcessMitigationPolicy(current, 2, &mut dynamic, 4) != 0
                && dynamic & 1 == 1
        );
        let denied = VirtualAllocEx(current, 0, 4096, 0x3000, 0x20);
        check!("policy-denied", denied == 0);
        if denied != 0 {
            VirtualFreeEx(current, denied, 0, 0x8000);
        }
        record("failures", result);
        ExitProcess(result)
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe { run() }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(p: *mut core::ffi::c_void, b: i32, n: usize) -> *mut core::ffi::c_void {
    for i in 0..n {
        unsafe { p.cast::<u8>().add(i).write_volatile(b as u8) }
    }
    p
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    dst: *mut core::ffi::c_void,
    src: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    for i in 0..n {
        unsafe {
            dst.cast::<u8>()
                .add(i)
                .write_volatile(src.cast::<u8>().add(i).read_volatile())
        }
    }
    dst
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(
    a: *const core::ffi::c_void,
    b: *const core::ffi::c_void,
    n: usize,
) -> i32 {
    let (a, b) = (a.cast::<u8>(), b.cast::<u8>());
    for i in 0..n {
        let x = unsafe { a.add(i).read_volatile() };
        let y = unsafe { b.add(i).read_volatile() };
        if x != y {
            return i32::from(x) - i32::from(y);
        }
    }
    0
}
