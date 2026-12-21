//! System Properties for the desktop's My Computer object.
use super::{art, drives, size};
use alloc::{format, string::String, vec};
use core::ptr::{null, null_mut};
use win32::{
    display::*,
    gui::rect,
    runtime::{string, wide},
    *,
};

const MANAGER: u16 = 110;
const REFRESH: u16 = 111;
const STORAGE: i32 = 112;
const LB_ADDSTRING: u32 = 0x180;
const LB_RESETCONTENT: u32 = 0x184;
static PROCEDURE: DialogProc = dialog;
// The modal loop dispatches desktop events on the shell thread too.
static mut OPEN: bool = false;

fn processor(info: &SystemInfo) -> String {
    use core::arch::x86_64::__cpuid;
    // The extended CPUID brand string is optional and need not end in NUL.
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
        "x86_64 Family {} Model {} Stepping {}",
        info.level,
        info.revision >> 8,
        info.revision & 0xff
    )
}

fn memory() -> String {
    let mut m: MemoryStatus = unsafe { core::mem::zeroed() };
    m.size = size_of::<MemoryStatus>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return "Unavailable".into();
    }
    format!(
        "{} MiB usable, {} MiB available",
        m.total_physical >> 20,
        m.available_physical >> 20
    )
}

fn refresh(w: Handle) {
    unsafe {
        let set = |id, value: &str| gui::set_text(GetDlgItem(w, id), value);
        let mut info = SystemInfo::default();
        GetNativeSystemInfo(&mut info);
        set(102, &processor(&info));
        let n = info.processors;
        set(
            103,
            &format!("{n} logical processor{}", if n == 1 { "" } else { "s" }),
        );
        set(105, &memory());
        let mut gpu: DisplayDeviceW = core::mem::zeroed();
        gpu.size = size_of::<DisplayDeviceW>() as u32;
        if EnumDisplayDevicesW(null(), 0, &mut gpu, 0) != 0 && gpu.description[0] != 0 {
            set(107, &string(&gpu.description));
        } else {
            set(107, "Adapter unavailable");
        }
        let mut mode = DevModeW::new();
        if EnumDisplaySettingsW(null(), ENUM_CURRENT_SETTINGS, &mut mode) != 0 {
            set(
                108,
                &format!(
                    "{} x {} pixels, {}-bit color",
                    mode.pels_width, mode.pels_height, mode.bits_per_pel
                ),
            );
        } else {
            set(108, "Display mode unavailable");
        }

        let list = GetDlgItem(w, STORAGE);
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        let rows = drives();
        let add = |s: &str| SendMessageW(list, LB_ADDSTRING, 0, wide(s).as_ptr() as isize) >= 0;
        let ok = if rows.is_empty() {
            add("Drive information unavailable")
        } else {
            rows.iter().all(|row| {
                let summary = match row.space {
                    Some((total, free)) => format!("{} free of {}", size(free), size(total)),
                    None => "Capacity unavailable".into(),
                };
                add(&format!("{}    {}    {summary}", row.name, row.detail))
            })
        };
        if !ok {
            gui::alert(
                w,
                "System Properties",
                "Could not list all drives.",
                MB_ICONWARNING,
            );
        }
    }
}

fn banner(w: Handle) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(w, &mut ps);
        if !dc.is_null() {
            let width = gui::client(w).right;
            let mark = branding::WORDMARK;
            let mut pixels = vec![0; mark.width * mark.height];
            mark.tint(GetSysColor(5), branding::RED, &mut pixels);
            crate::paint::fill(dc, rect(0, 0, width, 68), 5);
            crate::desktop::blit(dc, 16, 9, mark.width as u32, mark.height as u32, &pixels);
            crate::paint::edge(dc, rect(0, 68, width, 2), 16, 20);
            let mode = SetBkMode(dc, 1);
            let ink = SetTextColor(dc, GetSysColor(8));
            let original = SelectObject(dc, crate::paint::caption_font());
            let line = |s: &str, y| {
                DrawTextW(
                    dc,
                    wide(s).as_ptr(),
                    -1,
                    &mut rect(248, y, width - 264, 20),
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                )
            };
            line(&format!("Version {}", branding::RELEASE), 13);
            SelectObject(dc, GetStockObject(17));
            let build = option_env!("DEADOS_RELEASE_ID").unwrap_or("Development build");
            let short = build.replace(concat!("-", env!("CARGO_PKG_VERSION"), "-release-"), "  ");
            line(&short, 35);
            SelectObject(dc, original);
            SetTextColor(dc, ink);
            SetBkMode(dc, mode);
        }
        EndPaint(w, &ps);
    }
}

unsafe extern "system" fn dialog(w: Handle, msg: u32, wp: usize, _: isize) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                art::caption(w, art::COMPUTER);
                refresh(w);
            }
            WM_PAINT => banner(w),
            WM_COMMAND if wp as u16 == MANAGER => crate::launch("devmgmt.exe"),
            WM_COMMAND if wp as u16 == REFRESH => refresh(w),
            WM_CLOSE | WM_COMMAND if msg == WM_CLOSE || matches!(wp as u16, 1 | 2) => {
                EndDialog(w, 1);
            }
            WM_DESTROY => gui::release_caption_icon(w),
            _ => return 0,
        }
        1
    }
}

pub(crate) fn show() {
    unsafe {
        if OPEN {
            return;
        }
        OPEN = true;
        let result = DialogBoxParamW(
            GetModuleHandleW(null()),
            202usize as *const u16,
            null_mut(),
            Some(core::ptr::read_volatile(&PROCEDURE)),
            0,
        );
        OPEN = false;
        if result < 0 {
            gui::alert(
                null_mut(),
                "System Properties",
                "Unable to open System Properties.",
                MB_ICONWARNING,
            );
        }
    }
}
