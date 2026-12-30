//! Shared classic, text-only single-row tab control.
use crate::*;
use alloc::vec::Vec;
use core::ptr;
use deados_bindings::comctl32::{
    InitCommonControls, NotifyHeader, TCN_SELCHANGE, TCN_SELCHANGING, TabItem,
};
static CLASS: [u16; 16] = wide("SysTabControl32\0");
struct Tabs {
    items: Vec<Vec<u16>>,
    selected: Option<usize>,
}
unsafe fn state(window: Handle) -> *mut Tabs {
    unsafe { GetWindowLongPtrW(window, 0) as *mut Tabs }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitCommonControlsEx(controls: *const InitCommonControls) -> i32 {
    if controls.is_null() || unsafe { (*controls).size } != 8 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let classes = unsafe { (*controls).classes };
    // ICC_STANDARD_CLASSES selects the built-in USER32 classes. It can
    // be combined with any of the dynamically registered controls.
    if classes == 0 || classes & !0xc4ff != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    if classes & 8 != 0 && !unsafe { register() } {
        return 0;
    }
    if classes & 1 != 0 && !unsafe { crate::listview::register() } {
        return 0;
    }
    if classes & 4 != 0 && !unsafe { crate::statusbar::register() } {
        return 0;
    }
    if classes & 2 != 0 && !unsafe { crate::treeview::register() } {
        return 0;
    }
    i32::from(unsafe { crate::classic::register(classes) })
}
unsafe fn register() -> bool {
    for index in 0..crate::CLASS_CAPACITY {
        let class = unsafe { (&raw const CLASSES).cast::<Class>().add(index).read() };
        if class.procedure.is_some() && unsafe { equal(class.name.as_ptr(), CLASS.as_ptr()) } {
            return true;
        }
    }
    (unsafe {
        RegisterClassExW(&WindowClass {
            size: core::mem::size_of::<WindowClass>() as u32,
            style: 8,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 8,
            instance: GetModuleHandleW(ptr::null()),
            icon: 0,
            cursor: 0,
            background: GetSysColorBrush(15),
            menu_name: ptr::null(),
            class_name: CLASS.as_ptr(),
            small_icon: 0,
        })
    } != 0)
}
unsafe fn geometry(dc: Handle, tabs: &Tabs, height: i32) -> Vec<Rect> {
    let mut x = 2;
    tabs.items
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let mut size = Size::default();
            unsafe {
                GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size);
            }
            let w = size.width.max(16) + 12;
            let r = Rect {
                left: x,
                top: if tabs.selected == Some(i) { 0 } else { 2 },
                right: x + w,
                bottom: height,
            };
            x += w - 1;
            r
        })
        .collect()
}
unsafe fn draw(window: Handle, tabs: &Tabs) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(window, &mut ps);
        if dc == 0 {
            return;
        }
        let mut client = Rect::default();
        GetClientRect(window, &mut client);
        FillRect(dc, &client, GetSysColorBrush(15));
        let font = window_record(window).map_or(0, |r| r.font);
        let old = if font != 0 { SelectObject(dc, font) } else { 0 };
        let rects = geometry(dc, tabs, client.bottom);
        SetTextColor(dc, GetSysColor(18));
        let modern = geometry::modern();
        SetBkMode(dc, 1);
        FillRect(
            dc,
            &Rect {
                top: client.bottom - 1,
                ..client
            },
            GetSysColorBrush(20),
        );
        // Paint the selected tab last so its open bottom meets the page.
        for selected in [false, true] {
            for (i, r) in rects.iter().enumerate() {
                if (tabs.selected == Some(i)) != selected {
                    continue;
                }
                // Only the selected tab joins the page; inactive tabs stop
                // just above the top edge of the page frame.
                let r = &Rect {
                    bottom: r.bottom - i32::from(!selected),
                    ..*r
                };
                let face = if !modern { 15 } else if selected { 30 } else { 12 };
                FillRect(dc, r, GetSysColorBrush(face));
                FillRect(
                    dc,
                    &Rect {
                        left: r.left + 1,
                        right: r.right - 1,
                        bottom: r.top + 1,
                        ..*r
                    },
                    GetSysColorBrush(20),
                );
                FillRect(
                    dc,
                    &Rect {
                        right: r.left + 1,
                        top: r.top + 1,
                        ..*r
                    },
                    GetSysColorBrush(20),
                );
                FillRect(
                    dc,
                    &Rect {
                        left: r.right - 1,
                        top: r.top + 1,
                        ..*r
                    },
                    GetSysColorBrush(16),
                );
                let mut label = Rect {
                    left: r.left + 4,
                    right: r.right - 3,
                    bottom: r.bottom - 1,
                    ..*r
                };
                DrawTextW(
                    dc,
                    tabs.items[i].as_ptr(),
                    tabs.items[i].len() as i32,
                    &mut label,
                    0x20 | 4 | 1 | 0x800,
                );
                if selected && GetFocus() == window {
                    native(abi::FOCUS_RECT, dc as u64, (&raw const label) as u64, 0);
                }
            }
        }
        if old != 0 {
            SelectObject(dc, old);
        }
        EndPaint(window, &ps);
    }
}
unsafe fn choose(window: Handle, index: usize) {
    unsafe {
        let current = state(window);
        if current.is_null()
            || index >= (*current).items.len()
            || (*current).selected == Some(index)
        {
            return;
        }
        let Some(record) = window_record(window) else {
            return;
        };
        let mut notify = NotifyHeader {
            window: window as deados_bindings::Handle,
            id: record.control_id,
            code: TCN_SELCHANGING,
        };
        if SendMessageW(
            record.parent,
            0x4e,
            record.control_id,
            (&raw const notify) as isize,
        ) != 0
        {
            return;
        }
        let current = state(window);
        if current.is_null() || index >= (*current).items.len() {
            return;
        }
        (*current).selected = Some(index);
        InvalidateRect(window, ptr::null(), 0);
        notify.code = TCN_SELCHANGE;
        SendMessageW(
            record.parent,
            0x4e,
            record.control_id,
            (&raw const notify) as isize,
        );
    }
}
unsafe extern "system" fn procedure(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if message == 0x81 {
            let data = HeapAlloc(GetProcessHeap(), 0, core::mem::size_of::<Tabs>()).cast::<Tabs>();
            if data.is_null() {
                return 0;
            }
            data.write(Tabs {
                items: Vec::new(),
                selected: None,
            });
            SetWindowLongPtrW(window, 0, data as isize);
            return 1;
        }
        if let Some(result) = controls::control_font(window, message, wp, lp) {
            return result;
        }
        let data = state(window);
        if data.is_null() {
            return DefWindowProcW(window, message, wp, lp);
        }
        match message {
            0x82 => {
                ptr::drop_in_place(data);
                HeapFree(GetProcessHeap(), 0, data.cast());
                SetWindowLongPtrW(window, 0, 0);
                0
            }
            0x87 => 1,
            0x14 => 1,
            0x0f => {
                draw(window, &*data);
                0
            }
            7 | 8 | 5 => {
                InvalidateRect(window, ptr::null(), 0);
                0
            }
            0x133e => {
                if lp == 0 {
                    return -1;
                }
                let item = &*(lp as *const TabItem);
                if item.mask != 1 || (*data).items.len() >= 32 {
                    SetLastError(50);
                    return -1;
                }
                let Ok(text) = edit::capture(item.text) else {
                    return -1;
                };
                if (*data).items.try_reserve(1).is_err() {
                    SetLastError(8);
                    return -1;
                }
                let index = wp.min((*data).items.len());
                (*data).items.insert(index, text);
                (*data).selected = Some(
                    (*data)
                        .selected
                        .map_or(0, |old| if old >= index { old + 1 } else { old }),
                );
                InvalidateRect(window, ptr::null(), 0);
                index as isize
            }
            0x1304 => (*data).items.len() as isize,
            0x130b => (*data).selected.map_or(-1, |v| v as isize),
            0x130c => {
                let old = (*data).selected.map_or(-1, |v| v as isize);
                if wp >= (*data).items.len() {
                    return -1;
                }
                (*data).selected = Some(wp);
                InvalidateRect(window, ptr::null(), 0);
                old
            }
            0x1309 => {
                (*data).items.clear();
                (*data).selected = None;
                InvalidateRect(window, ptr::null(), 0);
                1
            }
            0x201 => {
                let x = i32::from(lp as i16);
                let y = i32::from((lp >> 16) as i16);
                let mut client = Rect::default();
                GetClientRect(window, &mut client);
                let target = {
                    let Some(dc) = controls::FontDc::new(window) else {
                        return 0;
                    };
                    geometry(dc.handle, &*data, client.bottom)
                        .iter()
                        .position(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
                };
                if let Some(target) = target {
                    SetFocus(window);
                    choose(window, target);
                }
                0
            }
            0x100 => {
                let count = (*data).items.len();
                if count == 0 {
                    return 0;
                }
                let old = (*data).selected.unwrap_or(0);
                let target = match wp {
                    37 => old.saturating_sub(1),
                    39 => (old + 1).min(count - 1),
                    36 => 0,
                    35 => count - 1,
                    _ => return 0,
                };
                choose(window, target);
                0
            }
            _ => DefWindowProcW(window, message, wp, lp),
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitCommonControls() {
    unsafe {
        InitCommonControlsEx(&InitCommonControls {
            size: 8,
            classes: 0xff,
        });
    }
}
