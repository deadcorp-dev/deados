//! The boot handoff donates immutable modules to one filesystem namespace.
//! The loader and registry consume files from this volume rather than each
//! interpreting physical module ranges and inventing independent file owners.
use core::mem::MaybeUninit;
use deados_bootinfo::BootInfo;
use deados_kernel::io::{Basic, Volume};
// Boot DLLs, ordinary data files and writable names share one namespace budget.
pub(crate) const NAMESPACE_NODES: usize = 8192;
pub(crate) type SystemVolume = Volume<'static, NAMESPACE_NODES>;
pub(crate) const ROOT: &str = "\\Device\\BootVolume";
// Boot mounts once and donates these names for the filesystem's lifetime.
// Every dynamic boot name belongs to one volume node. Use that same
// bound for DLLs, programs and file:/ data, including both PE machines.
static mut BOOT_NAMES: [[u16; 128]; NAMESPACE_NODES] = [[0; 128]; NAMESPACE_NODES];
pub(crate) const PROGRAMS: [&str; 6] = [
    "\\Device\\BootVolume\\Windows\\System32\\explorer.exe",
    "\\Device\\BootVolume\\Windows\\System32\\run.exe",
    "\\Device\\BootVolume\\Windows\\System32\\winver.exe",
    "\\Device\\BootVolume\\Windows\\System32\\registry-probe.exe",
    "\\Device\\BootVolume\\Windows\\System32\\process-probe.exe",
    "\\Device\\BootVolume\\Windows\\System32\\provider-probe.exe",
];
pub(crate) const HIVES: [&str; 2] = [
    "\\Device\\BootVolume\\Windows\\System32\\Config\\SOFTWARE",
    "\\Device\\BootVolume\\Windows\\System32\\Config\\SYSTEM",
];
pub(crate) const FONTS: [&str; 8] = [
    "\\Device\\BootVolume\\Windows\\Fonts\\selawk.ttf",
    "\\Device\\BootVolume\\Windows\\Fonts\\selawkb.ttf",
    "\\Device\\BootVolume\\Windows\\Fonts\\selawkl.ttf",
    "\\Device\\BootVolume\\Windows\\Fonts\\selawksl.ttf",
    "\\Device\\BootVolume\\Windows\\Fonts\\selawksb.ttf",
    "\\Device\\BootVolume\\Windows\\Fonts\\tahoma.ttf",
    "\\Device\\BootVolume\\Windows\\Fonts\\tahomabd.ttf",
    "\\Device\\BootVolume\\Windows\\Fonts\\system.ttf",
];
macro_rules! path {
    ($text:expr) => {{
        static PATH: [u16; ($text).len()] = deados_abi::ascii_wide($text);
        &PATH[..]
    }};
}
// Verification trees use a single boot module to avoid a loader
// command per texture. Each record holds a relative ASCII path and a
// page-aligned payload. Bit 31 marks private RAM files since version 2.
// Version 3 adds bit 30 for a directory accepting new DOSFS entries.
fn mount_tree(
    volume: &mut SystemVolume,
    names: &mut core::slice::IterMut<'static, [u16; 128]>,
    mut bytes: &'static [u8],
    memory: &mut deados_kernel::memory::PhysicalMemory<'_>,
) -> Result<(), &'static str> {
    let flags = match bytes.get(..8) {
        Some(b"DOSTREE1") => 0,
        Some(b"DOSTREE2") => 1 << 31,
        Some(b"DOSTREE3") => 3 << 30,
        _ => return Err("bad fixture signature"),
    };
    bytes = &bytes[8..];
    let mut offset = 8usize;
    while !bytes.is_empty() {
        let header = bytes.get(..8).ok_or("short fixture header")?;
        let record = u32::from_le_bytes(header[..4].try_into().unwrap());
        let writable = record & flags & (1 << 31) != 0;
        let directory = record & flags & (1 << 30) != 0;
        let name_len = (record & !flags) as usize;
        let size = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
        let path = names.next().ok_or("fixture file capacity")?;
        let prefix = ROOT.len() + 1;
        if name_len == 0 || name_len > path.len() - prefix {
            return Err("fixture path length");
        }
        let name = bytes.get(8..8 + name_len).ok_or("short fixture name")?;
        if !name.iter().all(|b| b.is_ascii_graphic() || *b == b' ') || name.contains(&b'\\') {
            return Err("invalid fixture character");
        }
        for (out, b) in path
            .iter_mut()
            .zip(ROOT.bytes().chain([b'\\']).chain(name.iter().copied()))
        {
            *out = u16::from(if b == b'/' { b'\\' } else { b });
        }
        let start = (offset + 8 + name_len).next_multiple_of(4096) - offset;
        let end = start.checked_add(size).ok_or("fixture size overflow")?;
        let data = bytes.get(start..end).ok_or("short fixture payload")?;
        let path = &path[..prefix + name_len];
        let basic = Basic {
            times: [0; 4],
            attributes: if writable { 0x20 } else { 0x21 },
        };
        if directory {
            if writable || size != 0 {
                return Err("invalid fixture directory flags or size");
            }
            volume.add_boot_directory(path).map_err(|_| "invalid fixture directory")?;
        } else if writable {
            let name = names.next().ok_or("fixture name capacity")?;
            let run = memory.allocate_run(size.div_ceil(4096).max(1))
                .map_err(|_| "insufficient fixture RAM")?;
            // SAFETY: fresh, exclusively owned pages donated for the
            // entire boot. No writable alias of a boot module is created.
            let data_copy = unsafe {
                let at = crate::arch::physical::window::<u8>(run.address());
                core::ptr::write_bytes(at, 0, run.pages() * 4096);
                core::slice::from_raw_parts_mut(at, run.pages() * 4096)
            };
            let buffers = deados_kernel::io::Buffers { name, data: data_copy };
            volume.add_resident_file(path, data, basic, buffers)
                .map_err(|_| "invalid resident fixture file")?;
        } else {
            volume.add_file(path, data, basic).map_err(|_| "invalid fixture file")?;
        }
        offset += end;
        bytes = &bytes[end..];
    }
    Ok(())
}

