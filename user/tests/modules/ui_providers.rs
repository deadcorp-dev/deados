//! AMD64 runtime checks. Compile as probe.exe in a clean fixture directory.
#![no_std]
#![no_main]

use core::{ffi::c_void, ptr::null_mut};
use win32::{ExitProcess, GetLastError, Handle};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateIoCompletionPort(file: Handle, existing: Handle, key: usize, n: u32) -> Handle;
    fn PostQueuedCompletionStatus(port: Handle, bytes: u32, key: usize, ov: Handle) -> i32;
    fn GetQueuedCompletionStatusEx(
        port: Handle,
        entries: *mut usize,
        capacity: u32,
        removed: *mut u32,
        ms: u32,
        alertable: i32,
    ) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn InitializeSecurityDescriptor(sd: Handle, revision: u32) -> i32;
    fn InitializeAcl(acl: Handle, length: u32, revision: u32) -> i32;
    fn SetSecurityDescriptorDacl(sd: Handle, present: i32, acl: Handle, defaulted: i32) -> i32;
    fn GetNamedSecurityInfoW(
        path: *const u16,
        kind: u32,
        info: u32,
        owner: *mut Handle,
        group: *mut Handle,
        dacl: *mut Handle,
        sacl: *mut Handle,
        descriptor: *mut Handle,
    ) -> u32;
    fn GetSecurityDescriptorDacl(
        sd: Handle,
        present: *mut i32,
        acl: *mut Handle,
        defaulted: *mut i32,
    ) -> i32;
    fn IsValidAcl(acl: Handle) -> i32;
    fn GetAce(acl: Handle, index: u32, out: *mut Handle) -> i32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryInformationThread(
        thread: Handle,
        class: u32,
        buffer: *mut u64,
        size: u32,
        written: *mut u32,
    ) -> i32;
    fn RtlGetUnloadEventTraceEx(
        size: *mut *mut u32,
        count: *mut *mut u32,
        trace: *mut *mut *mut u8,
    );
}
#[link(name = "crypt32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CryptHashCertificate2(
        name: *const u16,
        flags: u32,
        reserved: Handle,
        data: *const u8,
        len: u32,
        output: *mut u8,
        size: *mut u32,
    ) -> i32;
}
#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetIfTable2(table: *mut *mut u8) -> u32;
    fn FreeMibTable(table: *mut u8);
    fn GetIfEntry2(row: *mut u64) -> u32;
    fn ConvertInterfaceGuidToLuid(id: *const u8, out: *mut u64) -> u32;
}
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetRawInputBuffer(data: Handle, size: *mut u32, header: u32) -> u32;
    fn SetCoalescableTimer(
        window: Handle,
        id: usize,
        ms: u32,
        callback: usize,
        delay: u32,
    ) -> usize;
}
#[link(name = "msimg32", kind = "raw-dylib")]
unsafe extern "system" {
    fn TransparentBlt(
        dst: Handle,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        src: Handle,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        key: u32,
    ) -> i32;
}
#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GdiFlush() -> i32;
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

unsafe fn trace() {
    unsafe {
        let (mut size, mut count, mut address) = (null_mut(), null_mut(), null_mut());
        RtlGetUnloadEventTraceEx(&mut size, &mut count, &mut address);
        check(
            !size.is_null() && !count.is_null() && !address.is_null(),
            11,
        );
        check(*size == 104 && *count == 64, 12);
        let module = win32::LoadLibraryA(c"version.dll".as_ptr().cast());
        check(!module.is_null(), 13);
        check(win32::FreeLibrary(module) != 0, 14);
        check(!(*address).is_null(), 15);
        let found = (0..*count as usize).any(|i| {
            let item = (*address).add(i * *size as usize);
            item.cast::<Handle>().read() == module
                && item.add(8).cast::<usize>().read() != 0
                && item.add(28).cast::<u16>().read() | 32 == b'v' as u16
        });
        check(found, 16);
    }
}

