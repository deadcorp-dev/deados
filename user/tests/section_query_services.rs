//! NtQuerySection ABI and behavior probe, run on both NT 10 and DeadOS.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use win32::{command, *};

const PAGE: usize = 4096;
const SEC_COMMIT: u32 = 0x08000000;
const SEC_IMAGE: u32 = 0x01000000;
const SEC_FILE: u32 = 0x00800000;
const ALL: u32 = 0xf001f;
const INVALID: Handle = usize::MAX as Handle;
const SENTINEL: usize = 0x1122334455667788;
const BASIC: u32 = SECTION_BASIC_INFORMATION_CLASS;
const IMAGE: u32 = SECTION_IMAGE_INFORMATION_CLASS;
const RELOCATION: u32 = SECTION_RELOCATION_INFORMATION_CLASS;
const ORIGINAL: u32 = SECTION_ORIGINAL_BASE_INFORMATION_CLASS;

type Query = unsafe extern "system" fn(Handle, u32, *mut c_void, usize, *mut usize) -> i32;
static mut QUERY: Option<Query> = None;
unsafe fn query_section(
    section: Handle,
    class: u32,
    information: *mut c_void,
    length: usize,
    returned: *mut usize,
) -> i32 {
    // The probe is single-threaded; start initializes this before use.
    unsafe { ((&raw const QUERY).read().unwrap())(section, class, information, length, returned) }
}

