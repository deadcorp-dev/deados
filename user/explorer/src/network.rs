//! Only a configured IPv4 address counts as connected.
//! Radio inventory and firmware acknowledgements never imply association.
mod wifi;

pub fn auto_connect() {
    if unsafe { STATE.is_some_and(|s| s.wifi.is_some()) } {
        wifi::tick();
    }
}
use crate::paint;
use alloc::format;
use branding::{classic::Icon, colorref};
use core::{
    mem::MaybeUninit,
    ptr::{null, null_mut},
};
use deados_abi as abi;
use win32::{
    iphlpapi::{GetAdaptersInfo, IpAdapterInfo},
    runtime::wide,
    *,
};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn DeadosResumeWlan(slot: u32) -> u32;
    fn DeadosQueryWlanInventory(data: *mut abi::WlanInventory, bytes: u32) -> u32;
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Wired {
    index: u32,
    wireless: bool,
    address: [u8; 16],
    gateway: [u8; 16],
}

fn address(raw: &[u8; 16]) -> &str {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    core::str::from_utf8(&raw[..end]).unwrap_or_default()
}

impl Wired {
    fn connected(self) -> bool {
        !matches!(address(&self.address), "" | "0.0.0.0")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Radio {
    slot: u32,
    vendor: u16,
    device: u16,
    has_board: bool,
    stop: u16,
    switch: u8,
    firmware: u8,
    records: u8,
    channels: (u8, u8),
}

impl Radio {
    fn status(self) -> &'static str {
        match self.firmware {
            abi::WLAN_PROBE_PROFILE => "Unsupported wireless board or BAR",
            abi::WLAN_PROBE_PNP => "Wireless driver start blocked",
            abi::WLAN_PROBE_MAP => "Radio register mapping failed",
            abi::WLAN_PROBE_PCI => "Radio PCI setup failed",
            abi::WLAN_PROBE_TIMER => "Radio timing unavailable",
            abi::WLAN_PROBE_REMOVED => "Radio no longer accessible",
            abi::WLAN_PROBE_REVISION => "Unsupported radio revision",
            abi::WLAN_PROBE_HBUS => "Wireless controller bus timeout",
            abi::WLAN_PROBE_BUSY => "Wireless controller busy",
            abi::WLAN_PROBE_READY => "Radio ready timeout",
            abi::WLAN_PROBE_CLOCK => "Radio clock timeout",
            abi::WLAN_PROBE_SIGNATURE => "Unexpected NVM signature",
            abi::WLAN_PROBE_LOCK => "NVM lock timeout",
            abi::WLAN_PROBE_READ => "NVM read timeout",
            abi::WLAN_PROBE_ECC => "Radio NVM read error",
            abi::WLAN_PROBE_IDENTITY => "Unexpected board identity",
            abi::WLAN_PROBE_LAYOUT => "Unsupported NVM layout",
            abi::WLAN_PROBE_MAC => "Invalid wireless address",
            abi::WLAN_PROBE_RADIO => "Unsupported radio configuration",
            abi::WLAN_PROBE_TRIM => "Crystal trim unavailable",
            abi::WLAN_PROBE_RESTORE => "Radio register restore failed",
            abi::WLAN_PROBE_QUIESCE => match self.stop {
                abi::WLAN_STOP_HALT => "Radio processor halt failed",
                abi::WLAN_STOP_TX => "Command DMA did not stop",
                abi::WLAN_STOP_QUEUE => "Command queue did not stop",
                abi::WLAN_STOP_SCHEDULER => "Radio scheduler did not stop",
                abi::WLAN_STOP_RX => "Receive DMA did not stop",
                abi::WLAN_STOP_DRAIN => "Radio bus master did not drain",
                abi::WLAN_STOP_PCI => "PCI bus mastering still enabled",
                abi::WLAN_STOP_RESET => "Radio processor reset failed",
                _ => "Radio shutdown failed. See NETDIAG /WLAN",
            },
            abi::WLAN_PROBE_FAILED => "Radio startup failed",
            _ if !self.has_board => "Wireless driver unavailable",
            _ if self.switch == abi::WLAN_RF_BLOCKED => {
                "Wireless is turned off by the hardware switch"
            }
            0 => "Wireless firmware is missing",
            abi::WLAN_FW_COEX_FAILED => "Radio coexistence setup failed",
            abi::WLAN_FW_CRYSTAL_FAILED => "Crystal calibration setup failed",
            abi::WLAN_FW_COMMAND_TIMEOUT => "Calibration command timed out",
            abi::WLAN_FW_CALIB_EMPTY => "No calibration results received",
            abi::WLAN_FW_CALIB_FULL => "Calibration receive buffers full",
            abi::WLAN_FW_CALIB_TIMEOUT => "Calibration completion timed out",
            abi::WLAN_FW_CALIB_INVALID => "Invalid calibration reply",
            abi::WLAN_FW_SCAN_COMPLETE => "Passive scan complete. Not connected.",
            abi::WLAN_FW_SCAN_INVALID => "Wireless scan reply was invalid",
            abi::WLAN_FW_SCAN_TIMEOUT => "Wireless scan timed out",
            abi::WLAN_FW_REJECTED => "Wireless firmware was rejected",
            abi::WLAN_FW_DEFERRED if self.switch == abi::WLAN_RF_ALLOWED => {
                "Radio on. Press F5 to resume startup"
            }
            abi::WLAN_FW_DEFERRED => "Radio switch state unknown",
            abi::WLAN_FW_LAB_READY => "Lab ready. Run NETDIAG /WLAN /TEST 6",
            abi::WLAN_FW_RECEIVER_READY => "Receiver setup complete",
            abi::WLAN_FW_RECEIVER_CONFIG => "No usable channel or radio address",
            abi::WLAN_FW_RECEIVER_PENDING => "Queued message blocked radio setup",
            abi::WLAN_FW_RECEIVER_SETUP => "Radio receiver setup failed",
            abi::WLAN_FW_RUNTIME_FAILED => "Runtime firmware failed",
            abi::WLAN_FW_RF_INTERRUPTED => "Radio switched off during retry",
            abi::WLAN_FW_INIT_IRQ
            | abi::WLAN_FW_INIT_REPLY
            | abi::WLAN_FW_CALIB_COMPLETE
            | abi::WLAN_FW_RUNTIME_ACK
            | abi::WLAN_FW_VERIFIED => "Network scanning is unavailable",
            _ => "Wireless startup test failed",
        }
    }

    fn detail(self) -> &'static str {
        match self.firmware {
            abi::WLAN_FW_RUNTIME_ACK => "Runtime acknowledged calibration",
            abi::WLAN_FW_CALIB_COMPLETE => "Initialization calibration complete",
            abi::WLAN_FW_INIT_IRQ => "Initialization interrupt received",
            abi::WLAN_FW_INIT_REPLY => "Initialization reply received",
            abi::WLAN_FW_RUNTIME_FAILED
            | abi::WLAN_FW_RUNTIME_NO_REPLY
            | abi::WLAN_FW_RUNTIME_QUEUE => "Runtime startup failed",
            abi::WLAN_FW_REPLAY_TIMEOUT | abi::WLAN_FW_REPLAY_REJECTED => {
                "Calibration replay failed"
            }
            _ => self.status(),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Snapshot {
    wired: [Option<Wired>; abi::NETWORK_LIMIT],
    wired_failed: bool,
    radio: Option<Radio>,
    wireless_failed: bool,
    scan: abi::WlanScan,
    wifi: Option<u32>,
    unidentified: bool,
}

impl Snapshot {
    fn read() -> Self {
        let mut data = Self::default();
        let mut entries = [MaybeUninit::<IpAdapterInfo>::uninit(); abi::NETWORK_LIMIT];
        let mut bytes = size_of_val(&entries) as u32;
        // The provider returns a contiguous array in the caller's buffer.
        // Keep only value fields. No embedded list pointers escape the call.
        let result = unsafe { GetAdaptersInfo(entries.as_mut_ptr().cast(), &mut bytes) };
        let count = bytes as usize / size_of::<IpAdapterInfo>();
        if result == 0
            && count <= entries.len()
            && bytes as usize == count * size_of::<IpAdapterInfo>()
        {
            for (dest, entry) in data.wired.iter_mut().zip(&entries[..count]) {
                // SAFETY: exactly these records were written on success.
                let info = unsafe { entry.assume_init_ref() };
                *dest = Some(Wired {
                    index: info.index,
                    wireless: info.kind == 71,
                    address: info.ip_address_list.address,
                    gateway: info.gateway_list.address,
                });
            }
        } else {
            data.wired_failed = result != 232; // ERROR_NO_DATA
        }
        let mut full = abi::WlanInventoryV5::default();
        let result =
            unsafe { DeadosQueryWlanInventory((&raw mut full).cast(), size_of_val(&full) as u32) };
        let report = &full.v4.v3;
        if result != 0
            || report.v2.inventory.count as usize > abi::WLAN_LIMIT
            || usize::from(report.scan.count) > report.scan.entries.len()
        {
            data.wireless_failed = true;
        } else {
            data.scan = report.scan;
            data.select_radio(&report.v2, &full.progress);
            data.wifi = wifi::status();
            if data.wifi == Some(abi::WLAN_LINK_ACTIVE) {
                data.scan = Default::default();
            }
        }
        data
    }

    fn select_radio(
        &mut self,
        report: &abi::WlanInventoryV2,
        progress: &[abi::WlanProgress; abi::WLAN_LIMIT],
    ) {
        let devices = &report.inventory;
        self.unidentified = devices.count != 0 || devices.omitted != 0;
        // Show scan results only alongside their source radio.
        for (i, (card, radio)) in devices
            .devices
            .iter()
            .zip(&report.radios)
            .take(devices.count as usize)
            .enumerate()
        {
            if card.recognized == 0 || (self.scan.slot != 0 && i + 1 != usize::from(self.scan.slot))
            {
                continue;
            }
            if self.radio.is_none() || radio.nvm_version != 0 {
                self.radio = Some(Radio {
                    slot: i as u32 + 1,
                    vendor: card.vendor,
                    device: card.device,
                    has_board: radio.nvm_version != 0,
                    stop: progress[i].stop,
                    switch: radio.rf_switch,
                    firmware: radio.firmware,
                    records: radio.calibration_records,
                    channels: (radio.channels_2g, radio.channels_5g),
                });
                if radio.nvm_version != 0 {
                    break;
                }
            }
        }
    }

    fn connected(&self) -> bool {
        self.wired.iter().flatten().any(|w| w.connected())
    }

    fn radio_extra(&self) -> i32 {
        if self.wifi.is_some() {
            17 + 27
                + if self.scan.slot != 0 {
                    20 + i32::from(self.scan.count) * 18
                } else {
                    0
                }
        } else if self.radio.is_some_and(|r| r.has_board) {
            17 + if self.scan.slot != 0 {
                20 + i32::from(self.scan.count) * 18
            } else {
                0
            }
        } else {
            0
        }
    }

    fn height(&self) -> i32 {
        if wifi::editing() {
            return 220;
        }
        if wifi::page() {
            return 265;
        }
        145 + self.radio_extra() + self.wired.iter().flatten().count().max(1) as i32 * 40
    }
}

const WIDTH: i32 = 310;
const CLASS: [u16; 20] = win32::text::wide("DeadOS_NetworkPopup\0");
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Refresh,
    Details,
    Wifi,
    Network(usize),
    Remember,
    Saved,
    Back,
    Use(usize),
    Forget(usize),
    StopRetry,
    Submit,
    Cancel,
}

// The taskbar GUI thread owns the popup and the last immutable snapshot.
// Copy state before calls that may reenter the window procedure.
static mut STATE: Option<Snapshot> = None;
static mut PANEL: Handle = null_mut();
static mut OWNER: Handle = null_mut();
static mut PREVIOUS: Handle = null_mut();
static mut DETAILS: bool = false;
static mut PRESSED: Option<Action> = None;
static mut HOT: Option<Action> = None;
static mut FOCUS: Option<Action> = None;

pub fn visible() -> bool {
    unsafe { !PANEL.is_null() }
}

pub fn icon() -> Icon {
    let data = unsafe { STATE }.unwrap_or_default();
    if data
        .wired
        .iter()
        .flatten()
        .any(|w| !w.wireless && w.connected())
    {
        Icon::Ethernet
    } else if data.connected() {
        Icon::Wireless
    } else if data.radio.is_some() {
        Icon::WirelessOffline
    } else {
        Icon::EthernetOffline
    }
}

pub fn refresh() -> bool {
    let data = Snapshot::read();
    unsafe {
        if visible() && GetForegroundWindow() != PANEL {
            close();
        }
        if STATE == Some(data) {
            return false;
        }
        let old = STATE;
        STATE = Some(data);
        if visible() {
            if old.map(|s| s.height()) != Some(data.height()) {
                let (x, y) = origin(data.height());
                SetWindowPos(PANEL, null_mut(), x, y, WIDTH, data.height(), 0x14);
            }
            InvalidateRect(PANEL, null(), 0);
        }
    }
    true
}

fn origin(height: i32) -> (i32, i32) {
    unsafe {
        (
            (GetSystemMetrics(SM_CXSCREEN) - WIDTH - 2).max(0),
            (GetSystemMetrics(SM_CYSCREEN) - crate::bar_height() - height).max(0),
        )
    }
}

pub fn register(mut class: WindowClass) -> bool {
    class.procedure = Some(procedure);
    class.class_name = CLASS.as_ptr();
    unsafe { RegisterClassExW(&class) != 0 }
}

pub fn toggle(owner: Handle, keyboard: bool) {
    if visible() {
        close();
        return;
    }
    refresh();
    unsafe {
        let height = STATE.unwrap_or_default().height();
        let (x, y) = origin(height);
        let previous = GetForegroundWindow();
        let panel = CreateWindowExW(
            WS_EX_TOOLWINDOW | 8,
            CLASS.as_ptr(),
            null(),
            WS_POPUP,
            x,
            y,
            WIDTH,
            height,
            owner,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if panel.is_null() {
            return;
        }
        PANEL = panel;
        OWNER = owner;
        PREVIOUS = previous;
        DETAILS = false;
        PRESSED = None;
        HOT = None;
        FOCUS = keyboard.then_some(Action::Details);
        ShowWindow(panel, 5);
        SetForegroundWindow(panel);
        SetFocus(panel);
        // Treat the flyout like a menu. Outside clicks dismiss it and
        // capture is released in WM_DESTROY on every close path.
        SetCapture(panel);
        if GetCapture() != panel {
            close();
            return;
        }
        InvalidateRect(owner, null(), 0);
    }
}

pub fn close() {
    unsafe {
        if visible() {
            DestroyWindow(PANEL);
        }
    }
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}
fn bounds(action: Action, data: Snapshot) -> Rect {
    let height = data.height();
    let bottom = height - data.radio_extra();
    match action {
        Action::Refresh => rect(WIDTH - 34, bottom - 108, WIDTH - 11, bottom - 86),
        Action::Details => rect(5, height - 36, WIDTH - 5, height - 5),
        Action::Wifi => rect(13, height - 65, 185, height - 40),
        Action::Saved => rect(191, height - 65, WIDTH - 13, height - 40),
        Action::StopRetry => rect(15, 224, 200, 250),
        Action::Back => rect(210, 224, 295, 250),
        Action::Use(i) => {
            let y = 64 + 39 * i as i32;
            rect(145, y, 219, y + 25)
        }
        Action::Forget(i) => {
            let y = 64 + 39 * i as i32;
            rect(224, y, 295, y + 25)
        }
        Action::Remember => rect(13, 136, WIDTH - 13, 165),
        Action::Network(i) => {
            let y = bottom - 6 + 18 * i as i32;
            rect(15, y, WIDTH - 15, y + 18)
        }
        Action::Submit => rect(WIDTH - 192, 178, WIDTH - 106, 205),
        Action::Cancel => rect(WIDTH - 100, 178, WIDTH - 14, 205),
    }
}
fn hit(x: i32, y: i32, data: Snapshot) -> Option<Action> {
    wifi::actions(data).find(|&action| paint::contains(bounds(action, data), x, y))
}

fn invoke(action: Action) {
    unsafe {
        match action {
            Action::Details => DETAILS = !DETAILS,
            Action::Wifi
            | Action::Submit
            | Action::Cancel
            | Action::Network(_)
            | Action::Saved
            | Action::Use(_)
            | Action::StopRetry
            | Action::Forget(_)
            | Action::Remember
            | Action::Back => {
                let height = STATE.unwrap_or_default().height();
                wifi::invoke(action, STATE.unwrap_or_default());
                if visible() && height != STATE.unwrap_or_default().height() {
                    let height = STATE.unwrap_or_default().height();
                    let (x, y) = origin(height);
                    SetWindowPos(PANEL, null_mut(), x, y, WIDTH, height, 0x14);
                }
            }
            Action::Refresh => {
                // Timer refreshes and opening the panel are read-only.
                if STATE.is_some_and(|s| s.wifi.is_some()) {
                    if STATE.is_some_and(|s| s.wifi != Some(abi::WLAN_LINK_ACTIVE)) {
                        wifi::invoke(Action::Wifi, STATE.unwrap_or_default());
                    }
                } else if let Some(radio) = STATE.and_then(|s| s.radio)
                    && radio.firmware == abi::WLAN_FW_DEFERRED
                {
                    DeadosResumeWlan(radio.slot);
                }
                refresh();
            }
        }
        InvalidateRect(OWNER, null(), 0);
        InvalidateRect(PANEL, null(), 0);
    }
}
unsafe extern "system" fn procedure(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        let data = STATE.unwrap_or_default();
        let height = data.height();
        match message {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps = PaintStruct::new();
                let dc = BeginPaint(window, &mut ps);
                if !dc.is_null() {
                    draw(dc, data);
                }
                EndPaint(window, &ps);
                0
            }
            WM_CHAR if wifi::editing() => {
                wifi::character(wp);
                InvalidateRect(window, null(), 0);
                0
            }
            WM_KEYDOWN if wifi::page() => {
                match wp {
                    27 => invoke(Action::Back),
                    9 | 37..=40 => {
                        FOCUS = wifi::step(
                            data,
                            FOCUS,
                            matches!(wp, 37 | 38) || wp == 9 && GetKeyState(16) < 0,
                        );
                        InvalidateRect(window, null(), 0);
                    }
                    13 | 32 => invoke(FOCUS.unwrap_or(Action::Back)),
                    _ => {}
                }
                0
            }
            WM_KEYDOWN if wifi::editing() => {
                match wp {
                    27 => invoke(Action::Cancel),
                    13 => invoke(FOCUS.unwrap_or(Action::Submit)),
                    9 => {
                        FOCUS = wifi::step(data, FOCUS, GetKeyState(16) < 0);
                        InvalidateRect(window, null(), 0);
                    }
                    _ => {}
                }
                0
            }
            WM_KEYDOWN => {
                match wp {
                    27 => close(),
                    0x74 => invoke(Action::Refresh), // F5
                    9 | 37..=40 => {
                        FOCUS = wifi::step(data, FOCUS, matches!(wp, 37 | 38));
                        InvalidateRect(window, null(), 0);
                    }
                    32 if matches!(FOCUS, Some(Action::Network(_))) => {}
                    13 | 32 => invoke(FOCUS.unwrap_or(Action::Details)),
                    _ => {}
                }
                0
            }
            0x200 | 0x201 | WM_LBUTTONUP | 0x204 => {
                let (x, y) = gui::coordinates(lp);
                let action = hit(x, y, data);
                if matches!(message, 0x201 | 0x204)
                    && !paint::contains(rect(0, 0, WIDTH, height), x, y)
                {
                    close();
                    return 0;
                }
                if message == 0x200 && HOT == action {
                    return 0;
                }
                HOT = action;
                if message == 0x201 {
                    FOCUS = None;
                    PRESSED = action;
                } else if message == WM_LBUTTONUP {
                    let pressed = PRESSED;
                    PRESSED = None;
                    if let Some(action) = pressed.filter(|&value| Some(value) == action) {
                        invoke(action);
                    }
                }
                InvalidateRect(window, null(), 0);
                0
            }
            0x1f | 0x215 | 8 | WM_CLOSE | WM_DISPLAYCHANGE => {
                if PANEL == window {
                    close();
                }
                0
            }
            WM_DESTROY if PANEL == window => {
                let owner = OWNER;
                let previous = PREVIOUS;
                wifi::reset();
                PANEL = null_mut();
                OWNER = null_mut();
                PREVIOUS = null_mut();
                if GetCapture() == window {
                    ReleaseCapture();
                }
                if GetForegroundWindow() == window
                    && !previous.is_null()
                    && IsWindowVisible(previous) != 0
                {
                    SetForegroundWindow(previous);
                }
                InvalidateRect(owner, null(), 0);
                0
            }
            _ => DefWindowProcW(window, message, wp, lp),
        }
    }
}

fn label(dc: Handle, text: &str, mut area: Rect, bold: bool, color: u32, align: u32) {
    unsafe {
        let old = SelectObject(
            dc,
            if bold {
                paint::caption_font()
            } else {
                GetStockObject(17)
            },
        );
        let old_color = SetTextColor(dc, color);
        DrawTextW(
            dc,
            wide(text).as_ptr(),
            -1,
            &mut area,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | 0x8000 | align,
        );
        SetTextColor(dc, old_color);
        SelectObject(dc, old);
    }
}

fn draw(dc: Handle, data: Snapshot) {
    let h = data.height();
    unsafe {
        let details = DETAILS;
        let mode = SetBkMode(dc, 1);
        let text = GetSysColor(8);
        let dark = crate::desktop::appearance() == deados_abi::Appearance::Dark;
        let secondary = if dark { colorref(200, 200, 200) } else { colorref(83, 83, 83) };
        let link = if dark { GetSysColor(26) } else { colorref(0, 68, 155) };
        let paper = GetSysColor(5);
        let face = GetSysColor(15);
        let inner = paint::edge(dc, rect(0, 0, WIDTH, h), 20, 21);
        let inner = paint::edge(dc, inner, 22, 16);
        paint::fill(dc, inner, 15);
        let bottom = if wifi::editing() || wifi::page() {
            h - 4
        } else {
            h - 36
        };
        let body = paint::edge(dc, rect(4, 4, WIDTH - 4, bottom), 16, 20);
        paint::fill(dc, body, 5);
        if wifi::editing() || wifi::page() {
            wifi::draw(dc, data);
            SetBkMode(dc, mode);
            return;
        }
        let title = if details {
            "Network connection details"
        } else if data.connected() {
            "Current connections"
        } else if data.wired_failed {
            "Connection status unavailable"
        } else {
            "Not connected"
        };
        label(dc, title, rect(15, 9, WIDTH - 12, 31), true, text, 0);
        let mut y = 33;
        for wired in data.wired.iter().flatten() {
            let up = wired.connected();
            let icon = if wired.wireless {
                if up {
                    Icon::Wireless
                } else {
                    Icon::WirelessOffline
                }
            } else if up {
                Icon::Ethernet
            } else {
                Icon::EthernetOffline
            };
            paint::icon(dc, icon, 18, y + 8, 16, paper, true);
            let name = if wired.wireless {
                "Wi-Fi".into()
            } else if wired.index == 1 {
                "Local Area Connection".into()
            } else {
                format!("Local Area Connection {}", wired.index)
            };
            label(dc, &name, rect(44, y, 215, y + 17), false, text, 0);
            label(
                dc,
                if up { "Connected" } else { "No address" },
                rect(216, y, WIDTH - 16, y + 17),
                false,
                secondary,
                DT_RIGHT,
            );
            let line = if details && up {
                let gateway = match address(&wired.gateway) {
                    "" | "0.0.0.0" => "None",
                    ip => ip,
                };
                format!("IPv4  {}     Gateway  {}", address(&wired.address), gateway)
            } else if wired.wireless && up {
                format!("IPv4     {}", address(&wired.address))
            } else if wired.wireless {
                "Waiting for DHCP".into()
            } else if up {
                format!("Ethernet     {}", address(&wired.address))
            } else {
                "Ethernet     No IPv4 address assigned".into()
            };
            label(
                dc,
                &line,
                rect(44, y + 16, WIDTH - 11, y + 33),
                false,
                secondary,
                0,
            );
            y += 40;
        }
        if data.wired[0].is_none() {
            paint::icon(dc, Icon::EthernetOffline, 18, y + 6, 16, paper, true);
            label(
                dc,
                if data.wired_failed {
                    "Unable to read Ethernet status"
                } else {
                    "No Ethernet adapter started"
                },
                rect(44, y, WIDTH - 12, y + 28),
                false,
                secondary,
                0,
            );
        }

        let h = h - data.radio_extra();
        label(
            dc,
            "Wireless Network Connection",
            rect(15, h - 109, 207, h - 85),
            true,
            text,
            0,
        );
        paint::fill(dc, rect(210, h - 97, WIDTH - 41, h - 96), 16);
        let button = bounds(Action::Refresh, data);
        let down = PRESSED == Some(Action::Refresh) && HOT == PRESSED;
        paint::fill(dc, button, 15);
        paint::edge(
            dc,
            button,
            if down { 16 } else { 20 },
            if down { 20 } else { 16 },
        );
        let shift = i32::from(down);
        paint::icon(
            dc,
            Icon::Refresh,
            button.left + 3 + shift,
            button.top + 3 + shift,
            16,
            face,
            true,
        );
        let active = data.wifi == Some(abi::WLAN_LINK_ACTIVE);
        paint::icon(
            dc,
            if active {
                Icon::Wireless
            } else {
                Icon::WirelessOffline
            },
            18,
            h - 70,
            16,
            paper,
            true,
        );
        if let Some(radio) = data.radio {
            let name = match (radio.vendor, radio.device) {
                (0x8086, 0x4238) => "Intel Centrino Ultimate-N 6300",
                _ => "Wireless adapter",
            };
            if radio.has_board {
                let (low, high) = radio.channels;
                let bands = format!("2.4 GHz   {low} channels      5 GHz   {high} channels");
                label(
                    dc,
                    &bands,
                    rect(44, h - 46, WIDTH - 10, h - 28),
                    false,
                    secondary,
                    0,
                );
            }
            let first = if details {
                let rf = match radio.switch {
                    abi::WLAN_RF_ALLOWED => "allowed",
                    abi::WLAN_RF_BLOCKED => "blocked",
                    _ => "unknown",
                };
                format!(
                    "{:04X}:{:04X}    Radio {}    Records {}",
                    radio.vendor, radio.device, rf, radio.records
                )
            } else {
                name.into()
            };
            label(
                dc,
                &first,
                rect(44, h - 80, WIDTH - 10, h - 63),
                false,
                text,
                0,
            );
            label(
                dc,
                if let Some(status) = wifi::message(data) {
                    status
                } else if details {
                    radio.detail()
                } else {
                    radio.status()
                },
                rect(44, h - 63, WIDTH - 10, h - 45),
                false,
                secondary,
                0,
            );
        } else {
            let line = if data.wireless_failed {
                "Unable to read wireless status"
            } else if data.unidentified {
                "No recognized wireless adapter"
            } else {
                "No wireless adapter detected"
            };
            label(
                dc,
                line,
                rect(44, h - 78, WIDTH - 10, h - 46),
                false,
                secondary,
                0,
            );
        }
        if data.scan.slot != 0 {
            let count = usize::from(data.scan.count);
            let heading = if data.wifi.is_some() {
                if count == 0 {
                    "No networks found"
                } else {
                    "Choose a 2.4 GHz network"
                }
            } else if count == 0 {
                "No named networks seen at startup"
            } else if data.scan.truncated != 0 {
                "Networks at startup (first 12)"
            } else {
                "Networks at startup"
            };
            let mut y = h - 26;
            label(dc, heading, rect(15, y, WIDTH - 12, y + 18), true, text, 0);
            y += 20;
            for (i, entry) in data.scan.entries[..count].iter().enumerate() {
                if data.wifi.is_some() && HOT == Some(Action::Network(i)) {
                    paint::fill(dc, bounds(Action::Network(i), data), 15);
                }
                let Some(bytes) = entry.ssid.get(..usize::from(entry.len)) else {
                    continue;
                };
                let bands = match entry.bands {
                    1 => "2.4 GHz",
                    2 => "5 GHz",
                    3 => "2.4 / 5 GHz",
                    _ => "",
                };
                label(
                    dc,
                    &win32::text::ssid(bytes),
                    rect(22, y, WIDTH - 90, y + 18),
                    false,
                    text,
                    0,
                );
                label(
                    dc,
                    bands,
                    rect(WIDTH - 88, y, WIDTH - 15, y + 18),
                    false,
                    secondary,
                    DT_RIGHT,
                );
                y += 18;
            }
        }
        if data.wifi.is_some() {
            wifi::button(dc, data, Action::Saved, "Saved networks");
            wifi::button(
                dc,
                data,
                Action::Wifi,
                if active {
                    "Disconnect Wi-Fi"
                } else {
                    "Find Wi-Fi networks"
                },
            );
        }
        let footer = bounds(Action::Details, data);
        let hot = HOT == Some(Action::Details);
        label(
            dc,
            if details {
                "Back to network status"
            } else {
                "View connection details"
            },
            footer,
            false,
            if hot && dark { text } else if hot { colorref(0, 0, 255) } else { link },
            1,
        );
        if let Some(action) = FOCUS {
            let a = bounds(action, data);
            DrawFocusRect(dc, &rect(a.left + 2, a.top + 2, a.right - 2, a.bottom - 2));
        }
        SetBkMode(dc, mode);
    }
}