unsafe fn hashes() {
    let alg = [83u16, 72, 65, 50, 53, 54, 0];
    let hash = |out, size| unsafe {
        CryptHashCertificate2(alg.as_ptr(), 0, null_mut(), b"abc".as_ptr(), 3, out, size)
    };
    let mut size = 0;
    check(hash(null_mut(), &mut size) != 0 && size == 32, 21);
    let mut output = [0x55; 32];
    size = 1;
    check(hash(output.as_mut_ptr(), &mut size) == 0, 22);
    check(
        unsafe { GetLastError() } == 234 && size == 32 && output[0] == 0x55,
        23,
    );
    check(hash(output.as_mut_ptr(), &mut size) != 0 && size == 32, 24);
    check(
        output[..4] == [0xba, 0x78, 0x16, 0xbf] && output[31] == 0xad,
        25,
    );
}

unsafe fn interfaces() {
    unsafe {
        let mut table = null_mut();
        check(GetIfTable2(&mut table) == 0 && !table.is_null(), 31);
        check(table.cast::<u32>().read() > 0, 32);
        let first = table.add(8);
        let mut key = 0;
        check(ConvertInterfaceGuidToLuid(first.add(12), &mut key) == 0, 33);
        check(key != 0 && key == first.cast::<u64>().read(), 34);
        let index = first.add(8).cast::<u32>().read();
        FreeMibTable(table);
        let mut row = [0u64; 169];
        check(GetIfEntry2(row.as_mut_ptr()) == 87, 35);
        row[1] = index.into();
        check(GetIfEntry2(row.as_mut_ptr()) == 0 && row[0] == key, 36);
        row[1] = 0;
        check(
            GetIfEntry2(row.as_mut_ptr()) == 0 && row[1] as u32 == index,
            37,
        );
    }
}

unsafe fn blit() {
    unsafe {
        let dc = win32::CreateCompatibleDC(null_mut());
        let header = win32::BitmapInfoHeader::top_down_32(4, 1);
        let mut bits: *mut c_void = null_mut();
        let image = win32::CreateDIBSection(dc, &header, 0, &mut bits, null_mut(), 0);
        check(!image.is_null() && !bits.is_null(), 41);
        let old = win32::SelectObject(dc, image);
        let p = bits.cast::<u32>();
        p.write(0xffff0000);
        p.add(1).write(0x12345678);
        p.add(2).write(0xabcdef01);
        p.add(3).write(0);
        check(
            TransparentBlt(dc, 2, 0, 2, 1, dc, 0, 0, 2, 1, 0xff) != 0,
            42,
        );
        check(
            GdiFlush() != 0 && p.add(2).read() == 0xabcdef01 && p.add(3).read() == 0x345678,
            43,
        );
        check(win32::SelectObject(dc, old) == image, 44);
        check(
            win32::DeleteObject(image) != 0 && win32::DeleteDC(dc) != 0,
            45,
        );
    }
}

unsafe fn underline() {
    unsafe {
        let dc = win32::CreateCompatibleDC(null_mut());
        let header = win32::BitmapInfoHeader::top_down_32(64, 32);
        let mut bits = null_mut();
        let image = win32::CreateDIBSection(dc, &header, 0, &mut bits, null_mut(), 0);
        check(!image.is_null() && !bits.is_null(), 71);
        let old_image = win32::SelectObject(dc, image);
        let mut request: win32::LogFont = core::mem::zeroed();
        request.height = 13;
        request.weight = 800;
        request.underline = 2;
        request.face[..6].copy_from_slice(&[84, 97, 104, 111, 109, 97]);
        let font = win32::CreateFontIndirectW(&request);
        check(!font.is_null(), 72);
        let old_font = win32::SelectObject(dc, font);
        let mut metrics = win32::TextMetricW::default();
        check(
            win32::GetTextMetricsW(dc, &mut metrics) != 0 && metrics.underlined == 255,
            73,
        );
        request.underline = 0;
        check(
            win32::GetObjectW(font, 92, (&raw mut request).cast()) == 92 && request.underline == 2,
            74,
        );
        bits.cast::<u32>().write_bytes(0, 64 * 32);
        win32::SetBkMode(dc, 1);
        win32::SetTextColor(dc, 0xffffff);
        let spaces = [32u16; 4];
        check(
            win32::ExtTextOutW(
                dc,
                0,
                0,
                0,
                core::ptr::null(),
                spaces.as_ptr(),
                4,
                core::ptr::null(),
            ) != 0,
            75,
        );
        check(
            GdiFlush() != 0
                && (0..32).any(|y| bits.cast::<u32>().add(y * 64 + 2).read() & 0xffffff != 0),
            76,
        );
        check(
            win32::SelectObject(dc, old_font) == font && win32::DeleteObject(font) != 0,
            77,
        );
        check(
            win32::SelectObject(dc, old_image) == image && win32::DeleteObject(image) != 0,
            78,
        );
        check(win32::DeleteDC(dc) != 0, 79);
    }
}

