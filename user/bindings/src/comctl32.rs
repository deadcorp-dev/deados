//! COMCTL32 ABI for selected tab, list-view and status-bar controls.
use crate::Handle;
#[repr(C)]
pub struct InitCommonControls {
    pub size: u32,
    pub classes: u32,
}
#[repr(C)]
pub struct TabItem {
    pub mask: u32,
    pub state: u32,
    pub state_mask: u32,
    pub text: *mut u16,
    pub text_max: i32,
    pub image: i32,
    pub parameter: isize,
}
#[repr(C)]
pub struct NotifyHeader {
    pub window: Handle,
    pub id: usize,
    pub code: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(
    size_of::<InitCommonControls>() == 8
        && size_of::<TabItem>() == 40
        && core::mem::offset_of!(TabItem, text) == 16
        && core::mem::offset_of!(TabItem, parameter) == 32
        && size_of::<NotifyHeader>() == 24
        && core::mem::offset_of!(NotifyHeader, code) == 16
);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    size_of::<InitCommonControls>() == 8
        && size_of::<TabItem>() == 28
        && core::mem::offset_of!(TabItem, text) == 12
        && core::mem::offset_of!(TabItem, parameter) == 24
        && size_of::<NotifyHeader>() == 12
        && core::mem::offset_of!(NotifyHeader, code) == 8
);
#[link(name = "comctl32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn InitCommonControlsEx(controls: *const InitCommonControls) -> i32;
}
pub const ICC_TAB_CLASSES: u32 = 0x8;
pub const ICC_BAR_CLASSES: u32 = 0x4;
pub const ICC_TREEVIEW_CLASSES: u32 = 0x2;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TreeItem {
    pub mask: u32,
    pub item: Handle,
    pub state: u32,
    pub state_mask: u32,
    pub text: *mut u16,
    pub text_max: i32,
    pub image: i32,
    pub selected_image: i32,
    pub children: i32,
    pub parameter: isize,
}
#[repr(C)]
pub struct TreeInsert {
    pub parent: Handle,
    pub after: Handle,
    // TVINSERTSTRUCTW's union, represented by the common TVITEMW prefix
    // and the remaining TVITEMEXW fields.
    pub item: TreeItem,
    pub integral: i32,
    pub state_ex: u32,
    pub hwnd: Handle,
    pub expanded_image: i32,
    pub reserved: i32,
}
#[repr(C)]
pub struct TreeNotification {
    pub header: NotifyHeader,
    pub action: u32,
    pub old: TreeItem,
    pub new: TreeItem,
    pub point: crate::Point,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(
    size_of::<TreeItem>() == 56
        && core::mem::offset_of!(TreeItem, parameter) == 48
        && size_of::<TreeInsert>() == 96
        && core::mem::offset_of!(TreeInsert, item) == 16
        && size_of::<TreeNotification>() == 152
        && core::mem::offset_of!(TreeNotification, old) == 32
);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    size_of::<TreeItem>() == 40
        && core::mem::offset_of!(TreeItem, parameter) == 36
        && size_of::<TreeInsert>() == 68
        && core::mem::offset_of!(TreeInsert, item) == 8
        && size_of::<TreeNotification>() == 104
        && core::mem::offset_of!(TreeNotification, old) == 16
);
pub const TVIF_TEXT: u32 = 1;
pub const TVIF_IMAGE: u32 = 2;
pub const TVIF_PARAM: u32 = 4;
pub const TVIF_STATE: u32 = 8;
pub const TVIF_HANDLE: u32 = 0x10;
pub const TVIF_SELECTEDIMAGE: u32 = 0x20;
pub const TVIF_CHILDREN: u32 = 0x40;
pub const TVIS_SELECTED: u32 = 2;
pub const TVIS_EXPANDED: u32 = 0x20;
pub const TVIS_EXPANDEDONCE: u32 = 0x40;
pub const TVI_ROOT: isize = -0x10000;
pub const TVI_FIRST: isize = -0xffff;
pub const TVI_LAST: isize = -0xfffe;
pub const TVM_INSERTITEMA: u32 = 0x1100;
pub const TVM_INSERTITEMW: u32 = 0x1132;
pub const TVM_DELETEITEM: u32 = 0x1101;
pub const TVM_EXPAND: u32 = 0x1102;
pub const TVM_GETCOUNT: u32 = 0x1105;
pub const TVM_GETIMAGELIST: u32 = 0x1108;
pub const TVM_SETIMAGELIST: u32 = 0x1109;
pub const TVM_GETNEXTITEM: u32 = 0x110a;
pub const TVM_SELECTITEM: u32 = 0x110b;
pub const TVM_GETITEMA: u32 = 0x110c;
pub const TVM_SETITEMA: u32 = 0x110d;
pub const TVM_GETITEMW: u32 = 0x113e;
pub const TVM_SETITEMW: u32 = 0x113f;
pub const TVM_ENSUREVISIBLE: u32 = 0x1114;
pub const TVGN_ROOT: usize = 0;
pub const TVGN_NEXT: usize = 1;
pub const TVGN_PREVIOUS: usize = 2;
pub const TVGN_PARENT: usize = 3;
pub const TVGN_CHILD: usize = 4;
pub const TVGN_FIRSTVISIBLE: usize = 5;
pub const TVGN_NEXTVISIBLE: usize = 6;
pub const TVGN_PREVIOUSVISIBLE: usize = 7;
pub const TVGN_CARET: usize = 9;
pub const TVE_COLLAPSE: usize = 1;
pub const TVE_EXPAND: usize = 2;
pub const TVE_TOGGLE: usize = 3;
pub const TVN_SELCHANGINGA: u32 = (-401i32) as u32;
pub const TVN_SELCHANGEDA: u32 = (-402i32) as u32;
pub const TVN_ITEMEXPANDINGA: u32 = (-405i32) as u32;
pub const TVN_ITEMEXPANDEDA: u32 = (-406i32) as u32;
pub const TVN_SELCHANGINGW: u32 = (-450i32) as u32;
pub const TVN_SELCHANGEDW: u32 = (-451i32) as u32;
pub const TVN_ITEMEXPANDINGW: u32 = (-454i32) as u32;
pub const TVN_ITEMEXPANDEDW: u32 = (-455i32) as u32;
#[link(name = "comctl32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn ImageList_LoadImageW(
        instance: Handle,
        name: *const u16,
        cx: i32,
        grow: i32,
        mask: u32,
        kind: u32,
        flags: u32,
    ) -> Handle;
    pub fn ImageList_Destroy(list: Handle) -> i32;
    pub fn ImageList_Create(cx: i32, cy: i32, flags: u32, initial: i32, grow: i32) -> Handle;
    pub fn ImageList_AddMasked(list: Handle, bitmap: Handle, mask: u32) -> i32;
    pub fn ImageList_GetImageCount(list: Handle) -> i32;
    pub fn ImageList_Draw(list: Handle, index: i32, dc: Handle, x: i32, y: i32, style: u32) -> i32;
}
pub const SBARS_SIZEGRIP: u32 = 0x100;
pub const SBT_NOBORDERS: usize = 0x100;
pub const SBT_POPOUT: usize = 0x200;
pub const SB_SETPARTS: u32 = 0x404;
pub const SB_GETPARTS: u32 = 0x406;
pub const SB_GETBORDERS: u32 = 0x407;
pub const SB_GETRECT: u32 = 0x40a;
pub const SB_SETTEXTW: u32 = 0x40b;
pub const SB_GETTEXTLENGTHW: u32 = 0x40c;
pub const SB_GETTEXTW: u32 = 0x40d;
pub const TCIF_TEXT: u32 = 1;
pub const TCM_INSERTITEMW: u32 = 0x133e;
pub const TCM_GETCURSEL: u32 = 0x130b;
pub const TCM_SETCURSEL: u32 = 0x130c;
pub const TCN_SELCHANGE: u32 = (-551i32) as u32;
pub const TCN_SELCHANGING: u32 = (-552i32) as u32;

