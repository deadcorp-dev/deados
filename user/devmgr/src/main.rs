//! Classic read-only Device Manager. Device descriptions and state come
//! through CFGMGR32; the shell/application never inspects kernel internals.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::{format, string::String, vec, vec::Vec};
use core::ptr::{null, null_mut};
use win32::{
    cfgmgr32::*,
    comctl32::*,
    runtime::{string, wide},
    *,
};
const TREE: i32 = 10;
const STATUS: i32 = 11;
const STYLE: u32 = WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | 0x00030000 | WS_CLIPCHILDREN;
const CLASS: [u16; 17] = win32::text::wide("DeadOS_DeviceMgr\0");
#[derive(Clone)]
struct Device {
    instance: DevInst,
    parent: DevInst,
    id: String,
    description: String,
    class: String,
    service: String,
    hardware: String,
    status: u32,
    problem: u32,
}
struct State {
    devices: Vec<Device>,
    images: Handle,
    hidden: bool,
    by_connection: bool,
    pressed: bool,
}
static mut STATE: Option<State> = None;
fn category(class: &str) -> (&'static str, i32) {
    match class {
        "Display" => ("Display adapters", 1),
        "hdc" => ("IDE ATA/ATAPI controllers", 2),
        "Net" => ("Network adapters", 6),
        "System" => ("System devices", 3),
        "DiskDrive" => ("Disk drives", 2),
        "Volume" => ("Disk partitions", 2),
        "CDROM" => ("DVD/CD-ROM drives", 2),
        "SCSIAdapter" => ("Storage controllers", 2),
        "USB" => ("Universal Serial Bus controllers", 3),
        "MEDIA" => ("Sound, video and game controllers", 4),
        "Ports" => ("Ports (COM & LPT)", 3),
        _ => ("Other devices", 4),
    }
}
unsafe fn property(id: DevInst, prop: u32) -> String {
    unsafe {
        let mut bytes = 0;
        let mut kind = 0;
        if CM_Get_DevNode_Registry_PropertyW(id, prop, &mut kind, null_mut(), &mut bytes, 0)
            != CR_BUFFER_SMALL
            || bytes == 0
            || bytes > 4096
            || bytes % 2 != 0
        {
            return String::from("Not available");
        }
        let mut units = vec![0u16; bytes as usize / 2];
        if CM_Get_DevNode_Registry_PropertyW(
            id,
            prop,
            &mut kind,
            units.as_mut_ptr().cast(),
            &mut bytes,
            0,
        ) != 0
        {
            return String::from("Not available");
        }
        string(&units)
    }
}
fn enumerate(hidden: bool, by_connection: bool) -> Result<Vec<Device>, u32> {
    unsafe {
        let flags = if hidden {
            0
        } else {
            CM_GETIDLIST_FILTER_PRESENT
        };
        let mut length = 0;
        let code = CM_Get_Device_ID_List_SizeW(&mut length, null(), flags);
        if code != 0 {
            return Err(code);
        }
        if length == 0 || length > 32768 {
            return Err(CR_FAILURE);
        }
        let mut list = vec![0u16; length as usize];
        let code = CM_Get_Device_ID_ListW(null(), list.as_mut_ptr(), length, flags);
        if code != 0 {
            return Err(code);
        }
        let mut devices = Vec::new();
        let mut pos = 0;
        while pos < list.len() && list[pos] != 0 {
            let Some(len) = list[pos..].iter().position(|&u| u == 0) else {
                return Err(CR_FAILURE);
            };
            let mut instance = 0;
            let code = CM_Locate_DevNodeW(&mut instance, list[pos..].as_ptr(), u32::from(hidden));
            if code != 0 {
                return Err(code);
            }
            let (mut status, mut problem) = (0, 0);
            let code = CM_Get_DevNode_Status(&mut status, &mut problem, instance, 0);
            if code != 0 {
                return Err(code);
            }
            let mut parent = 0;
            if by_connection {
                let code = CM_Get_Parent(&mut parent, instance, 0);
                if code != CR_SUCCESS {
                    return Err(code);
                }
            }
            devices.push(Device {
                instance,
                parent,
                id: string(&list[pos..pos + len]),
                description: property(instance, CM_DRP_DEVICEDESC),
                class: property(instance, CM_DRP_CLASS),
                service: property(instance, CM_DRP_SERVICE),
                hardware: property(instance, CM_DRP_HARDWAREID),
                status,
                problem,
            });
            pos += len + 1;
        }
        devices.sort_by(|a, b| {
            category(&a.class)
                .0
                .cmp(category(&b.class).0)
                .then(a.description.cmp(&b.description))
        });
        Ok(devices)
    }
}
unsafe fn status(window: Handle, pane: usize, value: &str) {
    unsafe {
        SendMessageW(
            GetDlgItem(window, STATUS),
            SB_SETTEXTW,
            pane,
            wide(value).as_ptr() as isize,
        );
    }
}
unsafe fn insert(
    tree: Handle,
    parent: Handle,
    label: &str,
    image: i32,
    parameter: isize,
) -> Handle {
    unsafe {
        let mut text = wide(label);
        let mut node: TreeInsert = core::mem::zeroed();
        node.parent = parent;
        node.after = TVI_LAST as Handle;
        node.item.mask = TVIF_TEXT | TVIF_IMAGE | TVIF_SELECTEDIMAGE | TVIF_PARAM;
        node.item.text = text.as_mut_ptr();
        node.item.image = image;
        node.item.selected_image = image;
        node.item.parameter = parameter;
        SendMessageW(tree, TVM_INSERTITEMW, 0, (&raw const node) as isize) as Handle
    }
}
unsafe fn insert_device(tree: Handle, parent: Handle, index: usize, d: &Device) -> Handle {
    let label = if d.problem == 28 {
        format!(
            "{} [{}] (Code 28)",
            d.description,
            d.hardware.strip_prefix("PCI\\").unwrap_or(&d.hardware)
        )
    } else if d.problem != 0 {
        format!("{} (Code {})", d.description, d.problem)
    } else {
        d.description.clone()
    };
    unsafe {
        insert(
            tree,
            parent,
            &label,
            category(&d.class).1,
            (index + 1) as isize,
        )
    }
}

