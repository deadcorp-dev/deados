use super::{Page, UNKNOWN};
use alloc::{format, string::String};
use core::{arch::x86_64::__cpuid, ptr::null_mut};
use win32::{
    advapi32::*,
    runtime::{string, wide},
    *,
};

fn processor(info: &SystemInfo) -> String {
    if __cpuid(0x80000000).eax >= 0x80000004 {
        let mut bytes = [0; 48];
        for (i, chunk) in bytes.chunks_exact_mut(16).enumerate() {
            let r = __cpuid(0x80000002 + i as u32);
            for (dst, word) in chunk.chunks_exact_mut(4).zip([r.eax, r.ebx, r.ecx, r.edx]) {
                dst.copy_from_slice(&word.to_le_bytes());
            }
        }
        let name = bytes.split(|&v| v == 0).next().unwrap_or_default();
        if let Ok(name) = core::str::from_utf8(name)
            && !name.trim().is_empty()
            && name.bytes().all(|c| c == b' ' || c.is_ascii_graphic())
        {
            return name.trim().into();
        }
    }
    format!(
        "Family {} Model {} Stepping {}",
        info.level,
        info.revision >> 8,
        info.revision & 255
    )
}

fn firmware() -> [String; 2] {
    let mut key = null_mut();
    let machine = 0x80000002u32 as i32 as isize as Handle;
    let path = wide(r"HARDWARE\DESCRIPTION\System\BIOS");
    if unsafe { RegOpenKeyExW(machine, path.as_ptr(), 0, 1, &mut key) } != 0 {
        return Default::default();
    }
    let values = ["BaseBoardProduct", "BIOSVersion"].map(|name| {
        let mut data = [0u16; 256];
        let mut size = size_of_val(&data) as u32;
        let mut kind = 0;
        let status = unsafe {
            RegQueryValueExW(
                key,
                wide(name).as_ptr(),
                null_mut(),
                &mut kind,
                data.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status == 0 && kind == 1 && size % 2 == 0 && size as usize <= size_of_val(&data) {
            string(&data[..size as usize / 2])
        } else {
            String::new()
        }
    });
    unsafe { RegCloseKey(key) };
    values
}

pub(super) fn page() -> Page {
    let mut info = SystemInfo::default();
    unsafe { GetNativeSystemInfo(&mut info) };
    let [board, bios] = firmware();
    let mut m: MemoryStatus = unsafe { core::mem::zeroed() };
    m.size = size_of::<MemoryStatus>() as u32;
    let [total, free] = if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
        [m.total_physical, m.available_physical].map(|n| format!("{} MiB", n >> 20))
    } else {
        Default::default()
    };
    let seconds = unsafe { GetTickCount64() } / 1000;
    Page {
        groups: ["System Information", "Processor and Memory"],
        rows: [
            ("Operating system", format!("DeadOS {}", branding::RELEASE)),
            (
                "Build",
                option_env!("DEADOS_RELEASE_ID").unwrap_or(UNKNOWN).into(),
            ),
            (
                "Architecture",
                if info.architecture == 9 {
                    "x86_64 (64-bit)"
                } else {
                    UNKNOWN
                }
                .into(),
            ),
            ("Motherboard", board),
            ("BIOS version", bios),
            ("Processor", processor(&info)),
            ("Logical processors", format!("{}", info.processors)),
            ("Usable memory", total),
            ("Available memory", free),
            (
                "System uptime",
                format!(
                    "{} h {:02} min {:02} s",
                    seconds / 3600,
                    seconds / 60 % 60,
                    seconds % 60
                ),
            ),
        ],
    }
}