unsafe fn dispatcher_access() {
    unsafe {
        let mut storage = [0usize; 5];
        let mut acl = [0u32; 2];
        let sd = storage.as_mut_ptr().cast();
        let rights = acl.as_mut_ptr().cast();
        let attributes = win32::SecurityAttributes {
            length: size_of::<win32::SecurityAttributes>() as u32,
            descriptor: sd,
            inherit: 0,
        };
        check(
            InitializeSecurityDescriptor(sd, 1) != 0 && InitializeAcl(rights, 8, 2) != 0,
            81,
        );
        check(SetSecurityDescriptorDacl(sd, 1, rights, 0) != 0, 82);
        let mut name = [0u16; 48];
        for (u, b) in name.iter_mut().zip(b"Local\\DeadOS-provider-event-") {
            *u = (*b).into();
        }
        let pid = win32::GetCurrentProcessId();
        for i in 0..8 {
            name[28 + i] = 65 + ((pid >> (i * 4)) & 15) as u16;
        }
        let event = win32::CreateEventW((&raw const attributes).cast(), 0, 0, name.as_ptr());
        check(!event.is_null() && GetLastError() != 183, 83);
        check(
            win32::SetEvent(event) != 0 && win32::WaitForSingleObject(event, 0) == 0,
            84,
        );
        // Changing the caller's descriptor must not alter an object's stored ACL.
        check(SetSecurityDescriptorDacl(sd, 1, null_mut(), 0) != 0, 85);
        check(
            win32::OpenEventW(2, 0, name.as_ptr()).is_null() && GetLastError() == 5,
            86,
        );
        check(
            win32::CreateEventW(core::ptr::null(), 0, 0, name.as_ptr()).is_null()
                && GetLastError() == 5,
            87,
        );
        check(win32::CloseHandle(event) != 0, 88);
        let m = win32::CreateMutexW((&raw const attributes).cast(), 0, name.as_ptr());
        check(!m.is_null(), 89);
        let m2 = win32::OpenMutexW(0x100000, 0, name.as_ptr());
        check(
            !m2.is_null() && win32::CloseHandle(m2) != 0 && win32::CloseHandle(m) != 0,
            90,
        );
    }
}

unsafe fn popup() {
    unsafe {
        let name = [83u16, 84, 65, 84, 73, 67, 0];
        let hwnd = win32::CreateWindowExW(
            0,
            name.as_ptr(),
            name.as_ptr(),
            0x82ca0000,
            0,
            0,
            64,
            24,
            null_mut(),
            null_mut(),
            null_mut(),
            core::ptr::null(),
        );
        check(!hwnd.is_null(), 51);
        let mut r = win32::Rect::default();
        check(
            win32::GetWindowRect(hwnd, &mut r) != 0
                && r.right - r.left == 64
                && r.bottom - r.top == 24,
            52,
        );
        check(win32::GetClientRect(hwnd, &mut r) != 0 && r.bottom == 0, 53);
        check(win32::DestroyWindow(hwnd) != 0, 54);
    }
}