unsafe fn refresh(window: Handle) -> bool {
    unsafe {
        let Some(s) = (&mut *(&raw mut STATE)).as_mut() else {
            return false;
        };
        let by_connection = s.by_connection;
        let mut root_id = 0;
        if by_connection && CM_Locate_DevNodeW(&mut root_id, null(), 0) != CR_SUCCESS {
            return false;
        }
        let devices = match enumerate(s.hidden, by_connection) {
            Ok(d) => d,
            Err(code) => {
                status(
                    window,
                    1,
                    &format!("Device query failed (CONFIGRET {code:#x})"),
                );
                return false;
            }
        };
        s.devices.clear();
        let tree = GetDlgItem(window, TREE);
        SendMessageW(tree, TVM_DELETEITEM, 0, TVI_ROOT);
        let root = insert(tree, TVI_ROOT as Handle, "DeadOS", 0, 0);
        if root.is_null() {
            return false;
        }
        if by_connection {
            // Insert parents before their children regardless of discovery
            // order. Keep the work list off the stack for deep bridge chains.
            let mut pending = vec![(root, root_id)];
            let mut inserted = 0;
            while let Some((item, id)) = pending.pop() {
                let mut expand = false;
                for (i, d) in devices.iter().enumerate().filter(|(_, d)| d.parent == id) {
                    let child = insert_device(tree, item, i, d);
                    if child.is_null() || inserted == devices.len() {
                        return false;
                    }
                    inserted += 1;
                    pending.push((child, d.instance));
                    expand = true;
                }
                if expand {
                    SendMessageW(tree, TVM_EXPAND, TVE_EXPAND, item as isize);
                }
            }
            if inserted != devices.len() {
                return false;
            }
        } else {
            let mut last = "";
            let mut group = null_mut();
            for (i, d) in devices.iter().enumerate() {
                let (title, image) = category(&d.class);
                if title != last {
                    group = insert(tree, root, title, image, 0);
                    if group.is_null() {
                        return false;
                    }
                    last = title;
                }
                if insert_device(tree, group, i, d).is_null() {
                    return false;
                }
                SendMessageW(tree, TVM_EXPAND, TVE_EXPAND, group as isize);
            }
        }
        SendMessageW(tree, TVM_EXPAND, TVE_EXPAND, root as isize);
        // Selection sends notifications synchronously. End the state borrow
        // before entering the tree's callback.
        let count = devices.len();
        let Some(s) = (&mut *(&raw mut STATE)).as_mut() else {
            return false;
        };
        s.devices = devices;
        SendMessageW(tree, TVM_SELECTITEM, TVGN_CARET, root as isize);
        status(window, 0, &format!("{count} devices"));
        status(window, 1, "");
        true
    }
}
unsafe fn selected(window: Handle) -> Option<usize> {
    unsafe {
        let tree = GetDlgItem(window, TREE);
        let item = SendMessageW(tree, TVM_GETNEXTITEM, TVGN_CARET, 0) as Handle;
        if item.is_null() {
            return None;
        }
        let mut info: TreeItem = core::mem::zeroed();
        info.item = item;
        info.mask = TVIF_PARAM;
        if SendMessageW(tree, TVM_GETITEMW, 0, (&raw mut info) as isize) == 0 {
            return None;
        }
        (info.parameter > 0).then_some(info.parameter.saturating_sub(1) as usize)
    }
}
fn status_text(d: &Device) -> String {
    if d.status & DN_STARTED != 0 && d.problem == 0 {
        if d.class == "Volume" && d.service == "partmgr" {
            String::from("Read-only partition. Mounted volumes show their drive letter.")
        } else {
            String::from("This device is working properly.")
        }
    } else if d.problem == 28 {
        String::from("No compatible driver is installed for this device. (Code 28)")
    } else if d.problem != 0 {
        format!("This device is not started. (Code {})", d.problem)
    } else {
        String::from("Device is not started.")
    }
}
unsafe extern "system" fn properties_dialog(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                let d = &*(lp as *const Device);
                for (id, text) in [
                    (100, d.description.clone()),
                    (101, format!("Device type: {}", category(&d.class).0)),
                    (102, format!("Service: {}", d.service)),
                    (104, status_text(d)),
                    (105, format!("Device ID: {}", d.id)),
                ] {
                    SetWindowTextW(GetDlgItem(w, id), wide(&text).as_ptr());
                }
                1
            }
            WM_COMMAND if wp as u16 == 1 || wp as u16 == 2 => {
                EndDialog(w, 0);
                1
            }
            _ => 0,
        }
    }
}
unsafe fn properties(window: Handle) {
    unsafe {
        let Some(i) = selected(window) else { return };
        let Some(s) = (&*(&raw const STATE)).as_ref() else {
            return;
        };
        if let Some(d) = s.devices.get(i) {
            // Copy the selected snapshot for the nested dialog lifetime.
            let d = d.clone();
            DialogBoxParamW(
                GetModuleHandleW(null()),
                200usize as *const u16,
                window,
                Some(properties_dialog),
                (&raw const d) as isize,
            );
        }
    }
}
unsafe fn layout(w: Handle) {
    unsafe {
        let mut r = Rect::default();
        GetClientRect(w, &mut r);
        if r.right > 12 && r.bottom > 54 {
            MoveWindow(GetDlgItem(w, TREE), 3, 27, r.right - 6, r.bottom - 51, 1);
        }
        SendMessageW(GetDlgItem(w, STATUS), WM_SIZE, 0, 0);
        InvalidateRect(w, null(), 0);
    }
}
unsafe extern "system" fn procedure(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_CREATE => {
                let inst = GetModuleHandleW(null());
                let tree = CreateWindowExW(
                    0x200,
                    wide("SysTreeView32").as_ptr(),
                    null(),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | 0x27,
                    3,
                    27,
                    100,
                    100,
                    w,
                    TREE as usize as Handle,
                    inst,
                    null(),
                );
                let bar = CreateWindowExW(
                    0,
                    wide("msctls_statusbar32").as_ptr(),
                    null(),
                    WS_CHILD | WS_VISIBLE | SBARS_SIZEGRIP,
                    0,
                    0,
                    100,
                    21,
                    w,
                    STATUS as usize as Handle,
                    inst,
                    null(),
                );
                if tree.is_null() || bar.is_null() {
                    return -1;
                }
                for child in [tree, bar] {
                    SendMessageW(child, WM_SETFONT, GetStockObject(17) as usize, 0);
                }
                let images =
                    ImageList_LoadImageW(inst, 101usize as *const u16, 16, 0, 0xff00ff, 0, 0);
                if images.is_null() {
                    return -1;
                }
                STATE = Some(State {
                    devices: Vec::new(),
                    images,
                    hidden: false,
                    by_connection: false,
                    pressed: false,
                });
                SendMessageW(tree, TVM_SETIMAGELIST, 0, images as isize);
                let edges = [110i32, -1];
                if SendMessageW(bar, SB_SETPARTS, 2, edges.as_ptr() as isize) == 0 || !refresh(w) {
                    return -1;
                }
                layout(w);
                SetFocus(tree);
                0
            }
            WM_SIZE if wp != 1 => {
                layout(w);
                0
            }
            WM_GETMINMAXINFO if lp != 0 => {
                (*(lp as *mut MinMaxInfo)).minimum_track_size = Point { x: 340, y: 230 };
                0
            }
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps = PaintStruct::new();
                let dc = BeginPaint(w, &mut ps);
                if !dc.is_null() {
                    let mut r = Rect::default();
                    GetClientRect(w, &mut r);
                    FillRect(dc, &r, GetSysColorBrush(15));
                    if let Some(s) = (&*(&raw const STATE)).as_ref() {
                        let button = Rect {
                            left: 3,
                            top: 2,
                            right: 25,
                            bottom: 24,
                        };
                        if s.pressed {
                            FillRect(dc, &Rect { right: 4, ..button }, GetSysColorBrush(16));
                            FillRect(
                                dc,
                                &Rect {
                                    bottom: 3,
                                    ..button
                                },
                                GetSysColorBrush(16),
                            );
                        }
                        ImageList_Draw(s.images, 5, dc, 6, 5, 1);
                    }
                    EndPaint(w, &ps);
                }
                0
            }
            0x201 | 0x202 => {
                let (x, y) = win32::gui::coordinates(lp);
                let inside = (3..25).contains(&x) && (2..24).contains(&y);
                if let Some(s) = (&mut *(&raw mut STATE)).as_mut() {
                    let click = msg == 0x202 && s.pressed && inside;
                    s.pressed = msg == 0x201 && inside;
                    InvalidateRect(w, null(), 0);
                    if click {
                        refresh(w);
                    }
                }
                0
            }
            0x4e if lp != 0 => {
                let n = &*(lp as *const NotifyHeader);
                match n.code {
                    TVN_SELCHANGEDW => {
                        let i = selected(w);
                        let text = i
                            .and_then(|i| (&*(&raw const STATE)).as_ref()?.devices.get(i))
                            .map_or(String::new(), status_text);
                        status(w, 1, &text);
                    }
                    c if c == (-3i32) as u32 || c == (-4i32) as u32 => properties(w),
                    _ => {}
                }
                0
            }
            WM_COMMAND => {
                match wp as u16 {
                    1001 => {
                        DestroyWindow(w);
                    }
                    1002 => {
                        refresh(w);
                    }
                    1004 => properties(w),
                    1010 | 1011 => {
                        let connection = wp as u16 == 1011;
                        if let Some(s) = (&mut *(&raw mut STATE)).as_mut() {
                            s.by_connection = connection;
                        }
                        CheckMenuItem(GetMenu(w), 1010, if connection { 0 } else { 8 });
                        CheckMenuItem(GetMenu(w), 1011, if connection { 8 } else { 0 });
                        refresh(w);
                    }
                    1014 => {
                        if let Some(s) = (&mut *(&raw mut STATE)).as_mut() {
                            s.hidden = !s.hidden;
                            CheckMenuItem(GetMenu(w), 1014, if s.hidden { 8 } else { 0 });
                        }
                        refresh(w);
                    }
                    1020 => {
                        MessageBoxW(w,wide("DeadOS Device Manager\r\nRead-only view of the current Plug and Play inventory.").as_ptr(),wide("Device Manager").as_ptr(),0x40);
                    }
                    _ => {}
                }
                0
            }
            WM_DESTROY => {
                gui::release_caption_icon(w);
                if let Some(s) = (&mut *(&raw mut STATE)).take() {
                    ImageList_Destroy(s.images);
                }
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(w, msg, wp, lp),
        }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        if InitCommonControlsEx(&InitCommonControls {
            size: 8,
            classes: ICC_TREEVIEW_CLASSES | ICC_BAR_CLASSES,
        }) == 0
        {
            ExitProcess(1)
        }
        let instance = GetModuleHandleW(null());
        let class = WindowClass {
            size: size_of::<WindowClass>() as u32,
            style: 8,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: null_mut(),
            cursor: null_mut(),
            background: GetSysColorBrush(15),
            menu_name: null(),
            class_name: CLASS.as_ptr(),
            small_icon: null_mut(),
        };
        if RegisterClassExW(&class) == 0 {
            ExitProcess(1)
        }
        let menu = LoadMenuW(instance, 100usize as *const u16);
        if menu.is_null() {
            ExitProcess(1)
        }
        let w = CreateWindowExW(
            0,
            CLASS.as_ptr(),
            wide("DeadOS Device Manager").as_ptr(),
            STYLE,
            (GetSystemMetrics(0) - 550).max(0) / 2,
            (GetSystemMetrics(1) - 28 - 500).max(0) / 2,
            550,
            500,
            null_mut(),
            menu,
            instance,
            null(),
        );
        if w.is_null() {
            DestroyMenu(menu);
            ExitProcess(2)
        }
        gui::program_icon(w, &program::DEVICES);
        ShowWindow(w, 5);
        SetFocus(GetDlgItem(w, TREE));
        win32::gui::run_loop(w, |_| false, false)
    }
}
