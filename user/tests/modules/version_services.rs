//! Run the same version reporting checks on Windows and DeadOS.
//!
//! Build with `--cfg manifest="none"`, `"win81"` or `"win10"` and embed the
//! matching RT_MANIFEST #1. Expected values derive from `RtlGetVersion`, which
//! reports the real version under every manifest.
#![no_std]
#![no_main]

use core::ffi::c_void;
use deados_bindings::*;

#[cfg(target_arch = "x86")]
core::arch::global_asm!(include_str!("../../win32/src/stack32.S"));
#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));

const SENTINEL: u32 = 0x711;
const FILL: u8 = 0x5a;
const INSUFFICIENT_BUFFER: u32 = 122;
const BAD_ARGUMENTS: u32 = 160;
const OLD_WIN_VERSION: u32 = 1150;
const STATUS_REVISION_MISMATCH: i32 = 0xc000_0059u32 as i32;
const STATUS_INVALID_PARAMETER: i32 = 0xc000_000du32 as i32;
const MARKER: u64 = 1 << 63;
const SHARED_PRODUCT_TYPE: usize = 0x7ffe_0264;

/// The version the manifest permits when the real version is newer.
#[cfg(manifest = "win10")]
const CEILING: Option<(u32, u32, u32)> = None;
#[cfg(manifest = "win81")]
const CEILING: Option<(u32, u32, u32)> = Some((6, 3, 9600));
#[cfg(not(any(manifest = "win10", manifest = "win81")))]
const CEILING: Option<(u32, u32, u32)> = Some((6, 2, 9200));

fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}

#[repr(C, align(8))]
struct Record([u8; 320]);

impl Record {
    fn new(size: u32) -> Self {
        let mut record = Record([FILL; 320]);
        record.0[..4].copy_from_slice(&size.to_le_bytes());
        record
    }
    fn word(&self, offset: usize) -> u32 {
        u32::from_le_bytes(self.0[offset..offset + 4].try_into().unwrap())
    }
    fn half(&self, offset: usize) -> u16 {
        u16::from_le_bytes([self.0[offset], self.0[offset + 1]])
    }
    fn base(&self) -> (u32, u32, u32, u32) {
        (self.word(4), self.word(8), self.word(12), self.word(16))
    }
    fn untouched(&self, from: usize) -> bool {
        self.0[from..].iter().all(|&byte| byte == FILL)
    }
    fn pointer(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }
}

#[derive(Clone, Copy)]
struct Real {
    major: u32,
    minor: u32,
    build: u32,
    service_pack_major: u16,
    service_pack_minor: u16,
    suite: u16,
    product: u8,
}

unsafe fn rtl_get_version(size: u32) -> (i32, Record) {
    let mut record = Record::new(size);
    let status = unsafe { RtlGetVersion(record.pointer().cast()) };
    (status, record)
}

unsafe fn real_version() -> Real {
    unsafe {
        let (status, record) = rtl_get_version(284);
        require(status == 0, 100);
        require(record.word(0) == 284, 101);
        require(record.word(16) == 2 && record.word(4) != 0, 102);
        require(
            record.half(20) == 0 && record.half(22) == u16::from_le_bytes([FILL; 2]),
            103,
        );
        // The reserved byte is not written.
        require(record.0[283] == FILL, 104);
        let product = record.0[282];
        require(
            u32::from(product) == (SHARED_PRODUCT_TYPE as *const u32).read_volatile(),
            105,
        );
        let real = Real {
            major: record.word(4),
            minor: record.word(8),
            build: record.word(12),
            service_pack_major: record.half(276),
            service_pack_minor: record.half(278),
            suite: record.half(280),
            product,
        };
        // Other sizes receive only the base record.
        for (index, size) in [276, 0, 275, 277, 283, 285].into_iter().enumerate() {
            let (status, record) = rtl_get_version(size);
            let code = 110 + 2 * index as u32;
            require(status == 0 && record.word(0) == size, code);
            require(
                record.base() == (real.major, real.minor, real.build, 2) && record.untouched(276),
                code + 1,
            );
        }
        real
    }
}

fn compatible(real: &Real) -> (u32, u32, u32) {
    match CEILING {
        Some((major, minor, build)) if (real.major, real.minor) > (major, minor) => {
            (major, minor, build)
        }
        _ => (real.major, real.minor, real.build),
    }
}

