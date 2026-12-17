//! Bounded GDI regions for the process GUI queue. A region is a list of
//! disjoint, vertically coalesced bands. Combine builds a new value before
//! replacing the destination, which may alias either source.
use crate::*;
use alloc::vec::Vec;
use core::ffi::c_void;
use deados_bindings::LogBrush;

const LIMIT: usize = 1024;
const SLOTS: usize = 128;
struct Region {
    id: Handle,
    rects: Vec<Rect>,
}
static mut REGIONS: [Option<Region>; SLOTS] = [const { None }; SLOTS];
static mut NEXT: Handle = 0x5e000000;
fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}

unsafe fn find(id: Handle) -> Option<*mut Option<Region>> {
    for i in 0..SLOTS {
        let p = unsafe { (&raw mut REGIONS).cast::<Option<Region>>().add(i) };
        if unsafe { (*p).as_ref().map_or(0, |r| r.id) } == id {
            return Some(p);
        }
    }
    None
}
pub(super) unsafe fn object_exists(id: Handle) -> bool {
    unsafe { object(id).is_some() }
}
unsafe fn object(id: Handle) -> Option<*mut Region> {
    if id == 0 {
        return None;
    }
    let slot = unsafe { find(id) }?;
    unsafe { (*slot).as_mut().map(core::ptr::from_mut) }
}
pub(super) unsafe fn assign(id: Handle, bands: &[Rect]) -> Result<i32, u32> {
    let dest = unsafe { &mut *object(id).ok_or(6u32)? };
    dest.rects = combine(bands, &[], 5)?;
    Ok(kind(&dest.rects))
}

pub(super) unsafe fn snapshot(id: Handle) -> Result<Vec<Rect>, u32> {
    let source = unsafe { &*object(id).ok_or(6u32)? };
    combine(&source.rects, &[], 5)
}

