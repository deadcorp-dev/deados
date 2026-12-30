//! Desktop WPA2 controls. The GUI thread owns this buffer. Never use a
//! window caption, clipboard, command line or saved setting for the password.
use super::*;
mod saved;
pub(super) fn tick() {
    saved::tick()
}
pub(super) fn page() -> bool {
    saved::page()
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn DeadosWlanLab(action: u32, report: *mut abi::WlanLabReport, bytes: u32) -> u32;
}

static mut JOIN: abi::WifiJoin = abi::WifiJoin::EMPTY;
static mut NOTE: Option<&'static str> = None;

pub(super) fn status() -> Option<u32> {
    let mut link = abi::WlanLink::default();
    let code = unsafe {
        DeadosWlanLab(
            abi::WIFI_STATUS,
            (&raw mut link).cast(),
            size_of_val(&link) as u32,
        )
    };
    (code == 0).then_some(link.state)
}

pub(super) fn message(data: Snapshot) -> Option<&'static str> {
    let state = data.wifi?;
    if let Some(note) = unsafe { NOTE } {
        return Some(note);
    }
    if let Some(message) = saved::warning() {
        return Some(message);
    }
    if data.radio.is_some_and(|r| r.switch == abi::WLAN_RF_BLOCKED) {
        return Some("Turn on the wireless switch");
    }
    if state != abi::WLAN_LINK_ACTIVE && saved::scheduled() {
        return Some("Auto-reconnect pending");
    }
    Some(match state {
        abi::WLAN_LINK_ACTIVE => "Associated with WPA2-Personal",
        abi::WLAN_LINK_LOST => "Wi-Fi connection lost",
        abi::WLAN_LINK_STOP_FAILED => "Radio stopped responding. Restart required",
        abi::WLAN_LINK_FAULT => "Wireless adapter error",
        _ => "WPA2-Personal   /   2.4 GHz",
    })
}

pub(super) fn editing() -> bool {
    unsafe { JOIN.ssid_len != 0 }
}

pub(super) fn reset() {
    // SAFETY: no callbacks while clearing the GUI thread's fixed buffer.
    unsafe {
        for b in &mut *(&raw mut JOIN.pass) {
            core::ptr::write_volatile(b, 0);
        }
        JOIN = abi::WifiJoin::EMPTY;
        saved::reset();
        NOTE = None;
    }
}

pub(super) fn character(ch: usize) {
    unsafe {
        let n = JOIN.pass_len as usize;
        match ch {
            8 if n != 0 => {
                JOIN.pass[n - 1] = 0;
                JOIN.pass_len -= 1;
            }
            32..=126 if n < 63 => {
                JOIN.pass[n] = ch as u8;
                JOIN.pass_len += 1;
            }
            32..=126 => NOTE = Some("Maximum length is 63 characters"),
            _ => return,
        }
        if n < 63 || ch == 8 {
            NOTE = None;
        }
    }
}

pub(super) fn actions(data: Snapshot) -> impl Iterator<Item = Action> {
    let edit = editing();
    let wifi = data.wifi.is_some() && !edit && !page();
    let count = if wifi {
        usize::from(data.scan.count)
    } else {
        0
    };
    let pair = if edit {
        [Action::Submit, Action::Cancel]
    } else {
        [Action::Details, Action::Refresh]
    };
    pair.into_iter()
        .filter(|_| !page())
        .chain(edit.then_some(Action::Remember))
        .chain(wifi.then_some(Action::Wifi))
        .chain((0..count).map(Action::Network))
        .chain(wifi.then_some(Action::Saved))
        .chain(saved::actions(data).filter(|_| page()))
}

pub(super) fn step(data: Snapshot, focus: Option<Action>, reverse: bool) -> Option<Action> {
    let n = actions(data).count();
    let i = actions(data)
        .position(|a| Some(a) == focus)
        .unwrap_or(n - 1);
    actions(data).nth((i + if reverse { n - 1 } else { 1 }) % n)
}