/// Called once on the bootstrap processor. Hand off a single exclusive
/// reference so the volume tables never travel by value through the boot
/// stack alongside the desktop and initial process.
#[inline(never)]
pub(crate) unsafe fn mount(boot: &BootInfo<'static>, memory: &mut deados_kernel::memory::PhysicalMemory<'_>) -> &'static mut SystemVolume {
    static mut VOLUME: MaybeUninit<SystemVolume> = MaybeUninit::uninit();
    let storage = unsafe { &mut *(&raw mut VOLUME) };
    let volume = storage.write(SystemVolume::new(path!(ROOT)).expect("boot-volume identity"));
    for (name, path) in [
        ("registry-SOFTWARE", path!(HIVES[0])),
        ("registry-SYSTEM", path!(HIVES[1])),
        ("font-selawk.ttf", path!(FONTS[0])),
        ("font-selawkb.ttf", path!(FONTS[1])),
        ("font-selawkl.ttf", path!(FONTS[2])),
        ("font-selawksl.ttf", path!(FONTS[3])),
        ("font-selawksb.ttf", path!(FONTS[4])),
        ("font-system.ttf", path!(FONTS[7])),
        ("font-tahoma.ttf", path!(FONTS[5])),
        ("font-tahomabd.ttf", path!(FONTS[6])),
    ] {
        let Some(module) = boot.modules().find(|m| m.command == name) else {
            continue;
        };
        assert!(boot.usable_range(module.start, module.end - module.start));
        // SAFETY: the boot owner validates a retained immutable module in RAM;
        // PhysicalMemory reserves it for the complete filesystem/loader loan.
        let bytes = unsafe {
            core::slice::from_raw_parts(
                crate::arch::physical::window::<u8>(module.start),
                (module.end - module.start) as usize,
            )
        };
        volume
            .add_file(
                path,
                bytes,
                Basic {
                    times: [0; 4],
                    attributes: 0x21,
                },
            )
            .expect("declared boot file");
    }
    // Executables and DLLs are ordinary declared boot files. Adding another PE
    // to the manifest does not require an application-specific kernel branch.
    let names = unsafe { &mut *(&raw mut BOOT_NAMES) };
    let mut names = names.iter_mut();
    for module in boot.modules() {
        let name = module.command;
        if name == "fixture-tree" && crate::init::trace_loader() {
            assert!(boot.usable_range(module.start, module.end - module.start));
            // The physical owner pins the complete module just like file:/.
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    crate::arch::physical::window::<u8>(module.start),
                    (module.end - module.start) as usize,
                )
            };
            mount_tree(volume, &mut names, bytes, memory).expect("verification file tree");
            continue;
        }
        if let Some(relative) = name.strip_prefix("file:/") {
            if relative.is_empty()
                || relative.split('/').any(|p| {
                    p.is_empty()
                        || matches!(p, "." | "..")
                        || !p
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
                })
            {
                continue;
            }
            let path = names.next().expect("boot file name capacity");
            let count = ROOT.len() + 1 + relative.len();
            assert!(count <= path.len());
            for (out, byte) in path.iter_mut().zip(
                ROOT.bytes()
                    .chain(core::iter::once(b'\\'))
                    .chain(relative.bytes().map(|b| if b == b'/' { b'\\' } else { b })),
            ) {
                *out = u16::from(byte);
            }
            assert!(boot.usable_range(module.start, module.end - module.start));
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    crate::arch::physical::window::<u8>(module.start),
                    (module.end - module.start) as usize,
                )
            };
            volume
                .add_file(
                    &path[..count],
                    bytes,
                    Basic {
                        times: [0; 4],
                        attributes: 0x21,
                    },
                )
                .expect("declared boot data");
            continue;
        }
        let name = name.strip_prefix("compositor:").unwrap_or(name);
        if !name
            .as_bytes()
            .get(name.len().saturating_sub(4)..)
            .is_some_and(|suffix| {
                suffix.eq_ignore_ascii_case(b".dll") || suffix.eq_ignore_ascii_case(b".exe")
            })
        {
            continue;
        }
        let Ok(name) = deados_kernel::process::modules::ModuleName::new(name) else {
            continue;
        };
        const PREFIX: &str = "\\Device\\BootVolume\\Windows\\System32\\";
        let path = names.next().expect("boot PE name capacity");
        let count = PREFIX.len() + name.as_str().len();
        assert!(count <= path.len());
        for (out, byte) in path
            .iter_mut()
            .zip(PREFIX.bytes().chain(name.as_str().bytes()))
        {
            *out = u16::from(byte);
        }
        assert!(boot.usable_range(module.start, module.end - module.start));
        let bytes = unsafe {
            core::slice::from_raw_parts(
                crate::arch::physical::window::<u8>(module.start),
                (module.end - module.start) as usize,
            )
        };
        volume
            .add_file(
                &path[..count],
                bytes,
                Basic {
                    times: [0; 4],
                    attributes: 0x21,
                },
            )
            .expect("declared boot PE");
    }
    volume
}
pub(crate) fn lookup(volume: &SystemVolume, path: &str) -> Option<&'static [u8]> {
    let mut units = [0; 160];
    if path.len() > units.len() || !path.is_ascii() {
        return None;
    }
    for (unit, byte) in units.iter_mut().zip(path.bytes()) {
        *unit = byte as u16;
    }
    volume.immutable_bytes(volume.lookup(None, &units[..path.len()], false).ok()?)
}
