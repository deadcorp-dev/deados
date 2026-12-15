//! GDI selection, indexed colors and clipping on window and memory DCs.
use super::bits::rgb;
use super::*;
use deados_bindings::PaletteEntry;

const STOCK: Handle = 0x64000000;
pub(crate) fn stock(index: i32) -> Option<Handle> {
    matches!(index, 0..=8 | 15).then_some(STOCK.wrapping_add(index as usize))
}
pub(super) enum Tool {
    Pen(Option<u32>),
    Pattern(usize, Vec<u32>),
    Palette(Vec<PaletteEntry>),
}
struct PaintClip {
    update: Vec<Rect>,
    selected: Option<Vec<Rect>>,
}

pub(super) struct Style {
    pub(super) dc: Handle,
    pen: Handle,
    brush: Handle,
    palette: Handle,
    realized: Vec<u32>,
    origin: Point,
    pub(super) position: Point,
    pub(super) align: u32,
    pub(super) clip: Option<Vec<Rect>>,
    paint: Option<PaintClip>,
    graphics_mode: i32,
}
impl Table {
    fn add_tool(&mut self, tool: Tool) -> Result<Handle, u32> {
        if self.tools.len() >= 256 {
            return Err(8);
        }
        self.tools.try_reserve(1).map_err(|_| 8u32)?;
        let h = self.id()?;
        self.tools.push((h, tool));
        Ok(h)
    }
    fn tool(&self, id: Handle) -> Option<&Tool> {
        self.tools.iter().find(|t| t.0 == id).map(|t| &t.1)
    }
    pub(super) fn style(&mut self, dc: Handle) -> Result<&mut Style, u32> {
        if local(dc) {
            self.dc(dc)?;
        } else if !valid(dc) {
            return Err(6);
        }
        if let Some(i) = self.styles.iter().position(|v| v.dc == dc) {
            return Ok(&mut self.styles[i]);
        }
        if self.styles.len() >= 128 {
            self.styles.retain(|v| local(v.dc) || valid(v.dc));
            if self.styles.len() >= 128 {
                return Err(8);
            }
        }
        self.styles.try_reserve(1).map_err(|_| 8u32)?;
        self.styles.push(Style {
            dc,
            pen: STOCK + 7,
            brush: STOCK,
            palette: STOCK + 15,
            realized: Vec::new(),
            origin: Point::default(),
            position: Point::default(),
            align: 0,
            clip: None,
            paint: None,
            graphics_mode: 1,
        });
        Ok(self.styles.last_mut().unwrap())
    }
    pub(super) fn allowed(&self, dc: Handle, x: i32, y: i32) -> bool {
        self.styles
            .iter()
            .find(|s| s.dc == dc)
            .and_then(|s| s.clip.as_ref())
            .is_none_or(|clip| inside(clip, x, y))
    }
}
fn inside(clip: &[Rect], x: i32, y: i32) -> bool {
    clip.iter()
        .any(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
}
pub(crate) fn release_style(dc: Handle) {
    access(|t| {
        t.styles.retain(|s| s.dc != dc);
        Ok(())
    })
}
pub(crate) fn selected(dc: Handle, kind: u32) -> Handle {
    access(|t| {
        let s = t.style(dc)?;
        Ok(match kind {
            1 => s.pen,
            2 => s.brush,
            _ => s.palette,
        })
    })
}
fn solid(h: Handle) -> Option<u32> {
    if let Some(i @ 0..=4) = h.checked_sub(STOCK) {
        return Some([0xffffff, 0xc0c0c0, 0x808080, 0x404040, 0][i]);
    }
    if (0x80000000..=0x800000ff).contains(&h) {
        return Some(unsafe { GetSysColor((h & 255) as i32) });
    }
    if local(h) || h == 0 {
        return None;
    }
    u32::try_from(native(abi::SOLID_BRUSH_COLOR, h as u64, 1, 0)).ok()
}
pub(crate) fn select_tool(dc: Handle, h: Handle) -> Option<Handle> {
    access(|t| {
        let pen = match (h.checked_sub(STOCK), t.tool(h)) {
            (Some(6..=8), _) | (_, Some(Tool::Pen(_))) => true,
            (Some(0..=5), _) | (_, Some(Tool::Pattern(..))) => false,
            _ if solid(h).is_some() => false,
            _ => return Ok(None),
        };
        let s = t.style(dc)?;
        let p = if pen { &mut s.pen } else { &mut s.brush };
        Ok(Some(core::mem::replace(p, h)))
    })
}
pub(crate) fn delete_tool(h: Handle) -> Option<i32> {
    if (STOCK..=STOCK + 15).contains(&h) {
        return Some(0);
    }
    access(|t| {
        if t.styles
            .iter()
            .any(|s| s.pen == h || s.brush == h || s.palette == h)
        {
            return Ok(Some(0));
        }
        let Some(i) = t.tools.iter().position(|e| e.0 == h) else {
            return Ok(None);
        };
        t.tools.swap_remove(i);
        Ok(Some(1))
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreatePen(style: i32, width: i32, color: u32) -> Handle {
    if !matches!(style, 0 | 5) || !matches!(width, 0 | 1) || color > 0xffffff {
        return error(50);
    }
    access(|t| t.add_tool(Tool::Pen((style == 0).then_some(color))))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreatePatternBrush(bitmap: Handle) -> Handle {
    access(|t| {
        let b = t.image(bitmap)?;
        if b.depth == 1 {
            return Err(50);
        }
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(b.width * b.height)
            .map_err(|_| 8u32)?;
        let width = b.width;
        for y in 0..b.height {
            for x in 0..b.width {
                pixels.push(b.read(x, y) & 0xffffff);
            }
        }
        t.add_tool(Tool::Pattern(width, pixels))
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreatePalette(palette: *const deados_bindings::LogPalette) -> Handle {
    let Some(p) = (unsafe { palette.as_ref() }) else {
        return error(87);
    };
    if p.version != 0x300 || !(1..=256).contains(&p.count) {
        return error(87);
    }
    let entries = unsafe {
        core::slice::from_raw_parts(
            palette.cast::<u8>().add(4).cast::<PaletteEntry>(),
            p.count as usize,
        )
    };
    if entries.iter().any(|q| q.flags != 0) {
        return error(50);
    }
    access(|t| {
        let mut copy = Vec::new();
        copy.try_reserve_exact(entries.len()).map_err(|_| 8u32)?;
        copy.extend_from_slice(entries);
        t.add_tool(Tool::Palette(copy))
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SelectPalette(
    dc: Handle,
    palette: Handle,
    background: i32,
) -> Handle {
    let _ = background;
    access(|t| {
        if palette != STOCK + 15 && !matches!(t.tool(palette), Some(Tool::Palette(_))) {
            return Err(6);
        }
        let s = t.style(dc)?;
        s.realized.clear();
        Ok(core::mem::replace(&mut s.palette, palette))
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RealizePalette(dc: Handle) -> u32 {
    if !valid(dc) {
        unsafe { SetLastError(6) };
        return u32::MAX;
    }
    // On a true-color display the mapping is directly to RGB, even
    // when an indexed DIB is selected. Its own color table is unchanged.
    let mut result = u32::MAX;
    access(|t| {
        let id = t.style(dc)?.palette;
        let mut mapped = Vec::new();
        if let Some(Tool::Palette(entries)) = t.tool(id) {
            mapped.try_reserve_exact(entries.len()).map_err(|_| 8u32)?;
            mapped.extend(
                entries
                    .iter()
                    .map(|p| u32::from_le_bytes([p.red, p.green, p.blue, 0])),
            );
        }
        t.style(dc)?.realized = mapped;
        result = 0;
        Ok(())
    });
    result
}
pub(crate) fn resolve_pixel(dc: Handle, x: i32, y: i32, value: u32) -> Option<u32> {
    access(|t| {
        if !t.allowed(dc, x, y) {
            return Ok(None);
        }
        if value >> 24 != 1 {
            return Ok(Some(value));
        }
        let index = (value & 0xffff) as usize;
        let s = t.style(dc)?;
        if let Some(&v) = s.realized.get(index) {
            return Ok(Some(v));
        }
        let id = s.palette;
        let Some(Tool::Palette(entries)) = t.tool(id) else {
            return Err(87);
        };
        Ok(entries
            .get(index)
            .map(|p| u32::from_le_bytes([p.red, p.green, p.blue, 0])))
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UpdateColors(dc: Handle) -> i32 {
    // UpdateColors requires a change in a physical palette. The installed
    // display exposes no RC_PALETTE, including through compatible DCs.
    if !valid(dc) {
        return error(6);
    }
    error(50)
}
fn move_point(dc: Handle, x: i32, y: i32, old: *mut Point, brush: bool) -> i32 {
    access(|t| {
        let s = t.style(dc)?;
        let p = if brush {
            &mut s.origin
        } else {
            &mut s.position
        };
        if !old.is_null() {
            unsafe {
                old.write(*p);
            }
        }
        *p = Point { x, y };
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetBrushOrgEx(dc: Handle, x: i32, y: i32, old: *mut Point) -> i32 {
    move_point(dc, x, y, old, true)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MoveToEx(dc: Handle, x: i32, y: i32, old: *mut Point) -> i32 {
    move_point(dc, x, y, old, false)
}

// XFORM contains six consecutive FLOAT values. Only identity coordinates
// are implemented across all raster paths. Reject other transforms before
// changing state, including multiplication by a non-identity matrix.
type Transform = [f32; 6];
const IDENTITY: Transform = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
const _: () = assert!(size_of::<Transform>() == 24 && align_of::<Transform>() == 4);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetGraphicsMode(dc: Handle) -> i32 {
    access(|t| Ok(t.style(dc)?.graphics_mode))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetGraphicsMode(dc: Handle, mode: i32) -> i32 {
    if !matches!(mode, 1 | 2) {
        return error(87);
    }
    access(|t| Ok(core::mem::replace(&mut t.style(dc)?.graphics_mode, mode)))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWorldTransform(dc: Handle, out: *mut Transform) -> i32 {
    if out.is_null() {
        return error(87);
    }
    access(|t| {
        t.style(dc)?;
        unsafe { out.write(IDENTITY) };
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWorldTransform(dc: Handle, matrix: *const Transform) -> i32 {
    unsafe { ModifyWorldTransform(dc, matrix, 2) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ModifyWorldTransform(
    dc: Handle,
    matrix: *const Transform,
    mode: u32,
) -> i32 {
    access(|t| {
        if t.style(dc)?.graphics_mode != 2 || !matches!(mode, 1..=3) {
            return Err(87);
        }
        if mode != 1 {
            if matrix.is_null() {
                return Err(87);
            }
            if unsafe { matrix.read() } != IDENTITY {
                return Err(50);
            }
        }
        Ok(1)
    })
}

fn visible(update: &[Rect], selected: Option<&[Rect]>) -> Result<Vec<Rect>, u32> {
    match selected {
        Some(clip) => regions::combine(update, clip, 1),
        None => regions::combine(update, &[], 5),
    }
}

// A paint region limits drawing without replacing the application's selected
// region. In particular a private DC survives EndPaint with its selections.
pub(crate) fn begin_clip(dc: Handle, update: Vec<Rect>) -> bool {
    access(|t| {
        let s = t.style(dc)?;
        if s.paint.is_some() {
            return Err(170);
        }
        let effective = visible(&update, s.clip.as_deref())?;
        let selected = s.clip.replace(effective);
        s.paint = Some(PaintClip { update, selected });
        Ok(true)
    })
}
pub(crate) fn end_clip(dc: Handle) {
    access(|t| {
        if let Some(s) = t.styles.iter_mut().find(|s| s.dc == dc)
            && let Some(paint) = s.paint.take()
        {
            s.clip = paint.selected;
        }
        Ok(())
    })
}

pub(crate) fn set_clip(dc: Handle, region: Option<Vec<Rect>>, mode: i32) -> i32 {
    access(|t| {
        let s = t.style(dc)?;
        let prior = match &s.paint {
            Some(paint) => &paint.selected,
            None => &s.clip,
        };
        let selected = if mode == 5 {
            region
        } else {
            let other = region.as_deref().ok_or(6u32)?;
            Some(if let Some(prev) = prior.as_ref() {
                regions::combine(prev, other, mode)?
            } else if mode == 1 {
                region.unwrap()
            } else {
                return Err(50);
            })
        };
        if let Some(paint) = &mut s.paint {
            s.clip = Some(visible(&paint.update, selected.as_deref())?);
            paint.selected = selected;
        } else {
            s.clip = selected;
        }
        Ok(s.clip.as_deref().map_or(2, regions::kind))
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IntersectClipRect(
    dc: Handle,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> i32 {
    let r = Rect {
        left,
        top,
        right,
        bottom,
    };
    let rects = if left >= right || top >= bottom {
        Vec::new()
    } else {
        match regions::rectangle(r) {
            Ok(v) => v,
            Err(e) => return error(e),
        }
    };
    set_clip(dc, Some(rects), 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SelectClipRgn(dc: Handle, region: Handle) -> i32 {
    unsafe { ExtSelectClipRgn(dc, region, 5) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClipRgn(dc: Handle, region: Handle) -> i32 {
    access(|t| {
        let s = t.style(dc)?;
        let selected = match &s.paint {
            Some(paint) => &paint.selected,
            None => &s.clip,
        };
        let Some(bands) = selected else { return Ok(Some(0)) };
        unsafe { regions::assign(region, bands)? };
        Ok(Some(1))
    }).unwrap_or(-1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClipBox(dc: Handle, out: *mut Rect) -> i32 {
    if out.is_null() {
        return error(87);
    }
    access(|t| {
        let mut extent = Rect::default();
        if local(dc) {
            let image = t.surface(dc)?;
            extent.right = image.width as i32;
            extent.bottom = image.height as i32;
        } else {
            let window = unsafe { WindowFromDC(dc) };
            if window == 0 || unsafe { GetClientRect(window, &mut extent) } == 0 {
                return Err(6);
            }
        }
        let visible = match t.style(dc)?.clip.as_deref() {
            Some(clip) => regions::combine(clip, &[extent], 1)?,
            None => regions::rectangle(extent)?,
        };
        unsafe { out.write(regions::bounds(&visible)) };
        Ok(regions::kind(&visible))
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtSelectClipRgn(dc: Handle, region: Handle, mode: i32) -> i32 {
    if !(1..=5).contains(&mode) {
        return error(87);
    }
    if region == 0 && mode == 5 {
        return set_clip(dc, None, 5);
    }
    match unsafe { regions::snapshot(region) } {
        Ok(v) => set_clip(dc, Some(v), mode),
        Err(e) => error(e),
    }
}

enum Ink<'a> {
    Color(u32),
    WindowBrush(Handle, u32),
    Pattern(usize, &'a [u32], Point),
    None,
}
impl Ink<'_> {
    fn sample(&self, x: i32, y: i32) -> u32 {
        match self {
            Ink::Color(c) | Ink::WindowBrush(_, c) => *c,
            Ink::Pattern(w, p, org) => {
                let u = x.wrapping_sub(org.x).rem_euclid(*w as i32) as usize;
                let v = y.wrapping_sub(org.y).rem_euclid((p.len() / w) as i32) as usize;
                p[v * w + u]
            }
            Ink::None => 0,
        }
    }
}
fn brush(tools: &[(Handle, Tool)], id: Handle, origin: Point) -> Result<Ink<'_>, u32> {
    if id == STOCK + 5 {
        return Ok(Ink::None);
    }
    if let Some((_, Tool::Pattern(w, data))) = tools.iter().find(|t| t.0 == id) {
        return Ok(Ink::Pattern(*w, data, origin));
    }
    let color = rgb(solid(id).ok_or(6u32)?);
    if (STOCK..=STOCK + 4).contains(&id) || id > u32::MAX as usize {
        Ok(Ink::Color(color))
    } else {
        Ok(Ink::WindowBrush(id, color))
    }
}
fn stroke(tools: &[(Handle, Tool)], id: Handle) -> Result<Ink<'_>, u32> {
    let value = match id.checked_sub(STOCK) {
        Some(6) => Some(0xffffff),
        Some(7) => Some(0),
        Some(8) => None,
        _ => match tools.iter().find(|t| t.0 == id) {
            Some((_, Tool::Pen(c))) => *c,
            _ => return Err(6),
        },
    };
    Ok(value.map_or(Ink::None, |c| Ink::Color(rgb(c))))
}

struct Target<'a> {
    dc: Handle,
    image: Option<&'a mut Image>,
    clip: Option<&'a [Rect]>,
}
impl Target<'_> {
    fn paint(&mut self, rect: Rect, ink: &Ink<'_>) -> Result<(), u32> {
        if matches!(ink, Ink::None) {
            return Ok(());
        }
        if rect.left >= rect.right || rect.top >= rect.bottom {
            return Ok(());
        }
        let w = rect.right.abs_diff(rect.left);
        let h = rect.bottom.abs_diff(rect.top);
        if w > 8192 || h > 8192 || w as usize * h as usize > MAX_PIXELS {
            return Err(87);
        }
        let mut row = Vec::new();
        if self.image.is_none() && !matches!(ink, Ink::WindowBrush(..)) {
            row.try_reserve_exact(w as usize).map_err(|_| 8u32)?;
        }
        for r in self.clip.unwrap_or(core::slice::from_ref(&rect)) {
            let mut left = r.left.max(rect.left);
            let mut right = r.right.min(rect.right);
            let mut top = r.top.max(rect.top);
            let mut bottom = r.bottom.min(rect.bottom);
            if let Some(b) = self.image.as_ref() {
                left = left.max(0);
                top = top.max(0);
                right = right.min(b.width as i32);
                bottom = bottom.min(b.height as i32);
            }
            if left >= right || top >= bottom {
                continue;
            }
            // The window DC owner already supports solid rectangles. Keep
            // the effective paint/region clip here and submit each band
            // once instead of assembling and uploading every scanline.
            if self.image.is_none()
                && let Ink::WindowBrush(brush, _) = ink
            {
                if !fill_window(
                    self.dc,
                    Rect {
                        left,
                        top,
                        right,
                        bottom,
                    },
                    *brush,
                ) {
                    return Err(87);
                }
                continue;
            }
            for y in top..bottom {
                if let Some(b) = self.image.as_deref_mut() {
                    for x in left..right {
                        b.write(x as usize, y as usize, ink.sample(x, y));
                    }
                } else {
                    row.clear();
                    row.extend((left..right).map(|x| ink.sample(x, y)));
                    // Window DC upload uses the kernel's client bounds.
                    if unsafe { dib(self.dc, left, y, row.len(), 1, &row) } == 0 {
                        return Err(87);
                    }
                }
            }
        }
        Ok(())
    }
}
impl Table {
    fn with_target(
        &mut self,
        dc: Handle,
        f: impl FnOnce(&mut Target<'_>, &mut Style, &[(Handle, Tool)]) -> Result<(), u32>,
    ) -> Result<i32, u32> {
        self.style(dc)?;
        let image = if local(dc) {
            let h = self.dc(dc)?.selected;
            Some(
                self.images
                    .iter_mut()
                    .flatten()
                    .find(|b| b.handle == h)
                    .ok_or(6u32)?,
            )
        } else {
            None
        };
        let s = self.styles.iter_mut().find(|s| s.dc == dc).unwrap();
        let clip = s.clip.take();
        let mut target = Target {
            dc,
            image,
            clip: clip.as_deref(),
        };
        let result = f(&mut target, s, &self.tools);
        s.clip = clip;
        result.map(|_| 1)
    }
}
pub(crate) fn fill(dc: Handle, rect: Rect, id: Handle) -> Option<i32> {
    let mut handled = local(dc) || local(id) || (STOCK..=STOCK + 5).contains(&id);
    let status = access(|t| {
        handled |= t.styles.iter().any(|s| s.dc == dc && s.clip.is_some());
        if !handled {
            return Ok(0);
        }
        t.with_target(dc, |dest, s, tools| {
            dest.paint(rect, &brush(tools, id, s.origin)?)
        })
    });
    handled.then_some(status)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Rectangle(
    dc: Handle,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> i32 {
    let (left, right) = (left.min(right), left.max(right));
    let (top, bottom) = (top.min(bottom), top.max(bottom));
    if left == right || top == bottom {
        return i32::from(valid(dc));
    }
    access(|t| {
        t.with_target(dc, |dest, s, tools| {
            let pen = stroke(tools, s.pen)?;
            let fill = brush(tools, s.brush, s.origin)?;
            if matches!(pen, Ink::None) {
                return dest.paint(
                    Rect {
                        left,
                        top,
                        right,
                        bottom,
                    },
                    &fill,
                );
            }
            dest.paint(
                Rect {
                    left: left + 1,
                    top: top + 1,
                    right: right - 1,
                    bottom: bottom - 1,
                },
                &fill,
            )?;
            for r in [
                Rect {
                    left,
                    top,
                    right,
                    bottom: top + 1,
                },
                Rect {
                    left,
                    top: bottom - 1,
                    right,
                    bottom,
                },
                Rect {
                    left,
                    top,
                    right: left + 1,
                    bottom,
                },
                Rect {
                    left: right - 1,
                    top,
                    right,
                    bottom,
                },
            ] {
                dest.paint(r, &pen)?;
            }
            Ok(())
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LineTo(dc: Handle, x: i32, y: i32) -> i32 {
    access(|t| {
        t.with_target(dc, |dest, s, tools| {
            let ink = stroke(tools, s.pen)?;
            let (mut a, mut b) = (s.position.x, s.position.y);
            if a.abs_diff(x) > 32768 || b.abs_diff(y) > 32768 || [x, y, a, b].contains(&i32::MAX) {
                return Err(87);
            }
            let (dx, dy) = ((x - a).abs(), -(y - b).abs());
            let mut residual = dx + dy;
            while a != x || b != y {
                dest.paint(
                    Rect {
                        left: a,
                        top: b,
                        right: a + 1,
                        bottom: b + 1,
                    },
                    &ink,
                )?;
                let twice = 2 * residual;
                if twice >= dy {
                    residual += dy;
                    a += if a < x { 1 } else { -1 };
                }
                if twice <= dx {
                    residual += dx;
                    b += if b < y { 1 } else { -1 };
                }
            }
            s.position = Point { x, y };
            Ok(())
        })
    })
}