#[repr(align(8))]
struct Buffer([u8; 128]);
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn join(folder: &[u16], name: &str) -> Vec<u16> {
    let mut v = folder.to_vec();
    if !v.last().is_some_and(|&c| c == 92 || c == 47) {
        v.push(92);
    }
    v.extend(name.encode_utf16());
    v.push(0);
    v
}
unsafe fn open(path: &[u16], access: u32, disposition: u32) -> Handle {
    let f = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            7,
            null(),
            disposition,
            0x80,
            null_mut(),
        )
    };
    require(!f.is_null() && f != INVALID, 2);
    f
}
unsafe fn copy(source: &[u16], target: &[u16]) {
    unsafe {
        let a = open(source, 0x80000000, 3);
        let b = open(target, 0xc0000000, 2);
        let buffer = VirtualAlloc(null_mut(), 65536, 0x3000, 4);
        require(!buffer.is_null(), 3);
        loop {
            let mut n = 0;
            require(ReadFile(a, buffer, 65536, &mut n, null_mut()) != 0, 4);
            if n == 0 {
                break;
            }
            let mut written = 0;
            require(
                WriteFile(b, buffer, n, &mut written, null_mut()) != 0 && written == n,
                5,
            );
        }
        require(
            CloseHandle(a) != 0 && CloseHandle(b) != 0 && VirtualFree(buffer, 0, 0x8000) != 0,
            6,
        );
    }
}
unsafe fn section(
    file: Handle,
    access: u32,
    maximum: i64,
    protection: u32,
    allocation: u32,
) -> Handle {
    unsafe {
        let mut size = maximum;
        let mut h = null_mut();
        require(
            NtCreateSection(
                &mut h,
                access,
                null(),
                if maximum == 0 { null() } else { &raw mut size },
                protection,
                allocation,
                file,
            ) == 0
                && !h.is_null(),
            7,
        );
        h
    }
}
unsafe fn basic(h: Handle, attributes: u32, maximum: i64) {
    unsafe {
        let mut b = Buffer([0xa5; 128]);
        let mut n = SENTINEL;
        require(
            query_section(h, BASIC, b.0.as_mut_ptr().cast(), b.0.len(), &mut n) == 0 && n == 24,
            8,
        );
        let i =
            b.0.as_ptr()
                .cast::<SectionBasicInformation>()
                .read_unaligned();
        require(
            i.base_address == 0
                && i.allocation_attributes == attributes
                && i.maximum_size == maximum
                && i.padding == 0xa5a5a5a5,
            9,
        );
        require(b.0[24..].iter().all(|&v| v == 0xa5), 10);
    }
}
unsafe fn word(h: Handle, class: u32) -> u64 {
    unsafe {
        let mut b = Buffer([0xa5; 128]);
        let mut n = SENTINEL;
        require(
            query_section(h, class, b.0.as_mut_ptr().cast(), b.0.len(), &mut n) == 0 && n == 8,
            11,
        );
        require(b.0[8..].iter().all(|&v| v == 0xa5), 12);
        b.0.as_ptr().cast::<u64>().read_unaligned()
    }
}
unsafe fn image(h: Handle, expected: &SectionImageInformation) {
    unsafe {
        let mut b = Buffer([0xa5; 128]);
        let mut n = SENTINEL;
        require(
            query_section(h, IMAGE, b.0.as_mut_ptr().cast(), b.0.len(), &mut n) == 0 && n == 64,
            13,
        );
        require(
            b.0.as_ptr()
                .cast::<SectionImageInformation>()
                .read_unaligned()
                == *expected,
            14,
        );
        require(b.0[64..].iter().all(|&v| v == 0xa5), 15);
    }
}
unsafe fn nonimage(h: Handle) {
    unsafe {
        for class in [IMAGE, RELOCATION, ORIGINAL] {
            let mut b = Buffer([0xa5; 128]);
            let mut n = SENTINEL;
            require(
                query_section(h, class, b.0.as_mut_ptr().cast(), 128, &mut n) as u32 == 0xc0000049
                    && n == SENTINEL
                    && b.0 == [0xa5; 128],
                16,
            );
        }
    }
}
unsafe fn errors(h: Handle, file: Handle, limited: Handle) {
    unsafe {
        for (class, len) in [(BASIC, 24), (IMAGE, 64), (RELOCATION, 8), (ORIGINAL, 8)] {
            let mut b = Buffer([0xa5; 128]);
            let mut n = SENTINEL;
            let p = b.0.as_mut_ptr();
            for (handle, length, expected) in [
                (h, len - 1, 0xc0000004u32),
                (null_mut(), len, 0xc0000008),
                (limited, len, 0xc0000022),
                (file, len, 0xc0000024),
            ] {
                require(
                    query_section(handle, class, p.cast(), length, &mut n) as u32 == expected
                        && n == SENTINEL
                        && b.0 == [0xa5; 128],
                    17,
                );
            }
            require(
                query_section(h, class, null_mut(), 0, &mut n) as u32 == 0xc0000004,
                18,
            );
            require(
                query_section(h, class, null_mut(), len, &mut n) as u32 == 0xc0000005,
                19,
            );
            require(
                query_section(h, class, p.add(1).cast(), len - 1, &mut n) as u32 == 0x80000002,
                20,
            );
            // Four-byte alignment for all records, not eight-byte alignment.
            require(
                query_section(h, class, p.add(4).cast(), len, null_mut()) == 0,
                21,
            );
        }
        let mut b = Buffer([0xa5; 128]);
        let mut n = SENTINEL;
        require(
            query_section(h, 4, b.0.as_mut_ptr().cast(), 128, &mut n) as u32 == 0xc0000003
                && n == SENTINEL
                && b.0 == [0xa5; 128],
            22,
        );
        require(
            query_section(h, 4, null_mut(), 24, &mut n) as u32 == 0xc0000005,
            23,
        );

        let guard = VirtualAlloc(null_mut(), PAGE * 2, 0x3000, 4).cast::<u8>();
        require(!guard.is_null(), 24);
        let mut old = 0;
        require(
            VirtualProtect(guard.add(PAGE).cast(), PAGE, 1, &mut old) != 0,
            25,
        );
        require(
            query_section(
                h,
                BASIC,
                b.0.as_mut_ptr().cast(),
                24,
                guard.add(PAGE).cast(),
            ) as u32
                == 0xc0000005
                && b.0 == [0xa5; 128],
            26,
        );
        require(
            query_section(h, BASIC, guard.add(PAGE - 24).cast(), 24, &mut n) == 0 && n == 24,
            27,
        );
        n = SENTINEL;
        require(
            query_section(h, BASIC, guard.add(PAGE - 24).cast(), 25, &mut n) as u32 == 0xc0000005
                && n == SENTINEL,
            28,
        );
        require(VirtualFree(guard.cast(), 0, 0x8000) != 0, 29);
        // ReturnLength is a separate unaligned SIZE_T; overlap is allowed
        // and the length overwrites the first field when they alias.
        let mut r = Buffer([0xa5; 128]);
        require(
            query_section(
                h,
                BASIC,
                b.0.as_mut_ptr().cast(),
                24,
                r.0.as_mut_ptr().add(1).cast(),
            ) == 0
                && r.0.as_ptr().add(1).cast::<usize>().read_unaligned() == 24,
            30,
        );
        require(
            query_section(
                h,
                BASIC,
                b.0.as_mut_ptr().cast(),
                24,
                b.0.as_mut_ptr().cast(),
            ) == 0
                && b.0.as_ptr().cast::<u64>().read_unaligned() == 24,
            31,
        );
    }
}