unsafe extern "system" fn post_later(port: Handle) -> u32 {
    unsafe {
        win32::Sleep(30);
        PostQueuedCompletionStatus(port, 57, 91, null_mut()) as u32
    }
}

unsafe fn completion_wait() {
    unsafe {
        let port = CreateIoCompletionPort(usize::MAX as Handle, null_mut(), 0, 0);
        check(!port.is_null(), 100);
        let mut entries = [0usize; 8];
        let mut count = 7;
        check(
            GetQueuedCompletionStatusEx(port, entries.as_mut_ptr(), 2, &mut count, 10, 0) == 0
                && GetLastError() == 258
                && count == 0,
            101,
        );
        let poster = win32::CreateThread(null_mut(), 0, Some(post_later), port, 0, null_mut());
        check(!poster.is_null(), 102);
        check(
            GetQueuedCompletionStatusEx(port, entries.as_mut_ptr(), 2, &mut count, 5000, 0) != 0
                && count == 1
                && entries[..4] == [91, 0, 0, 57],
            103,
        );
        check(
            win32::WaitForSingleObject(poster, 5000) == 0 && win32::CloseHandle(poster) != 0,
            104,
        );
        check(
            PostQueuedCompletionStatus(port, 9, 2, null_mut()) != 0
                && PostQueuedCompletionStatus(port, 10, 3, null_mut()) != 0
                && GetQueuedCompletionStatusEx(port, entries.as_mut_ptr(), 2, &mut count, 0, 1)
                    != 0
                && count == 2
                && entries == [2, 0, 0, 9, 3, 0, 0, 10],
            105,
        );
        check(win32::CloseHandle(port) != 0, 106);
    }
}

unsafe fn file_access() {
    unsafe {
        let mut path = [0u16; 520];
        let len = win32::GetModuleFileNameW(null_mut(), path.as_mut_ptr(), path.len() as u32);
        check(len > 0 && len < path.len() as u32, 90);
        let (mut sd, mut acl) = (null_mut(), null_mut());
        check(
            GetNamedSecurityInfoW(
                path.as_ptr(),
                1,
                4,
                null_mut(),
                null_mut(),
                &mut acl,
                null_mut(),
                &mut sd,
            ) == 0
                && !sd.is_null(),
            91,
        );
        let (mut present, mut view, mut defaulted) = (0, null_mut(), 0);
        check(
            GetSecurityDescriptorDacl(sd, &mut present, &mut view, &mut defaulted) != 0
                && present != 0
                && view == acl,
            92,
        );
        check(!acl.is_null() && IsValidAcl(acl) != 0, 93);
        let mut ace = null_mut();
        check(GetAce(acl, 0, &mut ace) != 0 && ace == acl.byte_add(8), 94);
        check(win32::LocalFree(sd).is_null(), 95);
    }
}

unsafe fn thread_times() {
    unsafe {
        let thread = win32::GetCurrentThread();
        let mut times = [0u64; 4];
        let mut written = 42;
        check(
            NtQueryInformationThread(thread, 1, times.as_mut_ptr(), 31, &mut written) as u32
                == 0xc0000004
                && written == 42,
            61,
        );
        check(
            NtQueryInformationThread(thread, 1, times.as_mut_ptr(), 32, &mut written) == 0
                && written == 32,
            62,
        );
        check(times[0] != 0 && times[1] == 0, 63);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut size = 100;
        check(
            GetRawInputBuffer(null_mut(), &mut size, 0) == u32::MAX && GetLastError() == 87,
            1,
        );
        check(
            GetRawInputBuffer(null_mut(), &mut size, 24) == 0 && size == 0,
            2,
        );
        let timer = SetCoalescableTimer(null_mut(), 0, 1000, 0, 100);
        check(timer != 0 && win32::KillTimer(null_mut(), timer) != 0, 3);
        trace();
        hashes();
        interfaces();
        blit();
        popup();
        thread_times();
        underline();
        dispatcher_access();
        file_access();
        completion_wait();
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