unsafe fn get_version_ex(real: &Real, wide: bool) {
    let (major, minor, build) = compatible(real);
    let (base, extended, unit, code) = if wide {
        (276, 284, 2, 200)
    } else {
        (148, 156, 1, 300)
    };
    let call = |record: &mut Record| unsafe {
        SetLastError(SENTINEL);
        if wide {
            GetVersionExW(record.pointer().cast())
        } else {
            GetVersionExA(record.pointer().cast())
        }
    };
    let mut record = Record::new(base);
    require(call(&mut record) == 1, code);
    require(unsafe { GetLastError() } == SENTINEL, code + 1);
    require(
        record.word(0) == base && record.base() == (major, minor, build, 2),
        code + 2,
    );
    // Only the first service pack unit is written.
    require(
        record.0[20..20 + unit].iter().all(|&byte| byte == 0)
            && record.0[20 + unit..20 + 2 * unit]
                .iter()
                .all(|&byte| byte == FILL),
        code + 3,
    );
    require(record.untouched(base as usize), code + 4);

    let mut record = Record::new(extended);
    require(
        call(&mut record) == 1 && unsafe { GetLastError() } == SENTINEL,
        code + 5,
    );
    require(record.base() == (major, minor, build, 2), code + 6);
    let tail = base as usize;
    require(
        record.half(tail) == real.service_pack_major
            && record.half(tail + 2) == real.service_pack_minor
            && record.half(tail + 4) == real.suite
            && record.0[tail + 6] == real.product,
        code + 7,
    );
    require(
        record.0[tail + 7] == 0 && record.untouched(extended as usize),
        code + 8,
    );

    let other = if wide {
        [0, 148, 156, 275, 277, 280, 283, 285]
    } else {
        [0, 147, 149, 155, 157, 276, 284, 152]
    };
    for size in other {
        let mut record = Record::new(size);
        require(call(&mut record) == 0, code + 10);
        require(unsafe { GetLastError() } == INSUFFICIENT_BUFFER, code + 11);
        require(record.word(0) == size && record.untouched(4), code + 12);
    }
}

fn request(major: u32, minor: u32) -> OsVersionInfoEx {
    OsVersionInfoEx {
        size: 284,
        major,
        minor,
        build: 0,
        platform: 0,
        service_pack: [0; 128],
        service_pack_major: 0,
        service_pack_minor: 0,
        suite_mask: 0,
        product_type: 0,
        reserved: 0,
    }
}

unsafe fn condition_masks() {
    unsafe {
        let x86 = cfg!(target_arch = "x86");
        require(
            VerSetConditionMask(0x0123_4567_89ab_cdef, 0, VER_EQUAL) == 0,
            500,
        );
        require(VerSetConditionMask(0, VER_MINORVERSION, 0) == MARKER, 501);
        require(
            VerSetConditionMask(0, VER_MAJORVERSION, 9) == MARKER | 1 << 3,
            502,
        );
        // The highest type bit selects the slot.
        require(
            VerSetConditionMask(0, 0x81, VER_OR) == MARKER | 7 << 21,
            503,
        );
        require(
            VerSetConditionMask(0, 0x300, VER_EQUAL) == MARKER | 1 << 27,
            504,
        );
        let base = 0xc00f_5e46_5336_ff05;
        let wrapped = if x86 { base } else { 0xc00f_5e46_5376_ff05 };
        require(VerSetConditionMask(base, 0x1615_34ae, 46) == wrapped, 505);
        let mut mask = VerSetConditionMask(0, VER_MAJORVERSION, VER_GREATER_EQUAL);
        mask = VerSetConditionMask(mask, VER_MINORVERSION, VER_GREATER_EQUAL);
        mask = VerSetConditionMask(mask, VER_SERVICEPACKMAJOR, VER_GREATER_EQUAL);
        require(mask == MARKER | 3 << 3 | 3 | 3 << 15, 506);
    }
}

fn at_least() -> u64 {
    unsafe {
        let mut mask = VerSetConditionMask(0, VER_MAJORVERSION, VER_GREATER_EQUAL);
        mask = VerSetConditionMask(mask, VER_MINORVERSION, VER_GREATER_EQUAL);
        VerSetConditionMask(mask, VER_SERVICEPACKMAJOR, VER_GREATER_EQUAL)
    }
}

const VERSION_FIELDS: u32 = VER_MAJORVERSION | VER_MINORVERSION | VER_SERVICEPACKMAJOR;

