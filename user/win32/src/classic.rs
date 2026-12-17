//! Additional COMCTL32 classes in ICC_WIN95_CLASSES. State belongs to each HWND.
use crate::*;
use core::ptr;

const HEADER: u8 = 1;
const TIPS: u8 = 2;
const TRACK: u8 = 4;
const SPIN: u8 = 5;
const PROGRESS: u8 = 6;
const HOTKEY: u8 = 7;
const ANIMATE: u8 = 8;

pub(crate) unsafe fn register(mask: u32) -> bool {
    for (flags, name, proc) in [
        (0x8000, "SysLink", crate::syslink::procedure as WindowProc),
        (1, "SysHeader32", control::<HEADER> as WindowProc),
        (14, "tooltips_class32", control::<TIPS> as WindowProc),
        (4, "ToolbarWindow32", crate::toolbar::procedure as WindowProc),
        (0x400, "ReBarWindow32", crate::rebar::procedure as WindowProc),
        (4, "msctls_trackbar32", control::<TRACK> as WindowProc),
        (16, "msctls_updown32", control::<SPIN> as WindowProc),
        (32, "msctls_progress32", control::<PROGRESS> as WindowProc),
        (64, "msctls_hotkey32", control::<HOTKEY> as WindowProc),
        (128, "SysAnimate32", control::<ANIMATE> as WindowProc),
    ] {
        if flags & mask == 0 {
            continue;
        }
        let mut class = [0u16; 32];
        for (c, b) in class.iter_mut().zip(name.bytes()) {
            *c = u16::from(b);
        }
        unsafe {
            if (0..CLASS_CAPACITY).any(|i| {
                let c = &*(&raw const CLASSES).cast::<Class>().add(i);
                c.procedure.is_some() && equal(c.name.as_ptr(), class.as_ptr())
            }) {
                continue;
            }
            if RegisterClassExW(&WindowClass {
                size: size_of::<WindowClass>() as u32,
                style: 8,
                procedure: Some(proc),
                class_extra: 0,
                window_extra: size_of::<usize>() as i32,
                instance: GetModuleHandleW(ptr::null()),
                icon: 0,
                cursor: 0,
                background: GetSysColorBrush(15),
                menu_name: ptr::null(),
                class_name: class.as_ptr(),
                small_icon: 0,
            }) == 0
            {
                return false;
            }
        }
    }
    true
}