#[derive(Clone, Copy)]
struct Geometry {
    header: SectionImageInformation,
    base: u64,
    entry: u32,
    image_size: i64,
    data: usize,
}
unsafe fn geometry(file: Handle, contains_code: bool) -> Geometry {
    unsafe {
        let mut b = [0u8; 4096];
        let mut n = 0;
        let mut length = 0;
        require(GetFileSizeEx(file, &mut length) != 0 && length > 0, 32);
        require(
            SetFilePointerEx(file, 0, null_mut(), 0) != 0
                && ReadFile(file, b.as_mut_ptr().cast(), 4096, &mut n, null_mut()) != 0
                && n >= 512,
            33,
        );
        require(&b[..2] == b"MZ", 34);
        let u16 = |at: usize| u16::from_le_bytes(b[at..at + 2].try_into().unwrap());
        let u32 = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let u64 = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let nt = u32(60) as usize;
        require(
            nt < 4096 - 256 && u32(nt) == 0x4550 && u16(nt + 4) == 0x8664,
            35,
        );
        let opt = nt + 24;
        let base = u64(opt + 24);
        let entry = u32(opt + 16);
        let mut data = 0;
        for i in 0..u16(nt + 6) as usize {
            let s = opt + u16(nt + 20) as usize + i * 40;
            if &b[s..s + 5] == b".data" {
                data = u32(s + 12) as usize;
            }
        }
        Geometry {
            base,
            entry,
            image_size: i64::from(u32(opt + 56)),
            data,
            header: SectionImageInformation {
                transfer_address: base + u64::from(entry),
                zero_bits: 0,
                padding: 0,
                maximum_stack_size: u64(opt + 72),
                committed_stack_size: u64(opt + 80),
                subsystem_type: u32::from(u16(opt + 68)),
                subsystem_minor_version: u16(opt + 50),
                subsystem_major_version: u16(opt + 48),
                os_major_version: u16(opt + 40),
                os_minor_version: u16(opt + 42),
                image_characteristics: u16(nt + 22),
                dll_characteristics: u16(opt + 70),
                machine: u16(nt + 4),
                image_contains_code: u8::from(contains_code),
                image_flags: 0,
                loader_flags: u32(opt + 104),
                image_file_size: length as u32,
                checksum: u32(opt + 64),
            },
        }
    }
}
unsafe fn map(h: Handle, base: usize, expected_size: usize, status: i32) -> *mut u8 {
    unsafe {
        let mut b = base as *mut c_void;
        let mut n = 0;
        require(
            NtMapViewOfSection(
                h,
                GetCurrentProcess(),
                &mut b,
                0,
                0,
                null_mut(),
                &mut n,
                2,
                0,
                2,
            ) == status
                && b as usize == base
                && n == expected_size,
            36,
        );
        b.cast()
    }
}
unsafe fn named_section() {
    unsafe {
        let name = win32::runtime::wide("Local\\DeadOS.SectionQuery");
        let creator = CreateFileMappingW(INVALID, null(), 4, 0, 5001, name.as_ptr());
        require(!creator.is_null(), 62);
        basic(creator, SEC_COMMIT, 8192);
        // The test runs in session 1, as does the current DeadOS profile.
        let path = win32::runtime::wide("\\Sessions\\1\\BaseNamedObjects\\DeadOS.SectionQuery");
        let length = ((path.len() - 1) * 2) as u16;
        let string = UnicodeString {
            length,
            maximum_length: length + 2,
            padding: 0,
            buffer: path.as_ptr(),
        };
        let attrs = ObjectAttributes {
            length: 48,
            padding: 0,
            root_directory: null_mut(),
            object_name: &string,
            attributes: 0,
            padding2: 0,
            security_descriptor: null(),
            security_quality_of_service: null(),
        };
        let mut zero = null_mut();
        require(NtOpenSection(&mut zero, 0, &attrs) as u32 == 0xc0000022 && zero.is_null(), 68);
        require(OpenFileMappingW(0, 0, name.as_ptr()).is_null() && GetLastError() == 5, 69);
        let mut query = null_mut();
        require(
            NtOpenSection(&mut query, 1, &attrs) == 0 && !query.is_null(),
            63,
        );
        basic(query, SEC_COMMIT, 8192);
        let mut base = null_mut();
        let mut size = 0;
        require(
            NtMapViewOfSection(
                query,
                GetCurrentProcess(),
                &mut base,
                0,
                0,
                null_mut(),
                &mut size,
                2,
                0,
                2,
            ) as u32
                == 0xc0000022
                && base.is_null()
                && size == 0,
            64,
        );
        require(CloseHandle(creator) != 0, 65);
        basic(query, SEC_COMMIT, 8192);
        require(CloseHandle(query) != 0, 66);
        let mut b = Buffer([0xa5; 128]);
        let mut n = SENTINEL;
        require(
            query_section(query, BASIC, b.0.as_mut_ptr().cast(), 24, &mut n) as u32 == 0xc0000008
                && n == SENTINEL
                && b.0 == [0xa5; 128],
            67,
        );
    }
}
unsafe fn run(folder: &[u16], source: &[u16]) {
    unsafe {
        // Anonymous maximum is page rounded. File-backed maxima retain
        // exact byte sizes, regardless of view geometry or backing growth.
        let anon = section(null_mut(), ALL, 5001, 4, SEC_COMMIT);
        basic(anon, SEC_COMMIT, 8192);
        nonimage(anon);
        require(CloseHandle(anon) != 0, 37);
        let data_path = join(folder, "query-data.bin");
        let f = open(&data_path, 0xc0000000, 2);
        let old = section(f, ALL, 5001, 4, SEC_COMMIT);
        basic(old, SEC_FILE, 5001);
        let larger = section(f, ALL, 8193, 4, SEC_COMMIT);
        basic(larger, SEC_FILE, 8193);
        basic(old, SEC_FILE, 5001);
        nonimage(old);
        require(
            CloseHandle(old) != 0 && CloseHandle(larger) != 0 && CloseHandle(f) != 0,
            38,
        );
        require(DeleteFileW(data_path.as_ptr()) != 0, 39);

        let path = join(folder, "query-view.dll");
        copy(&join(source, "query-image.dll"), &path);
        let f = open(&path, 0x80000000, 3);
        let g = geometry(f, true);
        require(
            g.header.os_major_version == 6
                && g.header.os_minor_version == 1
                && g.header.subsystem_major_version == 6
                && g.header.subsystem_minor_version == 2
                && g.header.loader_flags == 0x1020304
                && g.header.checksum == 0x12345678
                && g.header.maximum_stack_size == 0x2500123
                && g.header.committed_stack_size == 0x1234,
            40,
        );
        let h = section(f, ALL, 0, 2, SEC_IMAGE);
        basic(h, SEC_IMAGE | SEC_FILE, g.image_size);
        image(h, &g.header);
        require(word(h, RELOCATION) == 0 && word(h, ORIGINAL) == g.base, 41);
        let limited = section(f, 4, 0, 2, SEC_IMAGE);
        errors(h, f, limited);
        let query_only = section(f, 1, 5001, 2, SEC_IMAGE);
        basic(query_only, SEC_IMAGE | SEC_FILE, 5001);
        image(query_only, &g.header);
        require(
            CloseHandle(query_only) != 0 && CloseHandle(limited) != 0,
            42,
        );
        require(CloseHandle(f) != 0, 43);

        let a = map(h, g.base as usize, g.image_size as usize, 0);
        let b = map(h, 0x1bc000000, g.image_size as usize, 0x40000003);
        basic(h, SEC_IMAGE | SEC_FILE, g.image_size);
        image(h, &g.header);
        require(word(h, RELOCATION) == 0 && word(h, ORIGINAL) == g.base, 44);
        require(
            g.data != 0
                && a.add(g.data).read_volatile() == 0x51
                && b.add(g.data).read_volatile() == 0x51,
            45,
        );
        // The query destination crosses two clean writable image COW leaves.
        let out = a.add(g.data + PAGE - 16);
        let alias = b.add(g.data + PAGE - 16);
        require(
            out.read_volatile() == 0x51
                && out.add(63).read_volatile() == 0x51
                && alias.read_volatile() == 0x51
                && alias.add(63).read_volatile() == 0x51,
            46,
        );
        let mut n = 0;
        require(
            query_section(h, IMAGE, out.cast(), 64, &mut n) == 0
                && n == 64
                && out.cast::<SectionImageInformation>().read_unaligned() == g.header
                && out.sub(1).read_volatile() == 0x51
                && out.add(64).read_volatile() == 0x51
                && core::slice::from_raw_parts(alias, 64) == [0x51; 64],
            47,
        );
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 48);
        require(
            out.cast::<SectionImageInformation>().read_unaligned() == g.header
                && core::slice::from_raw_parts(alias, 64) == [0x51; 64],
            49,
        );
        require(
            NtUnmapViewOfSection(GetCurrentProcess(), a.cast()) == 0
                && NtUnmapViewOfSection(GetCurrentProcess(), b.cast()) == 0,
            50,
        );
        image(h, &g.header);
        require(CloseHandle(h) != 0 && DeleteFileW(path.as_ptr()) != 0, 51);
    }
}
unsafe fn other_images(source: &[u16]) {
    unsafe {
        let f = open(&join(source, "query-data.dll"), 0x80000000, 3);
        let g = geometry(f, false);
        require(g.base == 0x400000 && g.entry == 0, 52);
        let h = section(f, ALL, 0, 2, SEC_IMAGE);
        require(CloseHandle(f) != 0, 53);
        basic(h, SEC_IMAGE | SEC_FILE, g.image_size);
        image(h, &g.header);
        require(word(h, ORIGINAL) == g.base && word(h, RELOCATION) == 0, 54);
        require(CloseHandle(h) != 0, 55);
        let f = open(&join(source, "stream-patch.dll"), 0x80000000, 3);
        let mut g = geometry(f, true);
        let h = section(f, ALL, 0, 2, SEC_IMAGE);
        require(CloseHandle(f) != 0, 56);
        require(word(h, ORIGINAL) == g.base, 57);
        let delta = word(h, RELOCATION);
        // Windows can relocate its shared canonical section under ASLR.
        // DeadOS's canonical source remains at the original image base.
        g.header.transfer_address = g.header.transfer_address.wrapping_add(delta);
        g.header.image_flags = if delta == 0 { 0 } else { 4 };
        image(h, &g.header);
        basic(h, SEC_IMAGE | SEC_FILE, g.image_size);
        require(CloseHandle(h) != 0, 58);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (folder, _) = command::argument(tail);
    require(!folder.is_empty(), 1);
    unsafe {
        let module = GetModuleHandleW(win32::runtime::wide("ntdll.dll").as_ptr());
        require(!module.is_null(), 60);
        let export = GetProcAddress(module, b"NtQuerySection\0".as_ptr().cast());
        require(!export.is_null(), 61);
        (&raw mut QUERY).write(Some(core::mem::transmute(export)));
        let mut exe = [0u16; 512];
        let n = GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), 512) as usize;
        require(n != 0 && n < exe.len(), 59);
        let end = exe[..n]
            .iter()
            .rposition(|&c| c == 92 || c == 47)
            .unwrap_or(0);
        named_section();
        run(&folder, &exe[..end]);
        other_images(&exe[..end]);
        ExitProcess(0)
    }
}