unsafe fn verify_win32(real: &Real) {
    unsafe {
        let (major, minor, build) = compatible(real);
        let verify = |info: &OsVersionInfoEx, types: u32, mask: u64| {
            SetLastError(SENTINEL);
            let result = VerifyVersionInfoW(info, types, mask);
            (result, GetLastError())
        };
        require(
            verify(&request(major, minor), VERSION_FIELDS, at_least()) == (1, SENTINEL),
            600,
        );
        require(
            verify(&request(major, minor + 1), VERSION_FIELDS, at_least()) == (0, OLD_WIN_VERSION),
            601,
        );
        // IsWindows10OrGreater observes the manifest level.
        let expected = if (major, minor) >= (10, 0) {
            (1, SENTINEL)
        } else {
            (0, OLD_WIN_VERSION)
        };
        require(
            verify(&request(10, 0), VERSION_FIELDS, at_least()) == expected,
            602,
        );
        require(
            verify(&request(6, 1), VERSION_FIELDS, at_least()) == (1, SENTINEL),
            603,
        );
        require(
            verify(&request(major, minor), 0, at_least()) == (0, BAD_ARGUMENTS),
            604,
        );
        // A zero condition mask compares with condition zero.
        require(
            verify(&request(major, 0), VER_MAJORVERSION, 0) == (1, SENTINEL),
            605,
        );
        require(
            verify(&request(major, 0), VER_BUILDNUMBER, 0) == (0, OLD_WIN_VERSION),
            606,
        );
        let mut info = request(0, 0);
        info.build = build;
        let ge = VerSetConditionMask(0, VER_BUILDNUMBER, VER_GREATER_EQUAL);
        let gt = VerSetConditionMask(0, VER_BUILDNUMBER, VER_GREATER);
        require(verify(&info, VER_BUILDNUMBER, ge) == (1, SENTINEL), 607);
        require(
            verify(&info, VER_BUILDNUMBER, gt) == (0, OLD_WIN_VERSION),
            608,
        );
        info.platform = 2;
        info.product_type = real.product;
        let equal = VerSetConditionMask(0, VER_PLATFORMID, VER_EQUAL);
        let equal = VerSetConditionMask(equal, VER_PRODUCT_TYPE, VER_EQUAL);
        require(
            verify(&info, VER_PLATFORMID | VER_PRODUCT_TYPE, equal) == (1, SENTINEL),
            609,
        );
        // Suite masks take AND or OR, and are checked before other fields.
        info.suite_mask = 0x8000;
        let and = VerSetConditionMask(0, VER_SUITENAME, VER_AND);
        require(
            verify(&info, VER_SUITENAME, and) == (0, OLD_WIN_VERSION),
            610,
        );
        let suite_equal = VerSetConditionMask(gt, VER_SUITENAME, VER_EQUAL);
        require(
            verify(&info, VER_SUITENAME | VER_BUILDNUMBER, suite_equal) == (0, BAD_ARGUMENTS),
            611,
        );
        info.suite_mask = 0;
        require(
            verify(&info, VER_SUITENAME, suite_equal) == (1, SENTINEL),
            612,
        );
    }
}

unsafe fn verify_native(real: &Real) {
    unsafe {
        let verify =
            |info: &OsVersionInfoEx, types: u32, mask: u64| RtlVerifyVersionInfo(info, types, mask);
        let mut current = request(real.major, real.minor);
        current.service_pack_major = real.service_pack_major;
        require(verify(&current, VERSION_FIELDS, at_least()) == 0, 700);
        require(
            verify(&request(real.major + 1, 0), VERSION_FIELDS, at_least())
                == STATUS_REVISION_MISMATCH,
            701,
        );
        require(
            verify(&current, 0, at_least()) == STATUS_INVALID_PARAMETER,
            702,
        );
        // The native check ignores the manifest.
        let expected = if (real.major, real.minor) >= (10, 0) {
            0
        } else {
            STATUS_REVISION_MISMATCH
        };
        require(
            verify(&request(10, 0), VERSION_FIELDS, at_least()) == expected,
            703,
        );
        SetLastError(SENTINEL);
        verify(&request(real.major + 1, 0), VERSION_FIELDS, at_least());
        require(GetLastError() == SENTINEL, 704);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn start() -> ! {
    unsafe {
        let real = real_version();
        get_version_ex(&real, true);
        get_version_ex(&real, false);
        let (major, minor, build) = compatible(&real);
        require(
            GetVersion() == major & 0xff | (minor & 0xff) << 8 | (build & 0x7fff) << 16,
            400,
        );
        condition_masks();
        verify_win32(&real);
        verify_native(&real);
        ExitProcess(0)
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