pub(super) unsafe fn delete(id: Handle) -> bool {
    if id == 0 {
        return false;
    }
    let Some(p) = (unsafe { find(id) }) else {
        return false;
    };
    unsafe { *p = None };
    crate::queue::LOCAL_REGION.fetch_sub(1, core::sync::atomic::Ordering::Relaxed);
    true
}
unsafe fn insert(result: Result<Vec<Rect>, u32>) -> Handle {
    let rects = match result {
        Ok(r) => r,
        Err(e) => return fail(e) as Handle,
    };
    let Some(slot) = (unsafe { find(0) }) else {
        return fail(8) as Handle;
    };
    unsafe {
        let id = NEXT;
        NEXT = NEXT.checked_add(1).unwrap_or(0x5e000000);
        crate::queue::LOCAL_REGION.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        slot.write(Some(Region { id, rects }));
        id
    }
}
fn coordinate(n: i32) -> bool {
    (-(1 << 26)..(1 << 26)).contains(&n)
}
pub(super) fn kind(rects: &[Rect]) -> i32 {
    match rects.len() {
        0 => 1,
        1 => 2,
        _ => 3,
    }
}
pub(super) fn rectangle(mut rect: Rect) -> Result<Vec<Rect>, u32> {
    if ![rect.left, rect.top, rect.right, rect.bottom]
        .into_iter()
        .all(coordinate)
    {
        return Err(87);
    }
    if rect.left > rect.right {
        core::mem::swap(&mut rect.left, &mut rect.right)
    }
    if rect.top > rect.bottom {
        core::mem::swap(&mut rect.top, &mut rect.bottom)
    }
    let mut out = Vec::new();
    if rect.left != rect.right && rect.top != rect.bottom {
        out.try_reserve(1).map_err(|_| 8u32)?;
        out.push(rect);
    }
    Ok(out)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateRectRgn(
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> Handle {
    unsafe {
        insert(rectangle(Rect {
            left,
            top,
            right,
            bottom,
        }))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateRectRgnIndirect(rect: *const Rect) -> Handle {
    let Some(r) = (unsafe { rect.as_ref() }) else {
        return fail(87) as Handle;
    };
    unsafe { insert(rectangle(*r)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetRectRgn(
    region: Handle,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> i32 {
    let Some(p) = (unsafe { object(region) }) else {
        return 0;
    };
    match rectangle(Rect {
        left,
        top,
        right,
        bottom,
    }) {
        Ok(value) => {
            unsafe { (*p).rects = value };
            1
        }
        Err(e) => fail(e),
    }
}

pub(super) fn bounds(rects: &[Rect]) -> Rect {
    rects
        .iter()
        .copied()
        .reduce(|a, b| Rect {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
        .unwrap_or_default()
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRgnBox(region: Handle, out: *mut Rect) -> i32 {
    let Some(p) = (unsafe { object(region) }) else {
        return 0;
    };
    if out.is_null() {
        return 0;
    }
    let rects = unsafe { &(*p).rects };
    unsafe { out.write_unaligned(bounds(rects)) };
    kind(rects)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EqualRgn(first: Handle, second: Handle) -> i32 {
    let (Some(a), Some(b)) = (unsafe { object(first) }, unsafe { object(second) }) else {
        return 0;
    };
    // Region constructors normalize each band and merge adjacent identical bands.
    let (a, b) = unsafe { (&(*a).rects, &(*b).rects) };
    i32::from(
        a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| {
                a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
            }),
    )
}

#[repr(C)]
struct RegionHeader {
    size: u32,
    kind: u32,
    count: u32,
    bytes: u32,
    bounds: Rect,
}
const _: () = {
    assert!(size_of::<RegionHeader>() == 32);
    assert!(core::mem::offset_of!(RegionHeader, bounds) == 16);
    assert!(size_of::<Rect>() == 16);
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRegionData(region: Handle, count: u32, out: *mut u8) -> u32 {
    let Some(p) = (unsafe { object(region) }) else {
        return fail(6) as u32;
    };
    let rects = unsafe { (*p).rects.as_slice() };
    let size = size_of::<RegionHeader>() as u32;
    let bytes = core::mem::size_of_val(rects) as u32;
    if out.is_null() {
        return size + bytes;
    }
    if count < size + bytes {
        return fail(87) as u32;
    }
    let header = RegionHeader {
        size,
        kind: 1,
        count: rects.len() as u32,
        bytes,
        bounds: bounds(rects),
    };
    unsafe {
        out.cast::<RegionHeader>().write_unaligned(header);
        core::ptr::copy_nonoverlapping(
            rects.as_ptr().cast::<u8>(),
            out.add(size as usize),
            bytes as usize,
        );
    }
    size + bytes
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OffsetRgn(region: Handle, x: i32, y: i32) -> i32 {
    let Some(p) = (unsafe { object(region) }) else {
        return fail(6);
    };
    let rects = unsafe { &mut (*p).rects };
    for r in rects.iter() {
        if ![
            r.left.wrapping_add(x),
            r.right.wrapping_add(x),
            r.top.wrapping_add(y),
            r.bottom.wrapping_add(y),
        ]
        .into_iter()
        .all(coordinate)
        {
            return fail(87);
        }
    }
    for r in rects.iter_mut() {
        unsafe { OffsetRect(r, x, y) };
    }
    kind(rects)
}

#[derive(Default)]
struct Bands {
    out: Vec<Rect>,
    previous: usize,
}
impl Bands {
    // Each event changes the crossing count in the two input regions.
    fn emit(
        &mut self,
        top: i32,
        bottom: i32,
        events: &mut [(i32, i32, i32)],
        inside: impl Fn(i32, i32) -> bool,
    ) -> Result<(), u32> {
        events.sort_unstable_by_key(|e| e.0);
        let start = self.out.len();
        let (mut a, mut b, mut left) = (0, 0, 0);
        let mut i = 0;
        while i < events.len() {
            let x = events[i].0;
            let before = inside(a, b);
            while i < events.len() && events[i].0 == x {
                a += events[i].1;
                b += events[i].2;
                i += 1;
            }
            match (before, inside(a, b)) {
                (false, true) => left = x,
                (true, false) => {
                    if self.out.len() >= LIMIT {
                        return Err(8);
                    }
                    self.out.try_reserve(1).map_err(|_| 8u32)?;
                    self.out.push(Rect {
                        left,
                        top,
                        right: x,
                        bottom,
                    });
                }
                _ => {}
            }
        }
        let count = self.out.len() - start;
        if count != 0
            && start - self.previous == count
            && self.out[self.previous..start]
                .iter()
                .zip(&self.out[start..])
                .all(|(a, b)| a.bottom == b.top && a.left == b.left && a.right == b.right)
        {
            for r in &mut self.out[self.previous..start] {
                r.bottom = bottom
            }
            self.out.truncate(start);
        } else {
            self.previous = start
        }
        Ok(())
    }
}
pub(super) fn combine(a: &[Rect], b: &[Rect], mode: i32) -> Result<Vec<Rect>, u32> {
    let mut y = Vec::new();
    let mut events = Vec::new();
    let capacity = 2 * (a.len() + b.len());
    y.try_reserve_exact(capacity).map_err(|_| 8u32)?;
    events.try_reserve_exact(capacity).map_err(|_| 8u32)?;
    for r in a.iter().chain(b) {
        y.extend([r.top, r.bottom])
    }
    y.sort_unstable();
    y.dedup();
    let mut bands = Bands::default();
    for pair in y.windows(2) {
        events.clear();
        for (rects, da, db) in [(a, 1, 0), (b, 0, 1)] {
            for r in rects
                .iter()
                .filter(|r| r.top <= pair[0] && pair[0] < r.bottom)
            {
                events.push((r.left, da, db));
                events.push((r.right, -da, -db));
            }
        }
        bands.emit(pair[0], pair[1], &mut events, |a, b| match mode {
            1 => a != 0 && b != 0,
            2 => a != 0 || b != 0,
            3 => (a != 0) ^ (b != 0),
            4 => a != 0 && b == 0,
            _ => a != 0,
        })?;
    }
    Ok(bands.out)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CombineRgn(
    dest: Handle,
    first: Handle,
    second: Handle,
    mode: i32,
) -> i32 {
    if !(1..=5).contains(&mode) {
        return fail(87);
    }
    let (Some(d), Some(a)) = (unsafe { object(dest) }, unsafe { object(first) }) else {
        return fail(6);
    };
    let b = if mode == 5 {
        &[][..]
    } else {
        let Some(b) = (unsafe { object(second) }) else {
            return fail(6);
        };
        unsafe { (*b).rects.as_slice() }
    };
    let result = combine(unsafe { &(*a).rects }, b, mode);
    match result {
        Ok(rects) => {
            let code = kind(&rects);
            unsafe { (*d).rects = rects };
            code
        }
        Err(e) => fail(e),
    }
}

pub(super) fn polygon(points: &[Point], counts: &[i32], mode: i32) -> Result<Vec<Rect>, u32> {
    let mut top = i32::MAX;
    let mut bottom = i32::MIN;
    for p in points {
        if !coordinate(p.x) || !coordinate(p.y) {
            return Err(87);
        }
        top = top.min(p.y);
        bottom = bottom.max(p.y);
    }
    if bottom - top > 8192 {
        return Err(8);
    }
    let mut bands = Bands::default();
    let mut events = Vec::new();
    events.try_reserve_exact(points.len()).map_err(|_| 8u32)?;
    for y in top..bottom {
        events.clear();
        let mut at = 0;
        for &n in counts {
            let shape = &points[at..at + n as usize];
            at += shape.len();
            let mut prev = shape[shape.len() - 1];
            for &p in shape {
                let (lo, hi, wind) = if prev.y < p.y {
                    (prev, p, 1)
                } else {
                    (p, prev, -1)
                };
                prev = p;
                if !(lo.y..hi.y).contains(&y) {
                    continue;
                }
                // Include the upper endpoint and omit the lower endpoint. Round
                // intersections toward positive infinity, including negative slopes.
                let dy = i64::from(hi.y - lo.y);
                let dx = i64::from(hi.x - lo.x) * i64::from(y - lo.y);
                let x = lo.x - (-dx).div_euclid(dy) as i32;
                events.push((x, wind, 0));
            }
        }
        bands.emit(y, y + 1, &mut events, |n, _| {
            if mode == 1 { n & 1 != 0 } else { n != 0 }
        })?;
    }
    Ok(bands.out)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreatePolyPolygonRgn(
    points: *const Point,
    counts: *const i32,
    polygons: i32,
    mode: i32,
) -> Handle {
    if points.is_null()
        || counts.is_null()
        || !(1..=128).contains(&polygons)
        || !matches!(mode, 1 | 2)
    {
        return fail(87) as Handle;
    }
    let counts = unsafe { core::slice::from_raw_parts(counts, polygons as usize) };
    let mut length = 0usize;
    for &n in counts {
        if n < 2 || n as usize > LIMIT - length {
            return fail(87) as Handle;
        }
        length += n as usize;
    }
    unsafe {
        insert(polygon(
            core::slice::from_raw_parts(points, length),
            counts,
            mode,
        ))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FillRgn(dc: Handle, region: Handle, brush: Handle) -> i32 {
    let Some(p) = (unsafe { object(region) }) else {
        return fail(6);
    };
    if unsafe { GetCurrentObject(dc, 6) } == 0 {
        return fail(6);
    }
    for r in unsafe { &(*p).rects } {
        if unsafe { FillRect(dc, r, brush) } == 0 {
            return 0;
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateBrushIndirect(
    brush: *const deados_bindings::LogBrush,
) -> Handle {
    let Some(b) = (unsafe { brush.as_ref() }) else {
        return fail(87) as Handle;
    };
    if b.style != 0 {
        return fail(50) as Handle;
    }
    unsafe { CreateSolidBrush(b.color) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetObjectW(object: Handle, count: i32, output: *mut c_void) -> i32 {
    unsafe { get_object(object, count, output, false) }
}

unsafe fn get_object(object: Handle, count: i32, output: *mut c_void, ansi: bool) -> i32 {
    if bitmap::local(object) {
        return unsafe { bitmap::describe(object, count, output) };
    }
    if let Some(font) = bitmap::logical_font(object) {
        const FACE: usize = core::mem::offset_of!(abi::LogicalFont, face);
        const _: () = assert!(FACE == 28 && size_of::<abi::LogicalFont>() == 92);
        let size = if ansi { FACE + 32 } else { size_of::<abi::LogicalFont>() };
        if output.is_null() {
            return size as i32;
        }
        if count <= 0 {
            return 0;
        }
        let bytes = size.min(count as usize);
        let prefix = if ansi { bytes.min(FACE) } else { bytes };
        unsafe { core::ptr::copy_nonoverlapping((&raw const font).cast::<u8>(), output.cast(), prefix) };
        if ansi {
            for (i, ch) in font.face.iter().take(bytes - prefix).enumerate() {
                let b = nls::codepage::encode_scalar(char::from_u32(*ch as u32).unwrap_or('?'));
                unsafe { output.cast::<u8>().add(FACE + i).write(b) };
            }
        }
        return bytes as i32;
    }
    let Ok(color) = u32::try_from(native(abi::SOLID_BRUSH_COLOR, object as u64, 0, 0)) else {
        return fail(6);
    };
    let size = size_of::<LogBrush>();
    if !output.is_null() {
        if count == 0 {
            return 0;
        }
        let brush = LogBrush {
            style: 0,
            color,
            hatch: 0,
        };
        unsafe {
            core::ptr::copy_nonoverlapping(
                (&raw const brush).cast::<u8>(),
                output.cast(),
                size.min(count as usize),
            )
        }
    }
    size as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowRgn(window: Handle, region: Handle, redraw: i32) -> i32 {
    if unsafe { window_record(window) }.is_none() {
        return fail(1400);
    }
    if region != 0 {
        let Some(p) = (unsafe { object(region) }) else {
            return fail(6);
        };
        if unsafe { (*p).rects.len() } > 1 {
            return fail(50);
        }
    }
    let mut position = window::Position {
        window,
        after: 0,
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        flags: 0x37 | if redraw == 0 { 8 } else { 0 },
    };
    unsafe { SendMessageW(window, 0x46, 0, (&raw mut position) as isize) };
    // A callback may destroy the window or delete the proposed region.
    let rect = if region == 0 {
        None
    } else {
        let Some(p) = (unsafe { object(region) }) else {
            return fail(6);
        };
        let rectangles = unsafe { &(*p).rects };
        if rectangles.len() > 1 {
            return fail(50);
        }
        Some(rectangles.first().copied().unwrap_or_default())
    };
    let addr = rect.as_ref().map_or(0, |r| r as *const Rect as u64);
    if native(
        abi::WINDOW_REGION,
        window as u64,
        addr,
        u64::from(redraw != 0),
    ) != 1
    {
        return fail(1400);
    }
    // The session now owns the shape independently of the caller's slot.
    if region != 0 {
        unsafe { delete(region) };
    }
    unsafe { SendMessageW(window, 0x47, 0, (&raw mut position) as isize) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowRgnBox(window: Handle, out: *mut Rect) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    let mut r = Rect::default();
    if native(abi::WINDOW_REGION, window as u64, (&raw mut r) as u64, 2) != 1 {
        return 0;
    }
    unsafe { out.write(r) };
    if r.left >= r.right || r.top >= r.bottom { 1 } else { 2 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowRgn(window: Handle, region: Handle) -> i32 {
    let Some(p) = (unsafe { object(region) }) else {
        return fail(6);
    };
    let mut r = Rect::default();
    if native(abi::WINDOW_REGION, window as u64, (&raw mut r) as u64, 2) != 1 {
        return 0;
    }
    match rectangle(r) {
        Ok(rects) => {
            let code = kind(&rects);
            unsafe { (*p).rects = rects };
            code
        }
        Err(e) => fail(e),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InvalidateRgn(window: Handle, region: Handle, erase: i32) -> i32 {
    if region == 0 {
        return unsafe { crate::InvalidateRect(window, core::ptr::null(), erase) };
    }
    let rects = match unsafe { snapshot(region) } {
        Ok(rects) => rects,
        Err(e) => return fail(e),
    };
    for rect in rects {
        if unsafe { crate::InvalidateRect(window, &rect, erase) } == 0 {
            return 0;
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetObjectA(object: Handle, count: i32, output: *mut c_void) -> i32 {
    unsafe { get_object(object, count, output, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RectInRegion(id: Handle, rect: *const Rect) -> i32 {
    let Some(r) = (unsafe { rect.as_ref() }) else {
        return fail(87);
    };
    let Some(region) = (unsafe { object(id) }) else {
        return fail(6);
    };
    let (left, right) = (r.left.min(r.right), r.left.max(r.right));
    let (top, bottom) = (r.top.min(r.bottom), r.top.max(r.bottom));
    unsafe { &*region }
        .rects
        .iter()
        .any(|b| b.left.max(left) < b.right.min(right) && b.top.max(top) < b.bottom.min(bottom))
        as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreatePolygonRgn(
    points: *const Point,
    count: i32,
    mode: i32,
) -> Handle {
    unsafe { CreatePolyPolygonRgn(points, &count, 1, mode) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FrameRgn(
    dc: Handle,
    region: Handle,
    brush: Handle,
    width: i32,
    height: i32,
) -> i32 {
    if width <= 0 || height <= 0 {
        return fail(87);
    }
    if unsafe { GetCurrentObject(dc, 6) } == 0 {
        return fail(6);
    }
    let source = match unsafe { snapshot(region) } {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    if source.len() > 1 {
        return fail(50);
    }
    let Some(r) = source.first() else {
        return 1;
    };
    let inner = Rect {
        left: r.left.saturating_add(width),
        top: r.top.saturating_add(height),
        right: r.right.saturating_sub(width),
        bottom: r.bottom.saturating_sub(height),
    };
    if inner.left >= inner.right || inner.top >= inner.bottom {
        return unsafe { FillRect(dc, r, brush) };
    }
    let frame = match combine(&source, &[inner], 4) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    for rect in frame {
        if unsafe { FillRect(dc, &rect, brush) } == 0 {
            return 0;
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PtInRegion(region: Handle, x: i32, y: i32) -> i32 {
    let Some(p) = (unsafe { object(region) }) else {
        return fail(6);
    };
    i32::from(
        unsafe { &(*p).rects }
            .iter()
            .any(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom),
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtCreateRegion(
    matrix: *const f32,
    bytes: u32,
    data: *const u8,
) -> Handle {
    if data.is_null() || bytes < 32 {
        return fail(87) as Handle;
    }
    if !matrix.is_null()
        && unsafe { matrix.cast::<[f32; 6]>().read_unaligned() } != [1., 0., 0., 1., 0., 0.]
    {
        return fail(50) as Handle;
    }
    let h = unsafe { data.cast::<RegionHeader>().read_unaligned() };
    if h.size != 32 || h.kind != 1 || h.count > (bytes - 32) / 16 || h.count as usize > LIMIT {
        return fail(87) as Handle;
    }
    let mut rects = Vec::new();
    if rects.try_reserve_exact(h.count as usize).is_err() {
        return fail(8) as Handle;
    }
    for i in 0..h.count as usize {
        let r = unsafe { data.add(32 + i * 16).cast::<Rect>().read_unaligned() };
        if ![r.left, r.right, r.top, r.bottom]
            .into_iter()
            .all(coordinate)
        {
            return fail(87) as Handle;
        }
        if r.left < r.right && r.top < r.bottom {
            rects.push(r)
        }
    }
    unsafe { insert(combine(&rects, &[], 2)) }
}
pub(super) fn rounded(r: Rect, w: i32, h: i32) -> Result<Vec<Rect>, u32> {
    let (left, right) = (r.left.min(r.right), r.left.max(r.right));
    let (top, bottom) = (r.top.min(r.bottom), r.top.max(r.bottom));
    if ![left, right, top, bottom].into_iter().all(coordinate) {
        return Err(87);
    }
    if left == right || top == bottom {
        return Ok(Vec::new());
    }
    let width = i64::from(w.saturating_abs().min(right - left));
    let height = i64::from(h.saturating_abs().min(bottom - top));
    if width < 2 || height < 2 {
        return combine(
            &[Rect {
                left,
                right,
                top,
                bottom,
            }],
            &[],
            5,
        );
    }
    if height > 8192 || width > 8192 {
        return Err(8);
    }
    let mut bands = Bands::default();
    let mut y = top;
    while y < bottom {
        let dy = (height - 1 - 2 * i64::from((y - top).min(bottom - 1 - y))).max(0);
        let span = (width * width * (height * height - dy * dy)).isqrt() / height;
        let inset = ((width - span) / 2) as i32;
        let end = if dy == 0 {
            (bottom - height as i32 / 2).max(y + 1)
        } else {
            y + 1
        };
        bands.emit(
            y,
            end,
            &mut [(left + inset, 1, 0), (right - inset, -1, 0)],
            |a, _| a > 0,
        )?;
        y = end
    }
    Ok(bands.out)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateRoundRectRgn(
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    w: i32,
    h: i32,
) -> Handle {
    unsafe {
        insert(rounded(
            Rect {
                left,
                top,
                right,
                bottom,
            },
            w,
            h,
        ))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateEllipticRgn(
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> Handle {
    unsafe {
        CreateRoundRectRgn(
            left,
            top,
            right,
            bottom,
            right.saturating_sub(left),
            bottom.saturating_sub(top),
        )
    }
}
