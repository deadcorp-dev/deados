//! Only the kernel can open the opaque profile file. Keep the last read
//! bytes to avoid replacing a file that has changed since startup.
use super::*;
use alloc::vec::Vec;

static mut LOADED: bool = false;
static mut INVALID: Option<u32> = None;
static mut DIRTY: bool = false;
static mut PREVIOUS_FILE: Option<Vec<u8>> = None;
static mut PAGE: bool = false;
static mut REMEMBER: bool = false;
static mut LIST: Option<abi::WifiList> = None;

fn transfer<T>(op: u32, record: &mut T) -> u32 {
    unsafe { DeadosWlanLab(op, (record as *mut T).cast(), size_of::<T>() as u32) }
}
pub(super) fn query() -> Option<abi::WifiList> {
    let mut list = abi::WifiList::default();
    if transfer(abi::WIFI_LIST, &mut list) != 0 || usize::from(list.count) > list.names.len() {
        return None;
    }
    unsafe { LIST = Some(list) }
    Some(list)
}
fn path(drive: u8) -> Vec<u16> {
    if drive == b'C' {
        r"C:\Users\Default\AppData\Local\wifi.dat"
            .encode_utf16()
            .collect()
    } else {
        format!(r"{}:\DEADOS.WFI", drive as char)
            .encode_utf16()
            .collect()
    }
}
fn read(drive: u8) -> Result<Option<Vec<u8>>, u32> {
    match files::contents(&path(drive), abi::WIFI_FILE_BYTES) {
        Ok(bytes) if bytes.len() == abi::WIFI_FILE_BYTES => Ok(Some(bytes)),
        Err(2 | 3) => Ok(None),
        Ok(_) => Err(13),
        Err(code) => Err(code),
    }
}
pub(super) fn scheduled() -> bool {
    unsafe { LIST.is_some_and(|l| l.scheduled != 0) }
}
pub(super) fn tick() {
    let previous = scheduled();
    let Some(mut list) = query() else { return };
    unsafe {
        if !LOADED {
            LOADED = true;
            if list.drive != 0 && list.count == 0 {
                match read(list.drive) {
                    Ok(Some(bytes)) => {
                        let mut record = [0; abi::WIFI_FILE_BYTES];
                        record.copy_from_slice(&bytes);
                        if transfer(abi::WIFI_IMPORT, &mut record) == 0 {
                            PREVIOUS_FILE = Some(bytes);
                            let Some(updated) = query() else { return };
                            list = updated;
                        } else {
                            INVALID = Some(13)
                        }
                    }
                    Ok(None) => {}
                    Err(code) => INVALID = Some(code),
                }
            }
        }
        // Never start radio work behind a password prompt or a mouse click.
        if list.pending != 0 && !visible() {
            let code = DeadosWlanLab(abi::WIFI_AUTO, null_mut(), 0);
            query();
            NOTE = match code {
                0 | 21 | 1168 => None,
                1460 => Some("WPA2 timed out. Check the password"),
                50 => Some("Unsupported network or channel"),
                _ => Some("Could not reconnect to saved Wi-Fi"),
            };
        }
        if visible() && previous != scheduled() {
            if FOCUS == Some(Action::StopRetry) {
                FOCUS = Some(Action::Back);
            }
            InvalidateRect(PANEL, null(), 0);
        }
    }
}
pub(super) fn persist() {
    unsafe {
        let Some(list) = query() else {
            DIRTY = true;
            return;
        };
        if list.drive == 0 || matches!(INVALID, Some(_)) {
            return;
        }
        DIRTY = true;
        let mut blob = [0; abi::WIFI_FILE_BYTES];
        if transfer(abi::WIFI_EXPORT, &mut blob) != 0 {
            return;
        }
        if read(list.drive).is_ok_and(|bytes| bytes == PREVIOUS_FILE)
            && files::replace(&path(list.drive), &blob).is_ok()
        {
            PREVIOUS_FILE = Some(blob.to_vec());
            DIRTY = false;
        }
    }
}
pub(super) fn warning() -> Option<&'static str> {
    unsafe {
        if matches!(INVALID, Some(_)) {
            Some("Cannot open saved Wi-Fi file")
        } else if DIRTY {
            Some("Changes not saved to disk")
        } else if LIST.is_some_and(|l| l.drive == 0 && l.count > 0) {
            Some("Saved until restart only")
        } else {
            None
        }
    }
}
pub(super) fn page() -> bool {
    unsafe { PAGE }
}
pub(super) fn remember() -> bool {
    unsafe { REMEMBER }
}
pub(super) fn reset() {
    unsafe {
        PAGE = false;
        REMEMBER = false
    }
}
pub(super) fn count() -> usize {
    unsafe { LIST.map_or(0, |l| l.count as usize) }
}
pub(super) fn toggle() {
    unsafe { REMEMBER = !REMEMBER }
}
pub(super) fn open() {
    query();
    unsafe {
        PAGE = true;
        NOTE = None;
        FOCUS = Some(Action::Back);
    }
}
pub(super) fn select(i: usize, forget: bool) -> u32 {
    let Some(list) = (unsafe { LIST }) else {
        return 1168;
    };
    if i >= list.count as usize {
        return 1168;
    }
    let mut name = list.names[i];
    let code = transfer(
        if forget {
            abi::WIFI_FORGET
        } else {
            abi::WIFI_REJOIN
        },
        &mut name,
    );
    if forget && code == 0 {
        persist()
    }
    code
}
pub(super) fn actions(data: Snapshot) -> impl Iterator<Item = Action> {
    let active = data.wifi == Some(abi::WLAN_LINK_ACTIVE);
    core::iter::once(Action::Back)
        .chain((0..count()).flat_map(move |i| {
            (!active)
                .then_some(Action::Use(i))
                .into_iter()
                .chain(core::iter::once(Action::Forget(i)))
        }))
        .chain((!active && scheduled()).then_some(Action::StopRetry))
}
pub(super) fn checkbox(dc: Handle, data: Snapshot) {
    let area = bounds(Action::Remember, data);
    let text = unsafe {
        if matches!(INVALID, Some(_)) || LIST.is_none_or(|l| l.drive == 0) {
            "Reconnect after sleep this session"
        } else {
            "Save and reconnect automatically"
        }
    };
    let mark = if remember() { "[x]" } else { "[ ]" };
    label(
        dc,
        &format!("{mark}  {text}"),
        rect(area.left + 5, area.top, area.right, area.bottom),
        false,
        unsafe { GetSysColor(8) },
        0,
    );
}
pub(super) fn draw(dc: Handle, data: Snapshot) {
    unsafe {
        let ink = GetSysColor(8);
        label(
            dc,
            "Saved Wi-Fi networks",
            rect(15, 9, 295, 31),
            true,
            ink,
            0,
        );
        let error = INVALID.map(|code| format!("Cannot load Wi-Fi file (error {code})"));
        let hint = error
            .as_deref()
            .or(NOTE)
            .or(warning())
            .unwrap_or(if count() == 0 {
                "Choose Save when connecting to Wi-Fi."
            } else if data.wifi == Some(abi::WLAN_LINK_ACTIVE) {
                "Disconnect before changing networks."
            } else if scheduled() {
                "Close the panel to allow reconnection."
            } else {
                "Select a network to reconnect."
            });
        label(dc, hint, rect(15, 32, 295, 54), false, ink, 0);
        if let Some(list) = LIST {
            for (i, n) in list.names[..count()].iter().enumerate() {
                let y = 64 + 39 * i as i32;
                let active = data.wifi == Some(abi::WLAN_LINK_ACTIVE);
                label(
                    dc,
                    &win32::text::ssid(&n.ssid[..n.len as usize]),
                    rect(16, y, if active { 215 } else { 141 }, y + 25),
                    false,
                    ink,
                    0,
                );
                if !active {
                    button(dc, data, Action::Use(i), "Connect")
                }
                button(dc, data, Action::Forget(i), "Forget");
            }
        }
        if scheduled() && data.wifi != Some(abi::WLAN_LINK_ACTIVE) {
            button(dc, data, Action::StopRetry, "Stop automatic retries");
        }
        button(dc, data, Action::Back, "Back");
    }
}
