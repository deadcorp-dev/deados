use super::{Page, UNKNOWN};
use alloc::{format, string::String, vec};
use core::{mem::MaybeUninit, ptr::null};
use deados_abi::DisplayDiagnostics;
use win32::{cfgmgr32::*, display::*, runtime::string};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn DeadosQueryDisplayDiagnostics(out: *mut DisplayDiagnostics, bytes: u32) -> u32;
}

fn property(node: DevInst, field: u32) -> Option<String> {
    let mut data = [0u16; 256];
    let mut bytes = size_of_val(&data) as u32;
    let mut kind = 0;
    let result = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            node,
            field,
            &mut kind,
            data.as_mut_ptr().cast(),
            &mut bytes,
            0,
        )
    };
    if result != CR_SUCCESS
        || !matches!(kind, 1 | 7)
        || bytes % 2 != 0
        || bytes as usize > size_of_val(&data)
    {
        return None;
    }
    // The first hardware ID is the most specific entry in REG_MULTI_SZ.
    Some(string(&data[..bytes as usize / 2]))
}

// The current display provider has no adapter-to-devnode mapping. Only attach
// PnP data when there is a single started display device.
fn display_node() -> Option<DevInst> {
    let flags = CM_GETIDLIST_FILTER_PRESENT;
    let mut length = 0;
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut length, null(), flags) } != CR_SUCCESS
        || !(1..=32768).contains(&length)
    {
        return None;
    }
    let mut list = vec![0u16; length as usize];
    if unsafe { CM_Get_Device_ID_ListW(null(), list.as_mut_ptr(), length, flags) } != CR_SUCCESS {
        return None;
    }
    let mut rest = list.as_slice();
    let mut found = None;
    while *rest.first()? != 0 {
        let end = rest.iter().position(|&v| v == 0)?;
        let mut node = 0;
        if unsafe { CM_Locate_DevNodeW(&mut node, rest.as_ptr(), 0) } != CR_SUCCESS {
            return None;
        }
        rest = &rest[end + 1..];
        if property(node, CM_DRP_CLASS)?.eq_ignore_ascii_case("Display") {
            let (mut status, mut problem) = (0, 0);
            if unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) } != CR_SUCCESS {
                return None;
            }
            if status & DN_STARTED != 0 && found.replace(node).is_some() {
                return None;
            }
        }
    }
    found
}

fn output() -> (String, String, (&'static str, String)) {
    let mut buffer = MaybeUninit::<DisplayDiagnostics>::uninit();
    if unsafe { DeadosQueryDisplayDiagnostics(buffer.as_mut_ptr(), size_of_val(&buffer) as u32) }
        != 0
    {
        return (
            String::new(),
            String::new(),
            ("Display status", String::new()),
        );
    }
    // Success guarantees that the full snapshot was copied.
    let info = unsafe { buffer.assume_init() };
    let [width, height, pitch] = info.output;
    let mut output = String::new();
    let mut scaling = String::new();
    if width != 0 && height != 0 {
        output = format!("{width} x {height}, {pitch} bytes per row");
        let [vw, vh] = info.viewport;
        if info.desktop == [width, height] {
            scaling = "1:1 (no scaling)".into();
        } else if vw != 0 && vh != 0 {
            scaling = format!("Scaled to {vw} x {vh}");
        }
    }
    let probe = info.probe.split(|&v| v == 0).next().unwrap_or_default();
    let [fw, fh, _] = info.firmware;
    let detail = if info.last_change_failed != 0 {
        ("Display status", "Last mode change failed".into())
    } else if let Ok(reason) = core::str::from_utf8(probe)
        && !reason.is_empty()
    {
        ("Display status", reason.replace('\n', " / "))
    } else if fw != 0 && fh != 0 {
        ("Firmware mode", format!("{fw} x {fh}"))
    } else {
        ("Display status", String::new())
    };
    (output, scaling, detail)
}

pub(super) fn page() -> Page {
    let mut device: DisplayDeviceW = unsafe { core::mem::zeroed() };
    device.size = size_of_val(&device) as u32;
    let mut name = String::new();
    let mut id = String::new();
    let mut service = String::new();
    if unsafe { EnumDisplayDevicesW(null(), 0, &mut device, 0) } != 0 {
        name = string(&device.description);
        id = string(&device.id);
        if let Some(node) = display_node() {
            if id.is_empty() {
                id = property(node, CM_DRP_HARDWAREID).unwrap_or_default();
            }
            service = property(node, CM_DRP_SERVICE).unwrap_or_default();
        }
    }
    let mut mode = DevModeW::new();
    let mut desktop = String::new();
    let mut rate = String::new();
    let mut version = String::new();
    if unsafe { EnumDisplaySettingsW(null(), ENUM_CURRENT_SETTINGS, &mut mode) } != 0 {
        desktop = format!(
            "{} x {}, {}-bit color",
            mode.pels_width, mode.pels_height, mode.bits_per_pel
        );
        if mode.fields & DM_DISPLAYFREQUENCY != 0 && mode.display_frequency > 1 {
            rate = format!("{} Hz", mode.display_frequency);
        }
        if mode.driver_version != 0 {
            version = format!("{}", mode.driver_version);
        }
    }
    let (physical, scaling, detail) = output();
    Page {
        groups: ["Display Adapter", "Current Output"],
        rows: [
            ("Name", name),
            ("Hardware ID", id),
            ("Driver service", service),
            ("Driver (DEVMODE)", version),
            // Neither the pitch nor the mapped scanout pages measure VRAM.
            ("Video memory", UNKNOWN.into()),
            ("Desktop mode", desktop),
            ("Refresh rate", rate),
            ("Physical output", physical),
            ("Scaling", scaling),
            detail,
        ],
    }
}