/// LVCOLUMNW as exposed by the NT 10 SDK (AMD64).
#[repr(C)]
pub struct ListColumn {
    pub mask: u32,
    pub format: i32,
    pub width: i32,
    pub text: *mut u16,
    pub text_max: i32,
    pub subitem: i32,
    pub image: i32,
    pub order: i32,
    pub minimum_width: i32,
    pub default_width: i32,
    pub ideal_width: i32,
}
/// LVITEMW, including the Vista-and-later fields. Providers must only read
/// fields selected by mask; the public record does not contain private data.
#[repr(C)]
pub struct ListItem {
    pub mask: u32,
    pub item: i32,
    pub subitem: i32,
    pub state: u32,
    pub state_mask: u32,
    pub text: *mut u16,
    pub text_max: i32,
    pub image: i32,
    pub parameter: isize,
    pub indent: i32,
    pub group_id: i32,
    pub columns: u32,
    pub column_indices: *mut u32,
    pub column_formats: *mut i32,
    pub group: i32,
}
#[repr(C)]
pub struct ListNotification {
    pub header: NotifyHeader,
    pub item: i32,
    pub subitem: i32,
    pub new_state: u32,
    pub old_state: u32,
    pub changed: u32,
    pub point: crate::Point,
    pub parameter: isize,
}
/// NMITEMACTIVATE, used by click and activation notifications.
#[repr(C)]
pub struct ListActivation {
    pub notification: ListNotification,
    pub key_flags: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(
    size_of::<ListActivation>() == 72 && core::mem::offset_of!(ListActivation, key_flags) == 64
);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    size_of::<ListActivation>() == 48 && core::mem::offset_of!(ListActivation, key_flags) == 44
);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(
    size_of::<ListColumn>() == 56
        && core::mem::offset_of!(ListColumn, text) == 16
        && size_of::<ListItem>() == 88
        && core::mem::offset_of!(ListItem, text) == 24
        && core::mem::offset_of!(ListItem, parameter) == 40
        && core::mem::offset_of!(ListItem, column_formats) == 72
        && size_of::<ListNotification>() == 64
        && core::mem::offset_of!(ListNotification, parameter) == 56
);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    size_of::<ListColumn>() == 44
        && core::mem::offset_of!(ListColumn, text) == 12
        && size_of::<ListItem>() == 60
        && core::mem::offset_of!(ListItem, text) == 20
        && core::mem::offset_of!(ListItem, parameter) == 32
        && core::mem::offset_of!(ListItem, column_formats) == 52
        && size_of::<ListNotification>() == 44
        && core::mem::offset_of!(ListNotification, parameter) == 40
);
pub const ICC_LISTVIEW_CLASSES: u32 = 1;
pub const LVCF_FMT: u32 = 1;
pub const LVCF_WIDTH: u32 = 2;
pub const LVCF_TEXT: u32 = 4;
pub const LVCF_SUBITEM: u32 = 8;
pub const LVIF_TEXT: u32 = 1;
pub const LVIF_PARAM: u32 = 4;
pub const LVIF_STATE: u32 = 8;
pub const LVIS_FOCUSED: u32 = 1;
pub const LVIS_SELECTED: u32 = 2;
pub const LVIS_DROPHILITED: u32 = 8;
pub const LVHT_NOWHERE: u32 = 1;
pub const LVHT_ONITEMLABEL: u32 = 4;
pub const LVHT_ABOVE: u32 = 8;
pub const LVHT_BELOW: u32 = 16;
pub const LVHT_TORIGHT: u32 = 32;
pub const LVHT_TOLEFT: u32 = 64;