#[derive(Clone, Copy)]
struct State {
    low: i32,
    high: i32,
    pos: i32,
    step: i32,
    mode: usize,
    delays: [i32; 4],
}
impl State {
    fn set(&mut self, v: i32) -> isize {
        let old = self.pos;
        self.pos = v.clamp(self.low.min(self.high), self.low.max(self.high));
        old as isize
    }
    fn range(&mut self, a: i32, b: i32) -> isize {
        let old = pair(self.low, self.high);
        self.low = a;
        self.high = b;
        self.set(self.pos);
        old
    }
}
fn pair(a: i32, b: i32) -> isize {
    ((a as u16 as u32) | ((b as u16 as u32) << 16)) as isize
}
unsafe fn paint(h: Handle, kind: u8, s: State) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(h, &mut ps);
        if dc == 0 {
            return;
        }
        let mut r = Rect::default();
        GetClientRect(h, &mut r);
        FillRect(dc, &r, GetSysColorBrush(15));
        let span = i64::from(s.high) - i64::from(s.low);
        let x = if span == 0 {
            0
        } else {
            ((i64::from(s.pos) - i64::from(s.low)) * i64::from(r.right) / span) as i32
        };
        match kind {
            PROGRESS => {
                r.right = x;
                FillRect(dc, &r, GetSysColorBrush(13));
            }
            TRACK => {
                let y = r.bottom / 2;
                FillRect(
                    dc,
                    &Rect {
                        top: y - 1,
                        bottom: y + 1,
                        ..r
                    },
                    GetSysColorBrush(16),
                );
                FillRect(
                    dc,
                    &Rect {
                        left: x - 3,
                        right: x + 3,
                        ..r
                    },
                    GetSysColorBrush(13),
                );
            }
            SPIN => {
                for (i, symbol) in [43u16, 45].iter().enumerate() {
                    TextOutW(dc, 3, r.bottom * i as i32 / 2, symbol, 1);
                }
            }
            HOTKEY if s.pos != 0 => {
                let key = (s.pos & 255) as u16;
                if (32..=126).contains(&key) {
                    TextOutW(dc, 3, 2, &key, 1);
                }
            }
            _ => {}
        }
        EndPaint(h, &ps);
    }
}
unsafe extern "system" fn control<const K: u8>(h: Handle, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        if msg == 0x81 {
            let p = HeapAlloc(GetProcessHeap(), 0, size_of::<State>()).cast::<State>();
            if p.is_null() {
                return 0;
            }
            p.write(State {
                low: if K == SPIN { 100 } else { 0 },
                high: if K == SPIN { 0 } else { 100 },
                pos: 0,
                step: 10,
                mode: 1,
                delays: [0, 100, 5000, 500],
            });
            SetWindowLongPtrW(h, 0, p as isize);
            return 1;
        }
        if let Some(v) = controls::control_font(h, msg, w, l) {
            return v;
        }
        let p = GetWindowLongPtrW(h, 0) as *mut State;
        if p.is_null() {
            return DefWindowProcW(h, msg, w, l);
        }
        if msg == 0x82 {
            SetWindowLongPtrW(h, 0, 0);
            HeapFree(GetProcessHeap(), 0, p.cast());
            return 0;
        }
        if msg == 15 {
            paint(h, K, p.read());
            return 0;
        }
        let s = &mut *p;
        let lo = l as i16 as i32;
        let hi = (l >> 16) as i16 as i32;
        let old = *s;
        let result = match (K, msg) {
            (PROGRESS, 0x401) => s.range(lo, hi),
            (PROGRESS, 0x402) => s.set(w as i32),
            (PROGRESS, 0x403) => s.set(s.pos.saturating_add(w as i32)),
            (PROGRESS, 0x404) => core::mem::replace(&mut s.step, w as i32) as isize,
            (PROGRESS, 0x405) => {
                let next = i64::from(s.pos) + i64::from(s.step);
                let width = i64::from(s.high) - i64::from(s.low);
                let value = if width > 0 && (next > i64::from(s.high) || next < i64::from(s.low)) {
                    i64::from(s.low) + (next - i64::from(s.low)).rem_euclid(width)
                } else {
                    next
                };
                s.set(value as i32)
            }
            (PROGRESS, 0x406) => s.range(w as i32, l as i32),
            (PROGRESS, 0x407) => {
                if l != 0 {
                    (l as *mut [i32; 2]).write_unaligned([s.low, s.high]);
                }
                if w != 0 {
                    s.low as isize
                } else {
                    s.high as isize
                }
            }
            (PROGRESS, 0x408) | (TRACK, 0x400) | (HOTKEY, 0x402) => s.pos as isize,
            (PROGRESS, 0x40d) => s.step as isize,
            (PROGRESS, 0x410) if (1..=3).contains(&w) => {
                core::mem::replace(&mut s.mode, w) as isize
            }
            (PROGRESS, 0x411) => s.mode as isize,
            (TRACK, 0x401) => s.low as isize,
            (TRACK, 0x402) => s.high as isize,
            (TRACK, 0x405) => {
                s.set(l as i32);
                0
            }
            (TRACK, 0x406) => {
                s.range(lo, hi);
                0
            }
            (TRACK, 0x407) => {
                s.range(l as i32, s.high);
                0
            }
            (TRACK, 0x408) => {
                s.range(s.low, l as i32);
                0
            }
            (SPIN, 0x465) => {
                s.range(hi, lo);
                0
            }
            (SPIN, 0x466) => pair(s.high, s.low),
            (SPIN, 0x467) => s.set(lo) as u16 as isize,
            (SPIN, 0x468) => s.pos as u16 as isize,
            (SPIN, 0x46f) => {
                s.range(w as i32, l as i32);
                0
            }
            (SPIN, 0x470) => {
                if w != 0 {
                    (w as *mut i32).write_unaligned(s.low);
                }
                if l != 0 {
                    (l as *mut i32).write_unaligned(s.high);
                }
                0
            }
            (SPIN, 0x471) => s.set(l as i32),
            (SPIN, 0x472) => {
                if l != 0 {
                    (l as *mut i32).write_unaligned(0);
                }
                s.pos as isize
            }
            (TRACK | SPIN, 0x100) if (37..=40).contains(&w) => {
                s.set(
                    s.pos
                        .saturating_add(if w == 37 || w == 40 { -1 } else { 1 }),
                );
                0
            }
            (SPIN | TRACK, 0x201) => {
                let mut r = Rect::default();
                GetClientRect(h, &mut r);
                if K == SPIN {
                    s.set(s.pos.saturating_add(if hi < r.bottom / 2 { 1 } else { -1 }));
                } else if r.right > 0 {
                    let span = i64::from(s.high) - i64::from(s.low);
                    s.set(
                        (i64::from(s.low)
                            + span * i64::from(lo.clamp(0, r.right)) / i64::from(r.right))
                            as i32,
                    );
                }
                0
            }
            (HOTKEY, 0x401) => {
                s.pos = w as u16 as i32;
                0
            }
            (HOTKEY, 0x100) => {
                s.pos = if w == 8 { 0 } else { w as u8 as i32 };
                0
            }
            (TIPS, 0x401) => {
                s.mode = w;
                0
            }
            (TIPS, 0x403) if w < 4 => {
                let delay = if lo < 0 { 500 } else { lo };
                if w == 0 {
                    s.delays = [0, delay / 5, delay * 10, delay];
                } else {
                    s.delays[w] = delay;
                }
                0
            }
            (TIPS, 0x415) if (1..=3).contains(&w) => s.delays[w] as isize,
            (HEADER, 0x1200) | (TIPS, 0x40d) => 0,
            (HEADER, 0x1201 | 0x120a) => {
                SetLastError(50);
                -1
            }
            (ANIMATE, 0x468) => 0,
            (ANIMATE, 0x464..=0x467) => {
                SetLastError(50);
                0
            }
            _ => return DefWindowProcW(h, msg, w, l),
        };
        if s.pos != old.pos || s.low != old.low || s.high != old.high {
            InvalidateRect(h, ptr::null(), 0);
        }
        result
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowTheme(
    window: crate::Handle,
    _app: *const u16,
    _classes: *const u16,
) -> i32 {
    if unsafe { crate::geometry::IsWindow(window) } == 0 {
        return 0x80070578u32 as i32;
    }
    0x80004001u32 as i32 // no visual styles service
}

// Classic controls do not have a visual styles service. No theme
// handles can be issued, so no drawing or metric calls may consume one.
const NO_THEME_HANDLE: i32 = 0x80070006u32 as i32;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenThemeData(_: Handle, _: *const u16) -> Handle {
    unsafe { SetLastError(50) }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseThemeData(_: Handle) -> i32 {
    NO_THEME_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsThemePartDefined(_: Handle, _: i32, _: i32) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThemePartSize(
    _: Handle,
    _: Handle,
    _: i32,
    _: i32,
    _: *const Rect,
    _: i32,
    _: *mut Size,
) -> i32 {
    NO_THEME_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawThemeBackground(
    _: Handle,
    _: Handle,
    _: i32,
    _: i32,
    _: *const Rect,
    _: *const Rect,
) -> i32 {
    NO_THEME_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThemeSysFont(_: Handle, _: i32, _: *mut abi::LogicalFont) -> i32 {
    0x80004001u32 as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnableThemeDialogTexture(window: Handle, _flags: u32) -> i32 {
    unsafe { SetWindowTheme(window, ptr::null(), ptr::null()) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawThemeTextEx(
    _theme: Handle,
    _dc: Handle,
    _part: i32,
    _state: i32,
    _text: *const u16,
    _length: i32,
    _flags: u32,
    _rect: *mut Rect,
    _options: *const core::ffi::c_void,
) -> i32 {
    NO_THEME_HANDLE
}

// The classic desktop has no active visual styles or theme handles.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn IsThemeActive() -> i32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn IsAppThemed() -> i32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetWindowTheme(_window: Handle) -> Handle {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn IsThemeDialogTextureEnabled(_window: Handle) -> i32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowThemeAttribute(
    window: Handle,
    attribute: u32,
    options: *const core::ffi::c_void,
    size: u32,
) -> i32 {
    if attribute != 1 || options.is_null() || size != 8 {
        return 0x80070057u32 as i32;
    }
    unsafe { SetWindowTheme(window, ptr::null(), ptr::null()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThemeColor(_: Handle, _: i32, _: i32, _: i32, _: *mut u32) -> i32 {
    NO_THEME_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThemeBackgroundContentRect(
    _: Handle,
    _: Handle,
    _: i32,
    _: i32,
    _: *const Rect,
    _: *mut Rect,
) -> i32 {
    NO_THEME_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawThemeBackgroundEx(
    _: Handle,
    _: Handle,
    _: i32,
    _: i32,
    _: *const Rect,
    _: *const core::ffi::c_void,
) -> i32 {
    NO_THEME_HANDLE
}
