//! Shared classic tree view with hierarchical items, collapse/expand,
//! selection, keyboard navigation, optional image list and vertical scroll.
use crate::*;
use alloc::vec::Vec;
use core::ptr;
use deados_bindings::comctl32::*;

static CLASS: [u16; 14] = wide("SysTreeView32\0");
const ROW: i32 = 16;
const INDENT: i32 = 19;
const SCROLL: i32 = 16;
struct Node {
    id: usize,
    parent: usize,
    text: Vec<u16>,
    parameter: isize,
    image: i32,
    selected_image: i32,
    children_hint: bool,
    expanded: bool,
    expanded_once: bool,
}
struct Tree {
    nodes: Vec<Node>,
    next: usize,
    selected: usize,
    images: Handle,
    top: usize,
    drag: Option<(i32, usize)>,
}
impl Tree {
    fn get(&self, id: usize) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    fn get_mut(&mut self, id: usize) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }
    fn child(&self, parent: usize) -> usize {
        self.nodes
            .iter()
            .find(|n| n.parent == parent)
            .map_or(0, |n| n.id)
    }
    fn expandable(&self, id: usize) -> bool {
        self.get(id)
            .is_some_and(|n| n.children_hint || self.child(id) != 0)
    }
    fn next(&self, id: usize) -> usize {
        let Some(index) = self.nodes.iter().position(|n| n.id == id) else {
            return 0;
        };
        self.nodes[index + 1..]
            .iter()
            .find(|n| n.parent == self.nodes[index].parent)
            .map_or(0, |n| n.id)
    }
    fn previous(&self, id: usize) -> usize {
        let Some(index) = self.nodes.iter().position(|n| n.id == id) else {
            return 0;
        };
        self.nodes[..index]
            .iter()
            .rev()
            .find(|n| n.parent == self.nodes[index].parent)
            .map_or(0, |n| n.id)
    }
    fn visible(&self) -> Vec<(usize, i32)> {
        fn walk(t: &Tree, parent: usize, depth: i32, out: &mut Vec<(usize, i32)>) {
            for n in t.nodes.iter().filter(|n| n.parent == parent) {
                out.push((n.id, depth));
                if n.expanded {
                    walk(t, n.id, depth + 1, out);
                }
            }
        }
        let mut rows = Vec::with_capacity(self.nodes.len());
        walk(self, 0, 0, &mut rows);
        rows
    }
    fn descend(&self, mut id: usize, ancestor: usize) -> bool {
        while let Some(n) = self.get(id) {
            if id == ancestor {
                return true;
            }
            id = n.parent;
        }
        false
    }
    fn reveal(&mut self, id: usize, rows: usize) {
        let mut parent = self.get(id).map_or(0, |n| n.parent);
        while let Some(n) = self.get_mut(parent) {
            n.expanded = true;
            parent = n.parent;
        }
        let visible = self.visible();
        if let Some(index) = visible.iter().position(|n| n.0 == id) {
            if index < self.top {
                self.top = index;
            }
            if index >= self.top + rows {
                self.top = index + 1 - rows;
            }
        }
        self.top = self.top.min(visible.len().saturating_sub(rows));
    }
}
unsafe fn state(window: Handle) -> *mut Tree {
    unsafe { GetWindowLongPtrW(window, 0) as *mut Tree }
}
pub(crate) unsafe fn register() -> bool {
    for index in 0..crate::CLASS_CAPACITY {
        let c = unsafe { (&raw const CLASSES).cast::<Class>().add(index).read() };
        if c.procedure.is_some() && unsafe { equal(c.name.as_ptr(), CLASS.as_ptr()) } {
            return true;
        }
    }
    unsafe {
        RegisterClassExW(&WindowClass {
            size: size_of::<WindowClass>() as u32,
            style: 8,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 8,
            instance: GetModuleHandleW(ptr::null()),
            icon: 0,
            cursor: 0,
            background: GetSysColorBrush(5),
            menu_name: ptr::null(),
            class_name: CLASS.as_ptr(),
            small_icon: 0,
        }) != 0
    }
}
unsafe fn client(window: Handle) -> Rect {
    let mut r = Rect::default();
    unsafe { GetClientRect(window, &mut r) };
    r
}
fn rows(r: Rect) -> usize {
    (r.bottom / ROW).max(1) as usize
}
unsafe fn fill(dc: Handle, r: Rect, color: i32) {
    unsafe {
        FillRect(dc, &r, GetSysColorBrush(color));
    }
}
unsafe fn dotline(dc: Handle, x: i32, y: i32, end: i32, vertical: bool) {
    for p in (y..end).step_by(2) {
        let (xx, yy) = if vertical { (x, p) } else { (p, x) };
        unsafe {
            fill(
                dc,
                Rect {
                    left: xx,
                    top: yy,
                    right: xx + 1,
                    bottom: yy + 1,
                },
                16,
            )
        };
    }
}
fn branch(depth: i32, style: u32) -> i32 {
    8 + INDENT * (depth + i32::from(style & 4 != 0)) - if style & 4 != 0 { INDENT } else { 0 }
}
unsafe fn paint(window: Handle, tree: &Tree, style: u32) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(window, &mut ps);
        if dc == 0 {
            return;
        }
        let r = client(window);
        fill(dc, r, 5);
        let font = window_record(window).map_or(0, |r| r.font);
        let old = SelectObject(dc, if font == 0 { GetStockObject(17) } else { font });
        SetBkMode(dc, 1);
        let list = tree.visible();
        let visible = rows(r);
        let scroll = list.len() > visible;
        let right = r.right - if scroll { SCROLL } else { 0 };
        let images = imagelist::ImageList_GetImageCount(tree.images) > 0;
        for (at, &(id, depth)) in list.iter().skip(tree.top).take(visible + 1).enumerate() {
            let Some(n) = tree.get(id) else { continue };
            let y = at as i32 * ROW;
            if y >= r.bottom {
                break;
            }
            let b = branch(depth, style);
            let middle = y + ROW / 2;
            if style & 2 != 0 {
                let mut parent = n.parent;
                let mut level = depth - 1;
                while let Some(p) = tree.get(parent) {
                    if tree.next(parent) != 0 {
                        dotline(dc, branch(level, style), y, y + ROW, true)
                    }
                    level -= 1;
                    parent = p.parent;
                }
                if depth != 0 || style & 4 != 0 {
                    dotline(
                        dc,
                        b,
                        y,
                        if tree.next(id) != 0 {
                            y + ROW
                        } else {
                            middle + 1
                        },
                        true,
                    );
                    dotline(dc, middle, b, b + 10, false);
                }
            }
            if style & 1 != 0 && tree.expandable(id) {
                let boxr = Rect {
                    left: b - 4,
                    top: middle - 4,
                    right: b + 5,
                    bottom: middle + 5,
                };
                fill(dc, boxr, 16);
                fill(
                    dc,
                    Rect {
                        left: b - 3,
                        top: middle - 3,
                        right: b + 4,
                        bottom: middle + 4,
                    },
                    5,
                );
                fill(
                    dc,
                    Rect {
                        left: b - 2,
                        top: middle,
                        right: b + 3,
                        bottom: middle + 1,
                    },
                    8,
                );
                if !n.expanded {
                    fill(
                        dc,
                        Rect {
                            left: b,
                            top: middle - 2,
                            right: b + 1,
                            bottom: middle + 3,
                        },
                        8,
                    )
                }
            }
            let mut left = b + 10;
            if images {
                imagelist::draw(
                    tree.images,
                    if tree.selected == id {
                        n.selected_image
                    } else {
                        n.image
                    },
                    dc,
                    left,
                    y,
                    Some(5),
                );
                left += 18;
            }
            let mut extent = Size::default();
            GetTextExtentPoint32W(dc, n.text.as_ptr(), n.text.len() as i32, &mut extent);
            let selected = tree.selected == id;
            let focused = GetFocus() == window;
            let highlight = selected && (focused || style & 0x20 != 0);
            let mut label = Rect {
                left,
                top: y,
                right: (left + extent.width + 4).min(right),
                bottom: (y + ROW).min(r.bottom),
            };
            if label.right > label.left {
                if highlight {
                    fill(dc, label, if focused { 13 } else { 15 });
                }
                SetTextColor(dc, GetSysColor(if highlight && focused { 14 } else { 8 }));
                let focus_rect = label;
                label.left += 2;
                label.right -= 1;
                DrawTextW(
                    dc,
                    n.text.as_ptr(),
                    n.text.len() as i32,
                    &mut label,
                    0x824 | 0x8000,
                );
                if selected && focused {
                    native(
                        abi::FOCUS_RECT,
                        dc as u64,
                        (&raw const focus_rect) as u64,
                        0,
                    );
                }
            }
        }
        if scroll {
            listview::scrollbar(
                dc,
                Rect {
                    left: right,
                    top: 0,
                    ..r
                },
                true,
                list.len() as i32,
                visible as i32,
                tree.top as i32,
            );
        }
        if old != 0 {
            SelectObject(dc, old);
        }
        EndPaint(window, &ps);
    }
}
fn item(tree: &Tree, id: usize) -> TreeItem {
    let mut item: TreeItem = unsafe { core::mem::zeroed() };
    if let Some(n) = tree.get(id) {
        item.mask = TVIF_HANDLE | TVIF_PARAM | TVIF_STATE;
        item.item = id as deados_bindings::Handle;
        item.parameter = n.parameter;
        item.state = (if n.expanded { TVIS_EXPANDED } else { 0 })
            | (if n.expanded_once {
                TVIS_EXPANDEDONCE
            } else {
                0
            })
            | (if tree.selected == id {
                TVIS_SELECTED
            } else {
                0
            });
    }
    item
}
unsafe fn choose(window: Handle, id: usize, action: u32) -> bool {
    unsafe {
        let p = state(window);
        if p.is_null() {
            return false;
        }
        if id != 0 && (*p).get(id).is_none() {
            return false;
        }
        if (*p).selected == id {
            return true;
        }
        let Some(r) = window_record(window) else {
            return false;
        };
        let mut note = TreeNotification {
            header: NotifyHeader {
                window: window as deados_bindings::Handle,
                id: r.control_id,
                code: if ansi_window(r.parent) { TVN_SELCHANGINGA } else { TVN_SELCHANGINGW },
            },
            action,
            old: item(&*p, (*p).selected),
            new: item(&*p, id),
            point: deados_bindings::Point::default(),
        };
        if SendMessageW(r.parent, 0x4e, r.control_id, (&raw const note) as isize) != 0 {
            return false;
        }
        let p = state(window);
        if p.is_null() || id != 0 && (*p).get(id).is_none() {
            return false;
        }
        (*p).selected = id;
        (*p).reveal(id, rows(client(window)));
        note.new = item(&*p, id);
        note.header.code = if ansi_window(r.parent) { TVN_SELCHANGEDA } else { TVN_SELCHANGEDW };
        InvalidateRect(window, ptr::null(), 0);
        SendMessageW(r.parent, 0x4e, r.control_id, (&raw const note) as isize);
        true
    }
}
unsafe fn notify(window: Handle, code: u32) {
    if let Some(r) = unsafe { window_record(window) } {
        let note = NotifyHeader {
            window: window as deados_bindings::Handle,
            id: r.control_id,
            code,
        };
        unsafe {
            SendMessageW(r.parent, 0x4e, r.control_id, (&raw const note) as isize);
        }
    }
}
unsafe fn expand(window: Handle, id: usize, action: usize, interactive: bool) -> bool {
    unsafe {
        let p = state(window);
        if p.is_null() || !(*p).expandable(id) {
            return false;
        }
        let n = (*p).get(id).unwrap();
        let opening = match action {
            TVE_COLLAPSE => false,
            TVE_EXPAND => true,
            TVE_TOGGLE => !n.expanded,
            _ => return false,
        };
        if opening == n.expanded {
            return opening;
        }
        let notify = interactive || !n.expanded_once;
        let Some(r) = window_record(window) else {
            return false;
        };
        let mut note = TreeNotification {
            header: NotifyHeader {
                window: window as deados_bindings::Handle,
                id: r.control_id,
                code: if ansi_window(r.parent) { TVN_ITEMEXPANDINGA } else { TVN_ITEMEXPANDINGW },
            },
            action: if opening { TVE_EXPAND } else { TVE_COLLAPSE } as u32,
            old: item(&*p, 0),
            new: item(&*p, id),
            point: deados_bindings::Point::default(),
        };
        if notify && SendMessageW(r.parent, 0x4e, r.control_id, (&raw const note) as isize) != 0 {
            return false;
        }
        // The owner can supply children here, remove the node, or destroy
        // the control. Never keep a node reference across a notification.
        let p = state(window);
        if p.is_null() || (*p).child(id) == 0 {
            return false;
        }
        let Some(n) = (*p).get_mut(id) else {
            return false;
        };
        n.expanded = opening;
        n.expanded_once |= opening;
        let selected = (*p).selected;
        if !opening && selected != id && (*p).descend(selected, id) {
            choose(window, id, 0);
        }
        let p = state(window);
        if p.is_null() || (*p).get(id).is_none() {
            return false;
        }
        (*p).top = (*p)
            .top
            .min((*p).visible().len().saturating_sub(rows(client(window))));
        InvalidateRect(window, ptr::null(), 0);
        if notify {
            note.new = item(&*p, id);
            note.header.code = if ansi_window(r.parent) { TVN_ITEMEXPANDEDA } else { TVN_ITEMEXPANDEDW };
            SendMessageW(r.parent, 0x4e, r.control_id, (&raw const note) as isize);
        }
        true
    }
}
unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == 0x81 {
            let p = HeapAlloc(GetProcessHeap(), 0, size_of::<Tree>()).cast::<Tree>();
            if p.is_null() {
                return 0;
            }
            p.write(Tree {
                nodes: Vec::new(),
                next: 1,
                selected: 0,
                images: 0,
                top: 0,
                drag: None,
            });
            SetWindowLongPtrW(window, 0, p as isize);
            return 1;
        }
        if let Some(r) = controls::control_font(window, msg, wp, lp) {
            return r;
        }
        let p = state(window);
        if p.is_null() {
            return DefWindowProcW(window, msg, wp, lp);
        }
        let style = window_record(window).unwrap().style;
        match msg {
            0x82 => {
                SetWindowLongPtrW(window, 0, 0);
                ptr::drop_in_place(p);
                HeapFree(GetProcessHeap(), 0, p.cast());
                0
            }
            0x14 => 1,
            0xf => {
                paint(window, &*p, style);
                0
            }
            5 | 7 | 8 => {
                (*p).top = (*p)
                    .top
                    .min((*p).visible().len().saturating_sub(rows(client(window))));
                InvalidateRect(window, ptr::null(), 0);
                0
            }
            0x87 => 1,
            TVM_INSERTITEMA | TVM_INSERTITEMW if lp != 0 => {
                // Read only the documented V1 common prefix, not the extra
                // TVITEMEXW members callers may omit.
                let prefix = lp as *const usize;
                let raw_parent = prefix.read();
                let parent = if raw_parent == TVI_ROOT as usize {
                    0
                } else {
                    raw_parent
                };
                let after = prefix.add(1).read();
                let i = &*(prefix.add(2).cast::<TreeItem>());
                if i.mask
                    & !(TVIF_TEXT
                        | TVIF_PARAM
                        | TVIF_IMAGE
                        | TVIF_SELECTEDIMAGE
                        | TVIF_STATE
                        | TVIF_CHILDREN)
                    != 0
                    || i.mask & TVIF_CHILDREN != 0 && !matches!(i.children, 0 | 1)
                    || i.mask & TVIF_TEXT == 0
                    || (*p).nodes.len() >= 512
                    || parent != 0 && (*p).get(parent).is_none()
                {
                    return 0;
                }
                let mut depth = 0;
                let mut ancestor = parent;
                while let Some(n) = (*p).get(ancestor) {
                    depth += 1;
                    ancestor = n.parent;
                    if depth >= 32 {
                        return 0;
                    }
                }
                if i.text.is_null() || i.text.addr() == usize::MAX {
                    return 0;
                }
                // TVITEMA and TVITEMW have the same prefix. Only the text
                // pointer refers to a different character representation.
                let ansi;
                let source = if msg == TVM_INSERTITEMA {
                    let Ok(name) = files::WideName::from_ansi(i.text.cast()) else {
                        return 0;
                    };
                    ansi = name;
                    ansi.as_ptr()
                } else {
                    i.text.cast_const()
                };
                let Ok(text) = edit::capture(source) else {
                    return 0;
                };
                let nodes = &mut (*p).nodes;
                let index = if after == TVI_FIRST as usize {
                    nodes
                        .iter()
                        .position(|n| n.parent == parent)
                        .unwrap_or(nodes.len())
                } else if after == TVI_LAST as usize || after == 0 {
                    nodes.len()
                } else if let Some(at) = nodes
                    .iter()
                    .position(|n| n.id == after && n.parent == parent)
                {
                    at + 1
                } else {
                    return 0;
                };
                if nodes.try_reserve(1).is_err() {
                    return 0;
                }
                let id = (*p).next;
                let Some(next) = id.checked_add(1) else {
                    return 0;
                };
                (*p).next = next;
                nodes.insert(
                    index,
                    Node {
                        id,
                        parent,
                        text,
                        parameter: if i.mask & TVIF_PARAM != 0 {
                            i.parameter
                        } else {
                            0
                        },
                        image: if i.mask & TVIF_IMAGE != 0 {
                            i.image
                        } else {
                            -1
                        },
                        selected_image: if i.mask & TVIF_SELECTEDIMAGE != 0 {
                            i.selected_image
                        } else {
                            -1
                        },
                        children_hint: i.mask & TVIF_CHILDREN != 0 && i.children == 1,
                        expanded_once: false,
                        expanded: i.mask & TVIF_STATE != 0
                            && i.state & i.state_mask & TVIS_EXPANDED != 0,
                    },
                );
                InvalidateRect(window, ptr::null(), 0);
                id as isize
            }
            TVM_DELETEITEM => {
                let id = lp as usize;
                if lp == TVI_ROOT {
                    (*p).nodes.clear();
                    (*p).selected = 0;
                    (*p).top = 0
                } else {
                    if (*p).get(id).is_none() {
                        return 0;
                    }
                    let removed: Vec<_> = (*p)
                        .nodes
                        .iter()
                        .filter(|n| (*p).descend(n.id, id))
                        .map(|n| n.id)
                        .collect();
                    (*p).nodes.retain(|n| !removed.contains(&n.id));
                    if removed.contains(&(*p).selected) {
                        (*p).selected = 0
                    }
                }
                (*p).top = (*p)
                    .top
                    .min((*p).visible().len().saturating_sub(rows(client(window))));
                InvalidateRect(window, ptr::null(), 0);
                1
            }
            TVM_GETCOUNT => (*p).nodes.len() as isize,
            TVM_GETIMAGELIST if wp == 0 => (*p).images as isize,
            TVM_SETIMAGELIST if wp == 0 => {
                if lp != 0 && imagelist::ImageList_GetImageCount(lp as Handle) == 0 {
                    return 0;
                }
                let old = (*p).images;
                (*p).images = lp as Handle;
                InvalidateRect(window, ptr::null(), 0);
                old as isize
            }
            TVM_GETNEXTITEM => {
                let id = lp as usize;
                (match wp {
                    TVGN_ROOT => (*p).child(0),
                    TVGN_CHILD => (*p).child(id),
                    TVGN_PARENT => (*p).get(id).map_or(0, |n| n.parent),
                    TVGN_NEXT => (*p).next(id),
                    TVGN_PREVIOUS => (*p).previous(id),
                    TVGN_CARET => (*p).selected,
                    TVGN_FIRSTVISIBLE => (*p).visible().get((*p).top).map_or(0, |n| n.0),
                    TVGN_NEXTVISIBLE | TVGN_PREVIOUSVISIBLE => {
                        let list = (*p).visible();
                        list.iter()
                            .position(|n| n.0 == id)
                            .and_then(|i| {
                                if wp == TVGN_NEXTVISIBLE {
                                    Some(i + 1)
                                } else {
                                    i.checked_sub(1)
                                }
                            })
                            .and_then(|i| list.get(i))
                            .map_or(0, |n| n.0)
                    }
                    _ => 0,
                }) as isize
            }
            TVM_SETITEMA | TVM_SETITEMW if lp != 0 => {
                let i = &*(lp as *const TreeItem);
                if i.mask != TVIF_CHILDREN || !matches!(i.children, 0 | 1) {
                    return 0;
                }
                let Some(n) = (*p).get_mut(i.item as usize) else {
                    return 0;
                };
                n.children_hint = i.children != 0;
                InvalidateRect(window, ptr::null(), 0);
                1
            }
            TVM_GETITEMA | TVM_GETITEMW if lp != 0 => {
                let i = &mut *(lp as *mut TreeItem);
                let Some(n) = (*p).get(i.item as usize) else {
                    return 0;
                };
                if i.mask & TVIF_TEXT != 0 {
                    if i.text.is_null() || i.text_max <= 0 {
                        return 0;
                    }
                    if msg == TVM_GETITEMA {
                        user_text::ansi_output(&n.text, i.text.cast(), i.text_max as usize);
                    } else {
                        let count = n.text.len().min(i.text_max as usize - 1);
                        ptr::copy_nonoverlapping(n.text.as_ptr(), i.text, count);
                        i.text.add(count).write(0);
                    }
                }
                if i.mask & TVIF_PARAM != 0 {
                    i.parameter = n.parameter
                }
                if i.mask & TVIF_IMAGE != 0 {
                    i.image = n.image
                }
                if i.mask & TVIF_SELECTEDIMAGE != 0 {
                    i.selected_image = n.selected_image
                }
                if i.mask & TVIF_CHILDREN != 0 {
                    i.children = i32::from((*p).expandable(n.id))
                }
                if i.mask & TVIF_STATE != 0 {
                    i.state = item(&*p, n.id).state & i.state_mask
                }
                1
            }
            TVM_SELECTITEM if wp == TVGN_CARET => isize::from(choose(window, lp as usize, 0)),
            TVM_EXPAND => isize::from(expand(window, lp as usize, wp, false)),
            TVM_ENSUREVISIBLE => {
                if (*p).get(lp as usize).is_none() {
                    return 0;
                }
                let old = (*p).top;
                (*p).reveal(lp as usize, rows(client(window)));
                InvalidateRect(window, ptr::null(), 0);
                isize::from(old != (*p).top)
            }
            0x201 | 0x203 => {
                let x = lp as i16 as i32;
                let y = (lp >> 16) as i16 as i32;
                let r = client(window);
                let vis = rows(r);
                let list = (*p).visible();
                if list.len() > vis && x >= r.right - SCROLL {
                    let (a, b) = listview::thumb(
                        list.len() as i32,
                        vis as i32,
                        (*p).top as i32,
                        0,
                        r.bottom,
                    );
                    if (a..b).contains(&y) {
                        (*p).drag = Some((y, (*p).top));
                        SetCapture(window);
                    } else {
                        let delta = if y < SCROLL {
                            -1
                        } else if y >= r.bottom - SCROLL {
                            1
                        } else if y < a {
                            -(vis as i32)
                        } else {
                            vis as i32
                        };
                        (*p).top =
                            ((*p).top as i32 + delta).clamp(0, (list.len() - vis) as i32) as usize;
                    }
                    InvalidateRect(window, ptr::null(), 0);
                    return 0;
                }
                if y >= 0 {
                    if let Some(&(id, depth)) = list.get((*p).top + (y / ROW) as usize) {
                        let b = branch(depth, style);
                        if (b - 5..=b + 5).contains(&x) && (*p).expandable(id) {
                            expand(window, id, TVE_TOGGLE, true);
                        } else if x >= b + 6 {
                            SetFocus(window);
                            choose(window, id, 1);
                            if msg == 0x203 {
                                let p = state(window);
                                if !p.is_null() {
                                    if (*p).expandable(id) {
                                        expand(window, id, TVE_TOGGLE, true);
                                    } else {
                                        notify(window, (-3i32) as u32);
                                    }
                                }
                            }
                        }
                    }
                }
                0
            }
            0x200 => {
                if let Some((start, origin)) = (*p).drag {
                    let r = client(window);
                    let vis = rows(r);
                    let len = (*p).visible().len();
                    let (a, b) =
                        listview::thumb(len as i32, vis as i32, origin as i32, 0, r.bottom);
                    let travel = (r.bottom - 2 * SCROLL - (b - a)).max(1);
                    let max = len.saturating_sub(vis) as i32;
                    (*p).top = (origin as i32 + ((lp >> 16) as i16 as i32 - start) * max / travel)
                        .clamp(0, max) as usize;
                    InvalidateRect(window, ptr::null(), 0);
                }
                0
            }
            0x202 | 0x215 | 0x1f => {
                (*p).drag = None;
                if msg != 0x215 && GetCapture() == window {
                    ReleaseCapture();
                }
                0
            }
            0x20a => {
                let max = (*p).visible().len().saturating_sub(rows(client(window)));
                (*p).top = (*p)
                    .top
                    .saturating_add_signed(crate::wheel_rows(wp))
                    .min(max);
                InvalidateRect(window, ptr::null(), 0);
                0
            }
            0x100 => {
                let list = (*p).visible();
                if list.is_empty() {
                    return 0;
                }
                let index = list.iter().position(|n| n.0 == (*p).selected).unwrap_or(0);
                let id = list[index].0;
                let target = match wp {
                    38 => list[index.saturating_sub(1)].0,
                    40 => list[(index + 1).min(list.len() - 1)].0,
                    36 => list[0].0,
                    35 => list.last().unwrap().0,
                    33 => list[index.saturating_sub(rows(client(window)))].0,
                    34 => list[(index + rows(client(window))).min(list.len() - 1)].0,
                    37 => {
                        if (*p).get(id).is_some_and(|n| n.expanded) && (*p).child(id) != 0 {
                            expand(window, id, TVE_COLLAPSE, true);
                            return 0;
                        }
                        (*p).get(id).map_or(0, |n| n.parent)
                    }
                    39 => {
                        if (*p).expandable(id) && !(*p).get(id).unwrap().expanded {
                            expand(window, id, TVE_EXPAND, true);
                            return 0;
                        }
                        (*p).child(id)
                    }
                    13 => {
                        notify(window, (-4i32) as u32);
                        return 0;
                    }
                    _ => return 0,
                };
                if target != 0 {
                    choose(window, target, 2);
                }
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}
