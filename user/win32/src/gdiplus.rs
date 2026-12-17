//! Process-local GDI+ startup sessions, solid pens and HDC graphics.
use crate::{GetProcessHeap, Handle, HeapAlloc, HeapFree};
use core::ffi::c_void;
type Object = *mut c_void;
const NOT_IMPLEMENTED: i32 = 6;
const NOT_INITIALIZED: i32 = 18;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdipAlloc(size: usize) -> Object {
    unsafe { HeapAlloc(GetProcessHeap(), 0, size) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdipFree(memory: Object) {
    if !memory.is_null() {
        unsafe {
            HeapFree(GetProcessHeap(), 0, memory);
        }
    }
}
macro_rules! unsupported {
    ($($name:ident($($arg:ty),*);)*) => { $(
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $name($(_: $arg),*) -> i32 {
            unavailable()
        }
    )* };
}
unsupported! {
    GdipBitmapLockBits(Object, *const c_void, u32, i32, Object);
    GdipBitmapUnlockBits(Object, Object);
    GdipCloneImage(Object, *mut Object);
    GdipCreateBitmapFromScan0(i32, i32, i32, i32, *mut u8, *mut Object);
    GdipCreateBitmapFromStream(Object, *mut Object);
    GdipCreateHICONFromBitmap(Object, *mut Handle);
    GdipDisposeImage(Object);
    GdipDrawImageI(Object, Object, i32, i32);
    GdipDrawImageRect(Object, Object, f32, f32, f32, f32);
    GdipDrawImageRectI(Object, Object, i32, i32, i32, i32);
    GdipGetImageEncoders(u32, u32, Object);
    GdipGetImageEncodersSize(*mut u32, *mut u32);
    GdipGetImageGraphicsContext(Object, *mut Object);
    GdipGetImageHeight(Object, *mut u32);
    GdipGetImagePixelFormat(Object, *mut i32);
    GdipGetImageRawFormat(Object, Object);
    GdipGetImageType(Object, *mut i32);
    GdipGetImageWidth(Object, *mut u32);
    GdipLoadImageFromStream(Object, *mut Object);
    GdipSaveImageToFile(Object, *const u16, *const c_void, *const c_void);
    GdipSetCompositingMode(Object, i32);
    GdipSetCompositingQuality(Object, i32);
    GdipSetInterpolationMode(Object, i32);
}

use crate::{GetClipBox, GetCurrentObject, GetPixel, Rect, SetPixel};
use core::sync::atomic::{AtomicBool, Ordering};

#[repr(C)]
pub struct Input {
    version: u32,
    callback: usize,
    suppress_thread: i32,
    suppress_codecs: i32,
}
#[repr(C)]
pub struct Output {
    hook: Option<unsafe extern "system" fn(*mut usize) -> i32>,
    unhook: Option<unsafe extern "system" fn(usize)>,
}
const _: () = {
    assert!(size_of::<Input>() == if size_of::<usize>() == 8 { 24 } else { 16 });
    assert!(core::mem::offset_of!(Input, suppress_thread) == 2 * size_of::<usize>());
    assert!(size_of::<Output>() == 2 * size_of::<usize>());
};
#[derive(Clone, Copy)]
struct Pen {
    color: u32,
    width: f32,
}
#[derive(Clone, Copy)]
struct Graphics {
    dc: Handle,
    smoothing: i32,
}
#[derive(Clone, Copy)]
enum Resource {
    Session,
    Hook,
    Pen(Pen),
    Graphics(Graphics),
}
struct Table {
    next: usize,
    entries: [Option<(usize, Resource)>; 256],
}
impl Table {
    fn active(&self) -> bool {
        self.entries
            .iter()
            .flatten()
            .any(|e| matches!(e.1, Resource::Session))
    }
    fn get(&mut self, handle: usize) -> Result<&mut Resource, i32> {
        self.entries
            .iter_mut()
            .flatten()
            .find(|e| e.0 == handle)
            .map(|e| &mut e.1)
            .ok_or(2)
    }
    fn add(&mut self, value: Resource) -> Result<usize, i32> {
        let entry = self.entries.iter_mut().find(|v| v.is_none()).ok_or(3)?;
        let id = self.next;
        self.next = id.checked_add(4).ok_or(3)?;
        *entry = Some((id, value));
        Ok(id)
    }
    fn remove(&mut self, id: usize, matches: fn(Resource) -> bool) -> Result<(), i32> {
        let entry = self
            .entries
            .iter_mut()
            .find(|v| v.is_some_and(|(key, r)| id == key && matches(r)))
            .ok_or(2)?;
        *entry = None;
        Ok(())
    }
}
static LOCK: AtomicBool = AtomicBool::new(false);
static mut TABLE: Table = Table {
    next: 0x62000000,
    entries: [None; 256],
};
fn access(require_startup: bool, f: impl FnOnce(&mut Table) -> Result<(), i32>) -> i32 {
    if LOCK.swap(true, Ordering::Acquire) {
        return 4;
    }
    let table = unsafe { &mut *(&raw mut TABLE) };
    let status = if require_startup && !table.active() {
        NOT_INITIALIZED
    } else {
        f(table).err().unwrap_or(0)
    };
    LOCK.store(false, Ordering::Release);
    status
}
fn unavailable() -> i32 {
    access(true, |_| Err(NOT_IMPLEMENTED))
}
unsafe extern "system" fn hook(token: *mut usize) -> i32 {
    if token.is_null() {
        return 2;
    }
    access(true, |table| {
        unsafe {
            *token = table.add(Resource::Hook)?;
        }
        Ok(())
    })
}
unsafe extern "system" fn unhook(token: usize) {
    access(true, |table| {
        table.remove(token, |v| matches!(v, Resource::Hook))
    });
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdiplusStartup(
    token: *mut usize,
    input: *const Input,
    output: *mut Output,
) -> i32 {
    let Some(input) = (unsafe { input.as_ref() }) else {
        return 2;
    };
    if token.is_null() || (input.suppress_thread != 0 && output.is_null()) {
        return 2;
    }
    unsafe {
        *token = 0;
    }
    if input.version != 1 {
        return 17;
    }
    access(false, |table| {
        let id = table.add(Resource::Session)?;
        unsafe {
            if let Some(out) = output.as_mut() {
                out.hook = if input.suppress_thread != 0 {
                    Some(hook)
                } else {
                    None
                };
                out.unhook = if input.suppress_thread != 0 {
                    Some(unhook)
                } else {
                    None
                };
            }
            *token = id;
        }
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdiplusShutdown(token: usize) {
    access(false, |t| {
        t.remove(token, |v| matches!(v, Resource::Session))?;
        if !t.active() {
            t.entries.fill(None);
        }
        Ok(())
    });
}
unsafe fn create(out: *mut Object, resource: Resource) -> i32 {
    if out.is_null() {
        return 2;
    }
    access(true, |t| {
        unsafe {
            *out = t.add(resource)? as Object;
        }
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdipCreateFromHDC(dc: Handle, out: *mut Object) -> i32 {
    if unsafe { GetCurrentObject(dc, 6) } == 0 {
        return 2;
    }
    unsafe { create(out, Resource::Graphics(Graphics { dc, smoothing: 0 })) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdipCreatePen1(
    color: u32,
    width: f32,
    unit: i32,
    out: *mut Object,
) -> i32 {
    if !width.is_finite() || width < 0.0 {
        return 2;
    }
    if !matches!(unit, 0 | 2) || width > 128.0 {
        return NOT_IMPLEMENTED;
    }
    unsafe {
        create(
            out,
            Resource::Pen(Pen {
                color,
                width: if width == 0.0 { 1.0 } else { width },
            }),
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdipDeletePen(p: Object) -> i32 {
    access(true, |t| {
        t.remove(p as usize, |v| matches!(v, Resource::Pen(_)))
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdipDeleteGraphics(g: Object) -> i32 {
    access(true, |t| {
        t.remove(g as usize, |v| matches!(v, Resource::Graphics(_)))
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdipSetSmoothingMode(g: Object, mode: i32) -> i32 {
    if !(0..=5).contains(&mode) {
        return 2;
    }
    access(true, |t| {
        let Resource::Graphics(graphics) = t.get(g as usize)? else {
            return Err(2);
        };
        graphics.smoothing = mode;
        Ok(())
    })
}

fn rgb(color: u32) -> u32 {
    (color & 0xff00) | ((color & 255) << 16) | ((color >> 16) & 255)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdipGraphicsClear(g: Object, color: u32) -> i32 {
    let mut dc = 0;
    let status = access(true, |t| {
        let Resource::Graphics(graphics) = t.get(g as usize)? else {
            return Err(2);
        };
        dc = graphics.dc;
        Ok(())
    });
    if status != 0 {
        return status;
    }
    unsafe {
        let mut clip = Rect::default();
        if GetClipBox(dc, &mut clip) == 0 {
            return 7;
        }
        let brush = crate::CreateSolidBrush(rgb(color));
        if brush == 0 {
            return 3;
        }
        let ok = crate::FillRect(dc, &clip, brush);
        crate::DeleteObject(brush);
        if ok == 0 { 7 } else { 0 }
    }
}
fn blend(src: u32, dst: u32, a: u32) -> u32 {
    let channel = |shift: u32| {
        ((((src >> shift) & 255) * a + ((dst >> shift) & 255) * (255 - a) + 127) / 255) << shift
    };
    channel(0) | channel(8) | channel(16)
}
type XY = [f32; 2];
fn stroke(graphics: Graphics, pen: Pen, clip: Rect, a: XY, b: XY) -> i32 {
    if a.into_iter()
        .chain(b)
        .any(|v| !v.is_finite() || v.abs() > 1_000_000.0)
    {
        return 2;
    }
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let length2 = dx * dx + dy * dy;
    if length2 == 0.0 {
        return 0;
    }
    let radius = pen.width * 0.5;
    let samples = if matches!(graphics.smoothing, 2 | 4 | 5) {
        4
    } else {
        1
    };
    let x1 = clip.left.max((a[0].min(b[0]) - radius) as i32 - 1);
    let x2 = clip.right.min((a[0].max(b[0]) + radius) as i32 + 2);
    let y1 = clip.top.max((a[1].min(b[1]) - radius) as i32 - 1);
    let y2 = clip.bottom.min((a[1].max(b[1]) + radius) as i32 + 2);
    let color = rgb(pen.color);
    for y in y1..y2 {
        for x in x1..x2 {
            let mut hits = 0;
            for j in 0..samples {
                for i in 0..samples {
                    let px = x as f32 - a[0] + (i as f32 + 0.5) / samples as f32 - 0.5;
                    let py = y as f32 - a[1] + (j as f32 + 0.5) / samples as f32 - 0.5;
                    let along = px * dx + py * dy;
                    let cross = px * dy - py * dx;
                    if along >= 0.0 && along < length2 && cross * cross <= radius * radius * length2
                    {
                        hits += 1;
                    }
                }
            }
            let alpha = (pen.color >> 24) * hits / (samples * samples);
            if alpha == 0 {
                continue;
            }
            unsafe {
                let ink = if alpha == 255 {
                    color
                } else {
                    let dst = GetPixel(graphics.dc, x, y);
                    if dst == u32::MAX {
                        continue;
                    }
                    blend(color, dst, alpha)
                };
                if SetPixel(graphics.dc, x, y, ink) == u32::MAX {
                    return 7;
                }
            }
        }
    }
    0
}
fn lines(g: Object, p: Object, count: i32, point: impl Fn(usize) -> XY) -> i32 {
    if !(2..=65536).contains(&count) {
        return 2;
    }
    let mut pair = None;
    let status = access(true, |t| {
        let Resource::Graphics(graphics) = *t.get(g as usize)? else {
            return Err(2);
        };
        let Resource::Pen(pen) = *t.get(p as usize)? else {
            return Err(2);
        };
        pair = Some((graphics, pen));
        Ok(())
    });
    let Some((graphics, pen)) = pair else {
        return status;
    };
    let mut clip = Rect::default();
    if unsafe { GetClipBox(graphics.dc, &mut clip) } == 0 {
        return 7;
    }
    let mut a = point(0);
    for i in 1..count as usize {
        let b = point(i);
        let status = stroke(graphics, pen, clip, a, b);
        if status != 0 {
            return status;
        }
        a = b;
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdipDrawLineI(
    g: Object,
    p: Object,
    x: i32,
    y: i32,
    x2: i32,
    y2: i32,
) -> i32 {
    lines(g, p, 2, |i| {
        if i == 0 {
            [x as f32, y as f32]
        } else {
            [x2 as f32, y2 as f32]
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdipDrawLinesI(
    g: Object,
    p: Object,
    points: *const [i32; 2],
    count: i32,
) -> i32 {
    if points.is_null() {
        return 2;
    }
    lines(g, p, count, |i| unsafe {
        points.add(i).read_unaligned().map(|n| n as f32)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdipDrawLines(
    g: Object,
    p: Object,
    points: *const XY,
    count: i32,
) -> i32 {
    if points.is_null() {
        return 2;
    }
    lines(g, p, count, |i| unsafe { points.add(i).read_unaligned() })
}
