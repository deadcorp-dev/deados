//! Operating system version reporting with NT 10 manifest compatibility.
//!
//! Contracts: Microsoft `GetVersionExW`, `GetVersion`, `VerifyVersionInfoW`,
//! `VerSetConditionMask`, `RtlGetVersion` and `RtlVerifyVersionInfo`
//! documentation, and the application manifest `supportedOS` element. The
//! real version comes from the PEB fields the kernel fills at process
//! creation. Suite mask and product type come from KUSER_SHARED_DATA.
use crate::{SetLastError, arch};
use core::sync::atomic::{AtomicU8, Ordering};
use deados_bindings::OsVersionInfoEx;
use deados_version::manifest::{self, Level};
use deados_version::rules::{self, Outcome, Version};

const SHARED_DATA: usize = 0x7ffe_0000;
const SHARED_PRODUCT_TYPE: usize = 0x264;
const SHARED_SUITE_MASK: usize = 0x2d0;
const MANIFEST_RESOURCE: u32 = 24;
const PROCESS_MANIFEST_ID: u32 = 1;
const INSUFFICIENT_BUFFER: u32 = 122;
const BAD_ARGUMENTS: u32 = 160;
const OLD_WIN_VERSION: u32 = 1150;
const STATUS_INVALID_PARAMETER: i32 = 0xc000_000du32 as i32;
const STATUS_REVISION_MISMATCH: i32 = 0xc000_0059u32 as i32;
const WIDE_INFO: u32 = 276;
const WIDE_INFO_EX: u32 = 284;
const ANSI_INFO: u32 = 148;
const ANSI_INFO_EX: u32 = 156;

/// The process manifest's compatibility level. Zero means not yet read.
static LEVEL: AtomicU8 = AtomicU8::new(0);

/// The version the kernel recorded in this process's PEB, with the shared
/// product facts.
fn real() -> Version {
    use arch::offsets::*;
    let peb = arch::peb();
    // SAFETY: the PEB and KUSER_SHARED_DATA exist for the process lifetime.
    unsafe {
        let field = |offset: usize| peb.add(offset).cast::<u32>().read_volatile();
        let service_pack = peb.add(PEB_OS_CSD_VERSION).cast::<u16>().read_volatile();
        let shared = |offset: usize| ((SHARED_DATA + offset) as *const u32).read_volatile();
        Version {
            major: field(PEB_OS_MAJOR_VERSION),
            minor: field(PEB_OS_MINOR_VERSION),
            build: u32::from(peb.add(PEB_OS_BUILD_NUMBER).cast::<u16>().read_volatile()),
            platform: field(PEB_OS_PLATFORM_ID),
            service_pack_major: service_pack >> 8,
            service_pack_minor: service_pack & 0xff,
            suite: shared(SHARED_SUITE_MASK) as u16,
            product: shared(SHARED_PRODUCT_TYPE) as u8,
        }
    }
}

/// The level of the main executable's embedded process manifest, read once.
/// The image stays mapped for the process lifetime.
fn level() -> Level {
    if let Some(level) = Level::from_index(LEVEL.load(Ordering::Relaxed)) {
        return level;
    }
    // SAFETY: the PEB image base names the mapped main executable.
    let image = unsafe {
        arch::peb()
            .add(arch::offsets::PEB_IMAGE_BASE)
            .cast::<usize>()
            .read()
    };
    let bytes = unsafe { crate::resources::bytes(image, MANIFEST_RESOURCE, PROCESS_MANIFEST_ID) };
    let level = bytes.map_or(Level::Windows8, manifest::supported);
    LEVEL.store(level.index(), Ordering::Relaxed);
    level
}

/// The version an application observes through the Win32 version APIs.
/// Only a real version newer than the manifest level is lowered; platform,
/// service pack, suite and product stay real.
fn compatible() -> Version {
    let real = real();
    match level().ceiling() {
        Some((major, minor, build)) if (real.major, real.minor) > (major, minor) => Version {
            major,
            minor,
            build,
            ..real
        },
        _ => real,
    }
}