/// LVHITTESTINFO. The group index is outside the legacy prefix.
#[repr(C)]
pub struct ListHitTest {
    pub point: crate::Point,
    pub flags: u32,
    pub item: i32,
    pub subitem: i32,
    pub group: i32,
}
const _: () = assert!(
    size_of::<ListHitTest>() == 24
        && core::mem::offset_of!(ListHitTest, flags) == 8
        && core::mem::offset_of!(ListHitTest, subitem) == 16
        && core::mem::offset_of!(ListHitTest, group) == 20
);
pub const LVNI_SELECTED: isize = 2;
pub const LVS_EX_FULLROWSELECT: u32 = 0x20;
pub const LVM_GETITEMCOUNT: u32 = 0x1004;
pub const LVM_DELETEITEM: u32 = 0x1008;
pub const LVM_DELETEALLITEMS: u32 = 0x1009;
pub const LVM_GETNEXTITEM: u32 = 0x100c;
pub const LVM_ENSUREVISIBLE: u32 = 0x1013;
pub const LVM_DELETECOLUMN: u32 = 0x101c;
pub const LVM_GETCOLUMNWIDTH: u32 = 0x101d;
pub const LVM_SETCOLUMNWIDTH: u32 = 0x101e;
pub const LVM_SETITEMSTATE: u32 = 0x102b;
pub const LVM_GETITEMSTATE: u32 = 0x102c;
pub const LVM_GETSELECTEDCOUNT: u32 = 0x1032;
pub const LVM_SETEXTENDEDLISTVIEWSTYLE: u32 = 0x1036;
pub const LVM_GETEXTENDEDLISTVIEWSTYLE: u32 = 0x1037;
pub const LVM_SUBITEMHITTEST: u32 = 0x1039;
pub const LVM_GETITEMW: u32 = 0x104b;
pub const LVM_SETITEMW: u32 = 0x104c;
pub const LVM_INSERTITEMW: u32 = 0x104d;
pub const LVM_GETCOLUMNW: u32 = 0x105f;
pub const LVM_INSERTCOLUMNW: u32 = 0x1061;
pub const LVM_GETITEMTEXTW: u32 = 0x1073;
pub const LVM_SETITEMTEXTW: u32 = 0x1074;
pub const LVN_ITEMCHANGED: u32 = (-101i32) as u32;
pub const LVN_COLUMNCLICK: u32 = (-108i32) as u32;