pub(super) fn invoke(action: Action, data: Snapshot) {
    unsafe {
        PRESSED = None;
        HOT = None;
        let result = match action {
            Action::Remember if editing() => {
                saved::toggle();
                FOCUS = Some(Action::Submit);
                return;
            }
            Action::Saved => {
                saved::open();
                return;
            }
            Action::Back => {
                reset();
                FOCUS = Some(Action::Saved);
                return;
            }
            Action::StopRetry if page() && saved::scheduled() => {
                let code = DeadosWlanLab(abi::WIFI_LEAVE, null_mut(), 0);
                saved::query();
                NOTE = if code == 0 {
                    Some("Retries off until restart or reconnect.")
                } else {
                    Some("Could not stop retries")
                };
                FOCUS = Some(Action::Back);
                return;
            }
            Action::Use(i) if page() => saved::select(i, false),
            Action::Forget(i) if page() => {
                NOTE = if saved::select(i, true) == 0 {
                    None
                } else {
                    Some("Could not forget network")
                };
                FOCUS = Some(Action::Back);
                return;
            }
            Action::Network(i) if data.wifi.is_some() && i < usize::from(data.scan.count) => {
                let name = data.scan.entries[i];
                if !(1..=32).contains(&name.len) || name.bands & 1 == 0 {
                    NOTE = Some("Select a 2.4 GHz network");
                    return;
                }
                reset();
                JOIN.ssid = name.ssid;
                JOIN.ssid_len = u32::from(name.len);
                FOCUS = Some(Action::Submit);
                return;
            }
            Action::Submit if editing() => {
                if JOIN.pass_len < 8 {
                    NOTE = Some("Enter at least 8 characters");
                    return;
                }
                let remember = saved::remember();
                let result = DeadosWlanLab(
                    if remember {
                        abi::WIFI_REMEMBER
                    } else {
                        abi::WIFI_JOIN
                    },
                    (&raw mut JOIN).cast(),
                    size_of::<abi::WifiJoin>() as u32,
                );
                reset();
                if remember && result == 0 {
                    saved::persist()
                }
                result
            }
            Action::Wifi if data.wifi.is_some() => {
                let op = if data.wifi == Some(abi::WLAN_LINK_ACTIVE) {
                    abi::WIFI_LEAVE
                } else {
                    abi::WIFI_SCAN
                };
                DeadosWlanLab(op, null_mut(), 0)
            }
            Action::Cancel => 0,
            _ => return,
        };
        reset();
        saved::query();
        FOCUS = Some(Action::Wifi);
        NOTE = match result {
            0 => None,
            5 | 170 => Some("Wi-Fi is in use by another process"),
            8 => Some("No free network adapter slot"),
            112 => Some("Four networks saved. Forget one first."),
            21 => Some("Check the wireless switch"),
            4319 => Some("Secure random source unavailable"),
            31 => Some("Radio shutdown failed. Restart required"),
            50 => Some("Unsupported network or channel"),
            87 => Some("Check the network name and password"),
            1168 => Some("Network no longer in range"),
            1460 => Some("WPA2 timed out. Check the password"),
            _ => Some("Wi-Fi failed. See NETDIAG /WLAN"),
        };
        refresh();
    }
}

pub(super) fn button(dc: Handle, data: Snapshot, action: Action, title: &str) {
    let area = bounds(action, data);
    unsafe {
        let down = HOT == Some(action) && PRESSED == HOT;
        paint::fill(dc, area, 15);
        paint::edge(
            dc,
            area,
            if down { 16 } else { 20 },
            if down { 20 } else { 16 },
        );
        label(dc, title, area, false, GetSysColor(18), 1);
    }
}

pub(super) fn draw(dc: Handle, data: Snapshot) {
    unsafe {
        if page() {
            saved::draw(dc, data);
            if let Some(action) = FOCUS {
                let a = bounds(action, data);
                DrawFocusRect(dc, &rect(a.left + 3, a.top + 3, a.right - 3, a.bottom - 3));
            }
            return;
        }
        let ink = GetSysColor(8);
        let name = win32::text::ssid(&(&*(&raw const JOIN.ssid))[..JOIN.ssid_len as usize]);
        label(
            dc,
            "Connect to Wi-Fi",
            rect(15, 10, WIDTH - 15, 32),
            true,
            ink,
            0,
        );
        label(dc, &name, rect(15, 33, WIDTH - 15, 53), false, ink, 0);
        label(
            dc,
            "WPA2-Personal password",
            rect(15, 61, WIDTH - 15, 81),
            false,
            ink,
            0,
        );
        let field = rect(15, 82, WIDTH - 15, 108);
        paint::fill(dc, field, 5);
        paint::edge(dc, field, 16, 20);
        let mask = "*".repeat((JOIN.pass_len as usize).min(30));
        label(
            dc,
            &format!("{mask}|"),
            rect(20, 84, WIDTH - 20, 106),
            false,
            ink,
            0,
        );
        label(
            dc,
            NOTE.unwrap_or("8 to 63 printable ASCII characters"),
            rect(15, 111, WIDTH - 15, 134),
            false,
            if crate::desktop::appearance() == deados_abi::Appearance::Dark {
                colorref(200, 200, 200)
            } else {
                colorref(83, 83, 83)
            },
            0,
        );
        saved::checkbox(dc, data);
        button(dc, data, Action::Submit, "Connect");
        button(dc, data, Action::Cancel, "Cancel");
        if let Some(action) = FOCUS {
            let a = bounds(action, data);
            DrawFocusRect(dc, &rect(a.left + 3, a.top + 3, a.right - 3, a.bottom - 3));
        }
    }
}