/// Write the version fields of an `OSVERSIONINFO*` record. `unit` is the
/// byte width of its 128-unit service pack string, which receives only its
/// terminator. The extended tail follows that string.
unsafe fn fill(info: *mut u8, version: &Version, unit: usize, extended: bool, reserved: bool) {
    unsafe {
        let word =
            |offset: usize, value: u32| info.add(offset).cast::<u32>().write_unaligned(value);
        word(4, version.major);
        word(8, version.minor);
        word(12, version.build);
        word(16, version.platform);
        info.add(20).write_bytes(0, unit);
        if extended {
            let tail = info.add(20 + 128 * unit);
            tail.cast::<u16>()
                .write_unaligned(version.service_pack_major);
            tail.add(2)
                .cast::<u16>()
                .write_unaligned(version.service_pack_minor);
            tail.add(4).cast::<u16>().write_unaligned(version.suite);
            tail.add(6).write(version.product);
            if reserved {
                tail.add(7).write(0);
            }
        }
    }
}

unsafe fn get_version(info: *mut u8, base: u32, extended: u32, unit: usize) -> i32 {
    let size = unsafe { info.cast::<u32>().read_unaligned() };
    if size != base && size != extended {
        unsafe { SetLastError(INSUFFICIENT_BUFFER) };
        return 0;
    }
    unsafe { fill(info, &compatible(), unit, size == extended, true) };
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetVersionExW(
    information: *mut deados_bindings::OsVersionInfo,
) -> i32 {
    unsafe { get_version(information.cast(), WIDE_INFO, WIDE_INFO_EX, 2) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetVersionExA(
    information: *mut deados_bindings::OsVersionInfoA,
) -> i32 {
    unsafe { get_version(information.cast(), ANSI_INFO, ANSI_INFO_EX, 1) }
}

/// Major version in the low byte, minor in the next and the build in the
/// high word. The NT platform keeps the top bit clear.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetVersion() -> u32 {
    let version = compatible();
    (version.major & 0xff) | (version.minor & 0xff) << 8 | (version.build & 0x7fff) << 16
}

/// Any size receives the base record. Only `RTL_OSVERSIONINFOEXW` receives
/// the extended fields, and its reserved byte is left unchanged. Like the
/// Win32 entry points, a null record faults as on Windows.
pub(crate) unsafe fn rtl_get_version(information: *mut u8) -> i32 {
    let size = unsafe { information.cast::<u32>().read_unaligned() };
    unsafe { fill(information, &real(), 2, size == WIDE_INFO_EX, false) };
    0
}

unsafe fn requested(info: *const OsVersionInfoEx) -> Version {
    let info = unsafe { info.read_unaligned() };
    Version {
        major: info.major,
        minor: info.minor,
        build: info.build,
        platform: info.platform,
        service_pack_major: info.service_pack_major,
        service_pack_minor: info.service_pack_minor,
        suite: info.suite_mask,
        product: info.product_type,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VerifyVersionInfoW(
    information: *const OsVersionInfoEx,
    type_mask: u32,
    condition_mask: u64,
) -> i32 {
    let wanted = unsafe { requested(information) };
    verify(&wanted, type_mask, condition_mask)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VerifyVersionInfoA(
    information: *const deados_bindings::OsVersionInfoExA,
    type_mask: u32,
    condition_mask: u64,
) -> i32 {
    // The ANSI service pack string changes the offsets of the numeric tail.
    let info = unsafe { information.read_unaligned() };
    let wanted = Version {
        major: info.major,
        minor: info.minor,
        build: info.build,
        platform: info.platform,
        service_pack_major: info.service_pack_major,
        service_pack_minor: info.service_pack_minor,
        suite: info.suite_mask,
        product: info.product_type,
    };
    verify(&wanted, type_mask, condition_mask)
}

fn verify(wanted: &Version, type_mask: u32, condition_mask: u64) -> i32 {
    let error = match rules::verify(&compatible(), wanted, type_mask, condition_mask) {
        Outcome::Satisfied => return 1,
        Outcome::Mismatch => OLD_WIN_VERSION,
        Outcome::Invalid => BAD_ARGUMENTS,
    };
    unsafe { SetLastError(error) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlVerifyVersionInfo(
    information: *const OsVersionInfoEx,
    type_mask: u32,
    condition_mask: u64,
) -> i32 {
    let wanted = unsafe { requested(information) };
    match rules::verify(&real(), &wanted, type_mask, condition_mask) {
        Outcome::Satisfied => 0,
        Outcome::Mismatch => STATUS_REVISION_MISMATCH,
        Outcome::Invalid => STATUS_INVALID_PARAMETER,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn VerSetConditionMask(
    condition_mask: u64,
    type_mask: u32,
    condition: u8,
) -> u64 {
    rules::set_condition(
        condition_mask,
        type_mask,
        condition,
        cfg!(target_arch = "x86"),
    )
}
