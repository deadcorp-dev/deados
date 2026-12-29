//! GDI selection, indexed colors and clipping on window and memory DCs.
use super::bits::rgb;
use super::*;
use deados_bindings::PaletteEntry;

const STOCK: Handle = 0x64000000;
pub(crate) fn stock(index: i32) -> Option<Handle> {
    matches!(index, 0..=8 | 15 | 18 | 19).then_some(STOCK.wrapping_add(index as usize))
}
pub(super) enum Tool {
    Pen(Option<u32>),
    Pattern(usize, Vec<u32>),
    Palette(Vec<PaletteEntry>),
}
mod paths;
struct PaintClip {
    update: Vec<Rect>,
    selected: Option<Vec<Rect>>,
}

pub(super) struct Style {
    pub(super) dc: Handle,
    pen: Handle,
    brush: Handle,
    dc_brush: u32,
    dc_pen: u32,
    pub(super) text: u32,
    pub(super) background: u32,
    palette: Handle,
    realized: Vec<u32>,
    origin: Point,
    pub(super) mapping: Mapping,
    pub(super) position: Point,
    pub(super) align: u32,
    pub(super) extra: i32,
    pub(super) clip: Option<Vec<Rect>>,
    paint: Option<PaintClip>,
    graphics_mode: i32,
    arc_direction: i32,
    poly_fill: i32,
    path: Option<paths::Path>,
    miter: f32,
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
            dc_brush: 0xffffff,
            dc_pen: 0,
            text: 0,
            background: 0xffffff,
            palette: STOCK + 15,
            realized: Vec::new(),
            origin: Point::default(),
            mapping: Mapping::default(),
            position: Point::default(),
            align: 0,
            extra: 0,
            clip: None,
            paint: None,
            graphics_mode: 1,
            arc_direction: 1,
            poly_fill: 1,
            path: None,
            miter: 10.0,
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
        t.saved.retain(|(_, s)| s.dc != dc);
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
            (Some(6..=8 | 19), _) | (_, Some(Tool::Pen(_))) => true,
            (Some(0..=5 | 18), _) | (_, Some(Tool::Pattern(..))) => false,
            _ if solid(h).is_some() => false,
            _ => return Ok(None),
        };
        let s = t.style(dc)?;
        let p = if pen { &mut s.pen } else { &mut s.brush };
        Ok(Some(core::mem::replace(p, h)))
    })
}
pub(crate) fn delete_tool(h: Handle) -> Option<i32> {
    if (STOCK..=STOCK + 19).contains(&h) {
        return Some(0);
    }
    access(|t| {
        if t.dc.iter().flatten().any(|d| d.font == h)
            || t.saved.iter().any(|(d, _)| d.font() == h)
            || t.styles
                .iter()
                .chain(t.saved.iter().map(|(_, style)| style))
                .any(|s| s.pen == h || s.brush == h || s.palette == h)
        {
            return Ok(Some(0));
        }
        if let Some(i) = t.fonts.iter().position(|f| f.0 == h) {
            if native(abi::DELETE_OBJECT, h as u64, 0, 0) == u64::MAX {
                return Ok(Some(0));
            }
            t.fonts.swap_remove(i);
            return Ok(Some(1));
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
pub unsafe extern "system" fn UnrealizeObject(object: Handle) -> i32 {
    match unsafe { GetObjectType(object) } {
        // Brush origins belong to the DC, not the brush.
        2 => 1,
        5 => access(|t| {
            for style in t.styles.iter_mut().chain(t.saved.iter_mut().map(|s| &mut s.1)) {
                if style.palette == object {
                    style.realized.clear();
                }
            }
            Ok(1)
        }),
        _ => error(6),
    }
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
        if !brush && let Some(path) = s.path.as_mut().filter(|p| p.open) {
            path.separate = true;
        }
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
    access(|t| apply_clip(t, dc, region, mode))
}
fn apply_clip(t: &mut Table, dc: Handle, region: Option<Vec<Rect>>, mode: i32) -> Result<i32, u32> {
    let extent = if mode == 4 {
        Some(surface_bounds(t, dc)?)
    } else {
        None
    };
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
        } else if let Some(extent) = extent {
            regions::combine(&[extent], other, mode)?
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
        match regions::rectangle(mapping(dc).rect(r)) {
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
        let Some(bands) = selected else {
            return Ok(Some(0));
        };
        unsafe { regions::assign(region, bands)? };
        Ok(Some(1))
    })
    .unwrap_or(-1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClipBox(dc: Handle, out: *mut Rect) -> i32 {
    if out.is_null() {
        return error(87);
    }
    access(|t| {
        let extent = surface_bounds(t, dc)?;
        let (bounds, kind) = match t.style(dc)?.clip.as_deref() {
            None => {
                if extent.left < extent.right && extent.top < extent.bottom {
                    (extent, 2)
                } else {
                    (Rect::default(), 1)
                }
            }
            Some([]) => (Rect::default(), 1),
            Some(&[c]) => {
                let r = Rect {
                    left: extent.left.max(c.left),
                    top: extent.top.max(c.top),
                    right: extent.right.min(c.right),
                    bottom: extent.bottom.min(c.bottom),
                };
                if r.left < r.right && r.top < r.bottom {
                    (r, 2)
                } else {
                    (Rect::default(), 1)
                }
            }
            Some(clip) => {
                let visible = regions::combine(clip, &[extent], 1)?;
                (regions::bounds(&visible), regions::kind(&visible))
            }
        };
        let bounds = if kind != 1 {
            t.style(dc)?.mapping.inverse().rect(bounds)
        } else {
            bounds
        };
        unsafe { out.write(bounds) };
        Ok(kind)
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
fn brush(
    tools: &[(Handle, Tool)],
    id: Handle,
    origin: Point,
    dc_brush: u32,
) -> Result<Ink<'_>, u32> {
    if id == STOCK + 18 {
        return Ok(Ink::Color(rgb(dc_brush)));
    }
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
fn stroke(tools: &[(Handle, Tool)], id: Handle, dc_pen: u32) -> Result<Ink<'_>, u32> {
    let value = match id.checked_sub(STOCK) {
        Some(6) => Some(0xffffff),
        Some(7) => Some(0),
        Some(8) => None,
        Some(19) => Some(dc_pen),
        _ => match tools.iter().find(|t| t.0 == id) {
            Some((_, Tool::Pen(c))) => *c,
            _ => return Err(6),
        },
    };
    Ok(value.map_or(Ink::None, |c| Ink::Color(rgb(c))))
}

struct Target<'a> {
    mapping: Mapping,
    dc: Handle,
    image: Option<&'a mut Image>,
    clip: Option<&'a [Rect]>,
}
impl Target<'_> {
    // Both entry points use a one-unit outline. FrameRect also admits
    // equal endpoints. On build 26100 the two vertical strips then span
    // the interval between top + 1 and bottom - 1 in either order.
    fn frame(&mut self, r: Rect, ink: &Ink<'_>) -> Result<(), u32> {
        let below = r.top.saturating_add(1);
        let above = r.bottom.saturating_sub(1);
        self.paint(Rect { bottom: below, ..r }, ink)?;
        if above != r.top {
            self.paint(Rect { top: above, ..r }, ink)?;
        }
        let sides = Rect {
            top: below.min(above),
            bottom: below.max(above),
            ..r
        };
        self.paint(
            Rect {
                right: r.left.saturating_add(1),
                ..sides
            },
            ink,
        )?;
        let left = r.right.saturating_sub(1);
        if left != r.left {
            self.paint(Rect { left, ..sides }, ink)?;
        }
        Ok(())
    }

    fn paint(&mut self, rect: Rect, ink: &Ink<'_>) -> Result<(), u32> {
        let rect = self.mapping.rect(rect);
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
        let mut band = Vec::new();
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
            let cols = (right - left) as usize;
            let rows = (bottom - top) as usize;
            if let Some(b) = self.image.as_deref_mut() {
                if b.depth == 32 {
                    match ink {
                        Ink::Color(c) | Ink::WindowBrush(_, c) => {
                            let ptr = b.pixel_ptr();
                            if cols == b.width {
                                let start_row = if b.top_down {
                                    top as usize
                                } else {
                                    b.height - bottom as usize
                                };
                                unsafe {
                                    core::slice::from_raw_parts_mut(
                                        ptr.add(start_row * b.width),
                                        cols * rows,
                                    )
                                    .fill(*c);
                                }
                            } else {
                                let x0 = left as usize;
                                for y in top..bottom {
                                    let off = b.row_words(y as usize) + x0;
                                    unsafe {
                                        core::slice::from_raw_parts_mut(ptr.add(off), cols)
                                            .fill(*c);
                                    }
                                }
                            }
                        }
                        Ink::Pattern(pw, pat, org) => {
                            let pw = *pw;
                            let ph = pat.len() / pw;
                            let ptr = b.pixel_ptr();
                            let x0 = left as usize;
                            let u0 = left.wrapping_sub(org.x).rem_euclid(pw as i32) as usize;
                            for y in top..bottom {
                                let v = y.wrapping_sub(org.y).rem_euclid(ph as i32) as usize;
                                let pat_row = &pat[v * pw..(v + 1) * pw];
                                let dst = unsafe {
                                    core::slice::from_raw_parts_mut(
                                        ptr.add(b.row_words(y as usize) + x0),
                                        cols,
                                    )
                                };
                                let mut done = 0;
                                let mut u = u0;
                                while done < cols {
                                    let chunk = (pw - u).min(cols - done);
                                    dst[done..done + chunk]
                                        .copy_from_slice(&pat_row[u..u + chunk]);
                                    done += chunk;
                                    u = 0;
                                }
                            }
                        }
                        Ink::None => {}
                    }
                    continue;
                }
                for y in top..bottom {
                    for x in left..right {
                        b.write(x as usize, y as usize, ink.sample(x, y));
                    }
                }
                continue;
            }

            // Window DC with non-WindowBrush ink (stock/DC brush or pattern):
            // batch multi-row bands instead of one BLIT syscall per scanline.
            match ink {
                Ink::Color(c) => {
                    const STACK_PIXELS: usize = 4096;
                    if cols * rows <= STACK_PIXELS {
                        let mut stack = [*c; STACK_PIXELS];
                        if upload_window(self.dc, left, top, cols, rows, &stack[..cols * rows])
                            == 0
                        {
                            return Err(87);
                        }
                        let _ = &mut stack;
                    } else {
                        let band_rows = (65536 / cols).clamp(1, rows);
                        let need = cols * band_rows;
                        if band.len() < need {
                            band.clear();
                            band.try_reserve_exact(need).map_err(|_| 8u32)?;
                            band.resize(need, *c);
                        } else {
                            band[..need].fill(*c);
                        }
                        let mut done = 0;
                        while done < rows {
                            let lines = band_rows.min(rows - done);
                            if upload_window(
                                self.dc,
                                left,
                                top + done as i32,
                                cols,
                                lines,
                                &band[..cols * lines],
                            ) == 0
                            {
                                return Err(87);
                            }
                            done += lines;
                        }
                    }
                }
                Ink::Pattern(pw, pat, org) => {
                    let pw = *pw;
                    let ph = pat.len() / pw;
                    let u0 = left.wrapping_sub(org.x).rem_euclid(pw as i32) as usize;
                    let band_rows = (65536 / cols).clamp(1, rows);
                    let need = cols * band_rows;
                    if band.len() < need {
                        band.clear();
                        band.try_reserve_exact(need).map_err(|_| 8u32)?;
                        band.resize(need, 0);
                    }
                    let mut done = 0;
                    while done < rows {
                        let lines = band_rows.min(rows - done);
                        for row_i in 0..lines {
                            let y = top + (done + row_i) as i32;
                            let v = y.wrapping_sub(org.y).rem_euclid(ph as i32) as usize;
                            let pat_row = &pat[v * pw..(v + 1) * pw];
                            let dst = &mut band[row_i * cols..(row_i + 1) * cols];
                            let mut filled = 0;
                            let mut u = u0;
                            while filled < cols {
                                let chunk = (pw - u).min(cols - filled);
                                dst[filled..filled + chunk]
                                    .copy_from_slice(&pat_row[u..u + chunk]);
                                filled += chunk;
                                u = 0;
                            }
                        }
                        if upload_window(
                            self.dc,
                            left,
                            top + done as i32,
                            cols,
                            lines,
                            &band[..cols * lines],
                        ) == 0
                        {
                            return Err(87);
                        }
                        done += lines;
                    }
                }
                Ink::WindowBrush(..) | Ink::None => {}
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
        if self.style(dc)?.path.as_ref().is_some_and(|p| p.open) {
            return Err(50);
        }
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
            mapping: s.mapping,
            dc,
            image,
            clip: clip.as_deref(),
        };
        let result = f(&mut target, s, &self.tools);
        s.clip = clip;
        result.map(|_| 1)
    }
}
// Use the same alternating XOR border as a window DC. Clipping must
// never introduce a new edge, and corners must be toggled only once.
pub(crate) fn focus_rect(dc: Handle, rect: Rect) -> i32 {
    access(|t| {
        t.with_target(dc, |dest, s, _| {
            let r = dest.mapping.rect(rect);
            let image = dest.image.as_mut().ok_or(6u32)?;
            let mask = rgb(s.background ^ s.text);
            let left = r.left.max(0);
            let right = r.right.min(image.width as i32);
            for y in r.top.max(0)..r.bottom.min(image.height as i32) {
                let mut toggle = |x: i32| {
                    if (x + y) & 1 != 0 && dest.clip.is_none_or(|clip| inside(clip, x, y)) {
                        let (x, y) = (x as usize, y as usize);
                        image.write(x, y, image.read(x, y) ^ mask);
                    }
                };
                if y == r.top || y + 1 == r.bottom {
                    for x in left..right {
                        toggle(x);
                    }
                } else if left < right {
                    if left == r.left {
                        toggle(left);
                    }
                    if right == r.right && right - 1 != r.left {
                        toggle(right - 1);
                    }
                }
            }
            Ok(())
        })
    })
}

pub(crate) fn fill(dc: Handle, rect: Rect, id: Handle) -> Option<i32> {
    // A null brush uses the current selection on Windows 11 build 26100.
    let mut handled =
        id == 0 || local(dc) || local(id) || id == STOCK + 18 || (STOCK..=STOCK + 5).contains(&id);
    let status = access(|t| {
        handled |= t.styles.iter().any(|s| {
            let d = s.mapping.offset();
            s.dc == dc && (s.clip.is_some() || d.x != 0 || d.y != 0)
        });
        if !handled {
            return Ok(0);
        }
        t.with_target(dc, |dest, s, tools| {
            dest.paint(
                rect,
                &brush(
                    tools,
                    if id == 0 { s.brush } else { id },
                    s.origin,
                    s.dc_brush,
                )?,
            )
        })
    });
    handled.then_some(status)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FrameRect(dc: Handle, rect: *const Rect, id: Handle) -> i32 {
    let Some(&r) = (unsafe { rect.as_ref() }) else {
        return error(87);
    };
    if r.right < r.left || r.bottom < r.top {
        return 0;
    }
    access(|t| {
        t.with_target(dc, |dest, s, tools| {
            let ink = brush(
                tools,
                if id == 0 { s.brush } else { id },
                s.origin,
                s.dc_brush,
            )?;
            dest.frame(r, &ink)
        })
    })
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
        if let Some(p) = t.style(dc)?.path.as_mut().filter(|p| p.open) {
            p.record(
                &[
                    Point { x: left, y: top },
                    Point {
                        x: right - 1,
                        y: top,
                    },
                    Point {
                        x: right - 1,
                        y: bottom - 1,
                    },
                    Point {
                        x: left,
                        y: bottom - 1,
                    },
                ],
                false,
                true,
            )?;
            return Ok(1);
        }
        t.with_target(dc, |dest, s, tools| {
            let pen = stroke(tools, s.pen, s.dc_pen)?;
            let fill = brush(tools, s.brush, s.origin, s.dc_brush)?;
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
            dest.frame(
                Rect {
                    left,
                    top,
                    right,
                    bottom,
                },
                &pen,
            )
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LineTo(dc: Handle, x: i32, y: i32) -> i32 {
    access(|t| {
        let s = t.style(dc)?;
        if let Some(p) = s.path.as_mut().filter(|p| p.open) {
            p.record(&[s.position, Point { x, y }], true, false)?;
            s.position = Point { x, y };
            return Ok(1);
        }
        t.with_target(dc, |dest, s, tools| {
            let ink = stroke(tools, s.pen, s.dc_pen)?;
            line(dest, s.position, Point { x, y }, &ink)?;
            s.position = Point { x, y };
            Ok(())
        })
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Ellipse(
    dc: Handle,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> i32 {
    let (w, h) = (left.abs_diff(right), top.abs_diff(bottom));
    if w == 0 || h == 0 {
        return i32::from(valid(dc));
    }
    if w > 8192 || h > 8192 || w as usize * h as usize > MAX_PIXELS {
        return error(87);
    }
    let (x, y) = (left.min(right), top.min(bottom));
    let (w, h) = (w as i32, h as i32);
    // Test pixel centers in doubled coordinates. A row is symmetric, so
    // find its first covered pixel with a bounded integer binary search.
    let inset = |row: i32| {
        if row < 0 || row >= h {
            return w;
        }
        let dy = i64::from(2 * row + 1 - h);
        let limit = (i64::from(h).pow(2) - dy * dy) * i64::from(w).pow(2);
        let (mut lo, mut hi) = (0, w / 2);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let dx = i64::from(w - 2 * mid - 1);
            if (dx * i64::from(h)).pow(2) <= limit {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        lo
    };
    access(|t| {
        t.with_target(dc, |dest, s, tools| {
            let pen = stroke(tools, s.pen, s.dc_pen)?;
            let fill = brush(tools, s.brush, s.origin, s.dc_brush)?;
            let mut previous = w;
            let mut edge = inset(0);
            for row in 0..h {
                let next = inset(row + 1);
                let span = |a, b| Rect {
                    left: x + a,
                    right: x + b,
                    top: y + row,
                    bottom: y + row + 1,
                };
                if matches!(pen, Ink::None) {
                    dest.paint(span(edge, w - edge), &fill)?;
                } else {
                    let inside = (edge + 1).max(previous).max(next);
                    if 2 * inside >= w {
                        dest.paint(span(edge, w - edge), &pen)?;
                    } else {
                        dest.paint(span(edge, inside), &pen)?;
                        dest.paint(span(inside, w - inside), &fill)?;
                        dest.paint(span(w - inside, w - edge), &pen)?;
                    }
                }
                previous = edge;
                edge = next;
            }
            Ok(())
        })
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPaletteEntries(
    id: Handle,
    start: u32,
    count: u32,
    out: *mut PaletteEntry,
) -> u32 {
    access(|t| {
        let Some(Tool::Palette(entries)) = t.tool(id) else {
            return Err(6);
        };
        if out.is_null() {
            return Ok(entries.len() as u32);
        }
        let Some(rest) = entries.get(start as usize..) else {
            return Ok(0);
        };
        let n = rest.len().min(count as usize);
        unsafe { core::ptr::copy_nonoverlapping(rest.as_ptr(), out, n) }
        Ok(n as u32)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetPaletteEntries(
    id: Handle,
    start: u32,
    count: u32,
    input: *const PaletteEntry,
) -> u32 {
    if input.is_null() {
        return error(87);
    }
    access(|t| {
        let Some((_, Tool::Palette(entries))) = t.tools.iter_mut().find(|(h, _)| *h == id) else {
            return Err(6);
        };
        let Some(rest) = entries.get_mut(start as usize..) else {
            return Ok(0);
        };
        let n = rest.len().min(count as usize);
        let source = unsafe { core::slice::from_raw_parts(input, n) };
        if source.iter().any(|entry| entry.flags != 0) {
            return Err(50);
        }
        rest[..n].copy_from_slice(source);
        for style in &mut t.styles {
            if style.palette == id {
                style.realized.clear()
            }
        }
        Ok(n as u32)
    })
}

pub(crate) fn memory_color(dc: Handle, background: bool, value: Option<u32>) -> u32 {
    access(|t| {
        let s = t.style(dc)?;
        let slot = if background {
            &mut s.background
        } else {
            &mut s.text
        };
        let old = *slot;
        if let Some(color) = value {
            *slot = color & 0xffffff
        }
        Ok(Some(old))
    })
    .unwrap_or(u32::MAX)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetBkMode(dc: Handle) -> i32 {
    if local(dc) {
        return access(|t| Ok(t.dc(dc)?.background_mode));
    }
    let mut state = abi::DcAttributes::default();
    if native(abi::DC_ATTRIBUTES, dc as u64, (&raw mut state) as u64, 0) != 1 {
        return error(6);
    }
    state.background_mode as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetBkColor(dc: Handle) -> u32 {
    if local(dc) {
        return memory_color(dc, true, None);
    }
    native(abi::DC_BACKGROUND, dc as u64, 0, 0) as u32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextColor(dc: Handle) -> u32 {
    if local(dc) {
        return memory_color(dc, false, None);
    }
    let mut line = abi::TextDecoration::default();
    if native(abi::TEXT_DECORATION, dc as u64, (&raw mut line) as u64, 0) == 1 {
        line.color
    } else {
        u32::MAX
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetDCBrushColor(dc: Handle, color: u32) -> u32 {
    access(|t| {
        Ok(Some(core::mem::replace(
            &mut t.style(dc)?.dc_brush,
            color & 0xffffff,
        )))
    })
    .unwrap_or(u32::MAX)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetDCPenColor(dc: Handle, color: u32) -> u32 {
    access(|t| {
        Ok(Some(core::mem::replace(
            &mut t.style(dc)?.dc_pen,
            color & 0xffffff,
        )))
    })
    .unwrap_or(u32::MAX)
}

fn copied<T: Copy>(source: &[T]) -> Result<Vec<T>, u32> {
    let mut out = Vec::new();
    out.try_reserve_exact(source.len()).map_err(|_| 8u32)?;
    out.extend_from_slice(source);
    Ok(out)
}
// Save application selections only. The update region belongs to the
// current BeginPaint transaction and may change between save and restore.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SaveDC(dc: Handle) -> i32 {
    access(|t| {
        let d = if local(dc) {
            SavedDc::Memory(*t.dc(dc)?)
        } else {
            let mut state = abi::DcAttributes::default();
            if native(abi::DC_ATTRIBUTES, dc as u64, (&raw mut state) as u64, 0) != 1 {
                return Err(6);
            }
            SavedDc::Display(state)
        };
        let level = t.saved.iter().filter(|(_, s)| s.dc == dc).count() + 1;
        if level > 64 {
            return Err(8);
        }
        t.saved.try_reserve(1).map_err(|_| 8u32)?;
        let s = t.style(dc)?;
        if s.path.is_some() {
            return Err(50);
        }
        let selected = match &s.paint {
            Some(paint) => &paint.selected,
            None => &s.clip,
        };
        let style = Style {
            dc,
            pen: s.pen,
            brush: s.brush,
            dc_brush: s.dc_brush,
            dc_pen: s.dc_pen,
            text: s.text,
            background: s.background,
            palette: s.palette,
            realized: copied(&s.realized)?,
            origin: s.origin,
            mapping: s.mapping,
            position: s.position,
            align: s.align,
            extra: s.extra,
            clip: selected.as_deref().map(copied).transpose()?,
            paint: None,
            graphics_mode: s.graphics_mode,
            arc_direction: s.arc_direction,
            poly_fill: s.poly_fill,
            path: None,
            miter: s.miter,
        };
        t.saved.push((d, style));
        Ok(level as i32)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RestoreDC(dc: Handle, level: i32) -> i32 {
    access(|t| {
        let count = t.saved.iter().filter(|(_, s)| s.dc == dc).count() as i32;
        let index = if level < 0 { count + level } else { level - 1 };
        if index < 0 || index >= count {
            return Err(87);
        }
        let i = t
            .saved
            .iter()
            .enumerate()
            .filter(|(_, (_, s))| s.dc == dc)
            .nth(index as usize)
            .ok_or(87u32)?
            .0;
        let slot = t.styles.iter().position(|s| s.dc == dc).ok_or(6u32)?;
        let effective = t.styles[slot]
            .paint
            .as_ref()
            .map(|paint| visible(&paint.update, t.saved[i].1.clip.as_deref()))
            .transpose()?;
        // All fallible work precedes popping the snapshot.
        match t.saved[i].0 {
            SavedDc::Memory(d) => *t.dc(dc)? = d,
            SavedDc::Display(state) => {
                if native(abi::DC_ATTRIBUTES, dc as u64, (&raw const state) as u64, 1) != 1 {
                    return Err(6);
                }
            }
        }
        let (_, mut restored) = t.saved.remove(i);
        if let Some(mut paint) = t.styles[slot].paint.take() {
            paint.selected = core::mem::replace(&mut restored.clip, effective);
            restored.paint = Some(paint);
        }
        t.styles[slot] = restored;
        let mut keep = index;
        t.saved.retain(|(_, s)| {
            if s.dc != dc {
                return true;
            }
            keep -= 1;
            keep >= 0
        });
        Ok(1)
    })
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LogPen {
    style: u32,
    width: Point,
    color: u32,
}
const _: () = {
    assert!(size_of::<LogPen>() == 16);
    assert!(core::mem::offset_of!(LogPen, color) == 12);
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreatePenIndirect(pen: *const LogPen) -> Handle {
    if pen.is_null() {
        return error(87);
    }
    let pen = unsafe { pen.read_unaligned() };
    unsafe { CreatePen(pen.style as i32, pen.width.x, pen.color) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetObjectType(object: Handle) -> u32 {
    if object == 0 || object > u32::MAX as usize {
        return error(6);
    }
    if local(object) {
        return access(|t| {
            if t.dc(object).is_ok() {
                return Ok(10);
            }
            if t.meta.iter().any(|(id, _)| *id == object) {
                return Ok(13);
            }
            if t.image(object).is_ok() {
                return Ok(7);
            }
            match t.tool(object) {
                Some(Tool::Pen(_)) => Ok(1),
                Some(Tool::Pattern(..)) => Ok(2),
                Some(Tool::Palette(_)) => Ok(5),
                None => Err(6),
            }
        });
    }
    match object.wrapping_sub(STOCK) {
        0..=5 | 18 => return 2,
        6..=8 | 19 => return 1,
        15 => return 5,
        _ => {}
    }
    if unsafe { regions::object_exists(object) } {
        return 8;
    }
    if native(abi::SOLID_BRUSH_COLOR, object as u64, 1, 0) != u64::MAX {
        return 2;
    }
    if valid(object) {
        return 3;
    }
    let mut font = abi::FontDetails::default();
    if native(abi::FONT_DETAILS, object as u64, 0, (&raw mut font) as u64) == 1 {
        return 6;
    }
    error(6)
}

fn surface_bounds(t: &mut Table, dc: Handle) -> Result<Rect, u32> {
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
    Ok(extent)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RectVisible(dc: Handle, rect: *const Rect) -> i32 {
    let Some(rect) = (unsafe { rect.as_ref() }) else {
        return error(87);
    };
    access(|t| {
        let extent = surface_bounds(t, dc)?;
        let rect = t.style(dc)?.mapping.rect(*rect);
        let area = Rect {
            left: rect.left.max(extent.left),
            top: rect.top.max(extent.top),
            right: rect.right.min(extent.right),
            bottom: rect.bottom.min(extent.bottom),
        };
        if area.left >= area.right || area.top >= area.bottom {
            return Ok(0);
        }
        let visible = t.style(dc)?.clip.as_ref().is_none_or(|clip| {
            clip.iter().any(|r| {
                r.left < area.right
                    && r.right > area.left
                    && r.top < area.bottom
                    && r.bottom > area.top
            })
        });
        Ok(i32::from(visible))
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExcludeClipRect(
    dc: Handle,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> i32 {
    let rects = if left >= right || top >= bottom {
        Vec::new()
    } else {
        match regions::rectangle(mapping(dc).rect(Rect {
            left,
            top,
            right,
            bottom,
        })) {
            Ok(v) => v,
            Err(e) => return error(e),
        }
    };
    set_clip(dc, Some(rects), 4)
}

fn line(dest: &mut Target<'_>, from: Point, to: Point, ink: &Ink<'_>) -> Result<(), u32> {
    let Point { x, y } = to;
    let (mut a, mut b) = (from.x, from.y);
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
            ink,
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
    Ok(())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtCreatePen(
    style: u32,
    width: u32,
    brush: *const deados_bindings::LogBrush,
    count: u32,
    _dashes: *const u32,
) -> Handle {
    let Some(b) = (unsafe { brush.as_ref() }) else {
        return error(87);
    };
    if !matches!(style, 0 | 0x10000 | 5 | 0x10005) || width != 1 || count != 0 || b.style != 0 {
        return error(50);
    }
    unsafe { CreatePen((style & 15) as i32, 1, b.color) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetPolyFillMode(dc: Handle, mode: i32) -> i32 {
    if !matches!(mode, 1 | 2) {
        return error(87);
    }
    access(|t| Ok(core::mem::replace(&mut t.style(dc)?.poly_fill, mode)))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetArcDirection(dc: Handle, direction: i32) -> i32 {
    if !matches!(direction, 1 | 2) {
        return error(87);
    }
    access(|t| {
        Ok(core::mem::replace(
            &mut t.style(dc)?.arc_direction,
            direction,
        ))
    })
}
unsafe fn fixed_extent(dc: Handle, out: *mut Point, optional: bool) -> i32 {
    if !valid(dc) {
        return error(6);
    }
    if out.is_null() {
        return if optional { 1 } else { error(87) };
    }
    // MM_TEXT has a fixed 1:1 mapping and ignores requested extents.
    unsafe { out.write(Point { x: 1, y: 1 }) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowExtEx(dc: Handle, out: *mut Point) -> i32 {
    unsafe { fixed_extent(dc, out, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetViewportExtEx(dc: Handle, out: *mut Point) -> i32 {
    unsafe { fixed_extent(dc, out, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowExtEx(dc: Handle, _x: i32, _y: i32, out: *mut Point) -> i32 {
    unsafe { fixed_extent(dc, out, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetViewportExtEx(
    dc: Handle,
    _x: i32,
    _y: i32,
    out: *mut Point,
) -> i32 {
    unsafe { fixed_extent(dc, out, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDCOrgEx(dc: Handle, out: *mut Point) -> i32 {
    if out.is_null() {
        return error(87);
    }
    if !valid(dc) {
        return error(6);
    }
    let mut origin = Point::default();
    if !local(dc) && unsafe { ClientToScreen(WindowFromDC(dc), &mut origin) } == 0 {
        return 0;
    }
    unsafe { out.write(origin) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRandomRgn(dc: Handle, region: Handle, index: i32) -> i32 {
    if !valid(dc) || !unsafe { regions::object_exists(region) } {
        unsafe { SetLastError(6) };
        return -1;
    }
    match index {
        1 | 3 => unsafe { GetClipRgn(dc, region) },
        2 => 0,
        4 => {
            let mut origin = Point::default();
            if unsafe { GetDCOrgEx(dc, &mut origin) } == 0 {
                return -1;
            }
            access(|t| {
                let mut r = surface_bounds(t, dc)?;
                r.left += origin.x;
                r.right += origin.x;
                r.top += origin.y;
                r.bottom += origin.y;
                unsafe { regions::assign(region, &[r])? };
                Ok(Some(1))
            })
            .unwrap_or(-1)
        }
        _ => {
            unsafe { SetLastError(87) };
            -1
        }
    }
}
fn path(dc: Handle, points: &[Point], closed: bool) -> i32 {
    draw_path(dc, points, closed, false)
}
fn draw_path(dc: Handle, points: &[Point], closed: bool, continued: bool) -> i32 {
    access(|t| {
        let s = t.style(dc)?;
        if let Some(p) = s.path.as_mut().filter(|p| p.open) {
            p.record(points, continued, closed)?;
            if continued {
                s.position = *points.last().unwrap();
            }
            return Ok(1);
        }
        t.with_target(dc, |dest, s, tools| {
            let pen = stroke(tools, s.pen, s.dc_pen)?;
            if closed {
                let fill = brush(tools, s.brush, s.origin, s.dc_brush)?;
                for r in regions::polygon(points, &[points.len() as i32], s.poly_fill)? {
                    dest.paint(r, &fill)?
                }
            }
            for pair in points.windows(2) {
                line(dest, pair[0], pair[1], &pen)?
            }
            if closed {
                line(dest, points[points.len() - 1], points[0], &pen)?
            }
            if continued {
                s.position = *points.last().unwrap();
            }
            Ok(())
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Polyline(dc: Handle, points: *const Point, count: i32) -> i32 {
    if points.is_null() || !(2..=4096).contains(&count) {
        return error(87);
    }
    path(
        dc,
        unsafe { core::slice::from_raw_parts(points, count as usize) },
        false,
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Polygon(dc: Handle, points: *const Point, count: i32) -> i32 {
    if points.is_null() || !(2..=4096).contains(&count) {
        return error(87);
    }
    path(
        dc,
        unsafe { core::slice::from_raw_parts(points, count as usize) },
        true,
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PolyBezier(dc: Handle, points: *const Point, count: u32) -> i32 {
    if points.is_null() || !(4..=385).contains(&count) || count % 3 != 1 {
        return error(87);
    }
    let points = unsafe { core::slice::from_raw_parts(points, count as usize) };
    bezier(dc, points, false)
}
fn bezier(dc: Handle, points: &[Point], continued: bool) -> i32 {
    let count = points.len();
    let mut curve = Vec::new();
    if curve
        .try_reserve_exact(count as usize / 3 * 32 + 1)
        .is_err()
    {
        return error(8);
    }
    curve.push(points[0]);
    for segment in points.windows(4).step_by(3) {
        for b in 1i64..=32 {
            let a = 32 - b;
            let at = |get: fn(Point) -> i32| {
                let mut n = 0;
                for (&p, w) in
                    segment
                        .iter()
                        .zip([a * a * a, 3 * a * a * b, 3 * a * b * b, b * b * b])
                {
                    n += i64::from(get(p)) * w
                }
                ((n + 16384) >> 15) as i32
            };
            curve.push(Point {
                x: at(|p| p.x),
                y: at(|p| p.y),
            })
        }
    }
    draw_path(dc, &curve, false, continued)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RoundRect(
    dc: Handle,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    w: i32,
    h: i32,
) -> i32 {
    let outer = Rect {
        left: left.min(right),
        right: left.max(right),
        top: top.min(bottom),
        bottom: top.max(bottom),
    };
    access(|t| {
        t.with_target(dc, |dest, s, tools| {
            let pen = stroke(tools, s.pen, s.dc_pen)?;
            let fill = brush(tools, s.brush, s.origin, s.dc_brush)?;
            let all = regions::rounded(outer, w, h)?;
            let mut inner = Vec::new();
            if outer.left + 2 < outer.right && outer.top + 2 < outer.bottom {
                inner = regions::rounded(
                    Rect {
                        left: outer.left + 1,
                        right: outer.right - 1,
                        top: outer.top + 1,
                        bottom: outer.bottom - 1,
                    },
                    w.saturating_abs().saturating_sub(2).max(0),
                    h.saturating_abs().saturating_sub(2).max(0),
                )?
            }
            let border = regions::combine(&all, &inner, 4)?;
            for r in all {
                dest.paint(r, &fill)?
            }
            for r in border {
                dest.paint(r, &pen)?
            }
            Ok(())
        })
    })
}

// Sample each quadrant using the rational half-angle parametrization.
// Choose the endpoint rays in ellipse coordinates before rounding pixels.
fn elliptic_path(dc: Handle, r: Rect, start: Point, end: Point, kind: u8) -> i32 {
    let w = r.right.abs_diff(r.left);
    let h = r.bottom.abs_diff(r.top);
    if !(2..=32768).contains(&w) || !(2..=32768).contains(&h) {
        return error(87);
    }
    let direction = access(|t| Ok(t.style(dc)?.arc_direction));
    if direction == 0 {
        return 0;
    }
    let x = f64::from(r.left.min(r.right));
    let y = f64::from(r.top.min(r.bottom));
    let rx = f64::from(w - 1) / 2.;
    let ry = f64::from(h - 1) / 2.;
    let unit = |index: usize| {
        let t = (index % 64) as f64 / 64.;
        let (a, b) = ((1. - t * t) / (1. + t * t), 2. * t / (1. + t * t));
        match index / 64 % 4 {
            0 => (a, -b),
            1 => (-b, -a),
            2 => (-a, b),
            _ => (b, a),
        }
    };
    let nearest = |p: Point| {
        let (u, v) = (
            (f64::from(p.x) - x - rx) / rx,
            (f64::from(p.y) - y - ry) / ry,
        );
        let (mut best, mut score) = (0, f64::NEG_INFINITY);
        for i in 0..256 {
            let (a, b) = unit(i);
            let dot = a * u + b * v;
            if dot > score {
                score = dot;
                best = i
            }
        }
        best
    };
    let (first, last) = (nearest(start), nearest(end));
    let step = if direction == 1 { 1 } else { 255 };
    let mut points = Vec::new();
    if points.try_reserve_exact(258).is_err() {
        return error(8);
    }
    for i in 0..=256 {
        let index = (first + i * step) % 256;
        let (a, b) = unit(index);
        let p = Point {
            x: x as i32 + ((1. + a) * rx + 0.5) as i32,
            y: y as i32 + ((1. + b) * ry + 0.5) as i32,
        };
        points.push(p);
        if i != 0 && index == last {
            break;
        }
    }
    if kind == 2 {
        points.push(Point {
            x: (x + rx) as i32,
            y: (y + ry) as i32,
        })
    }
    path(dc, &points, kind != 0)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Arc(
    dc: Handle,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
) -> i32 {
    elliptic_path(
        dc,
        Rect {
            left,
            top,
            right,
            bottom,
        },
        Point { x: x1, y: y1 },
        Point { x: x2, y: y2 },
        0,
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Chord(
    dc: Handle,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
) -> i32 {
    elliptic_path(
        dc,
        Rect {
            left,
            top,
            right,
            bottom,
        },
        Point { x: x1, y: y1 },
        Point { x: x2, y: y2 },
        1,
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Pie(
    dc: Handle,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
) -> i32 {
    elliptic_path(
        dc,
        Rect {
            left,
            top,
            right,
            bottom,
        },
        Point { x: x1, y: y1 },
        Point { x: x2, y: y2 },
        2,
    )
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtFloodFill(
    dc: Handle,
    x: i32,
    y: i32,
    color: u32,
    mode: u32,
) -> i32 {
    if mode > 1 || x < 0 || y < 0 {
        return error(87);
    }
    if !local(dc) {
        return error(50);
    }
    access(|t| {
        t.with_target(dc, |dest, s, tools| {
            let fill = brush(tools, s.brush, s.origin, s.dc_brush)?;
            let image = dest.image.as_ref().ok_or(6u32)?;
            let (w, h) = (image.width, image.height);
            if x as usize >= w || y as usize >= h {
                return Err(87);
            }
            let mut seen = Vec::new();
            let mut pending: Vec<(u16, u16)> = Vec::new();
            seen.try_reserve_exact(w * h).map_err(|_| 8u32)?;
            seen.resize(w * h, false);
            let target_rgb = rgb(color);
            let depth32 = image.depth == 32;
            let src_ptr = image.pixels();
            let top_down = image.top_down;
            let mut push = |ax: usize, ay: usize, queue: &mut Vec<(u16, u16)>| -> Result<(), u32> {
                let pos = ay * w + ax;
                if seen[pos] {
                    return Ok(());
                }
                seen[pos] = true;
                if dest
                    .clip
                    .is_none_or(|clip| inside(clip, ax as i32, ay as i32))
                {
                    let px = if depth32 {
                        let row_off = (if top_down { ay } else { h - 1 - ay }) * w;
                        unsafe { src_ptr.add(row_off + ax).read() }
                    } else {
                        image.read(ax, ay)
                    };
                    if (px & 0xffffff == target_rgb) == (mode == 1) {
                        queue.try_reserve(1).map_err(|_| 8u32)?;
                        queue.push((ax as u16, ay as u16));
                    }
                }
                Ok(())
            };
            push(x as usize, y as usize, &mut pending)?;
            if pending.is_empty() {
                return Err(87);
            }
            let mut i = 0;
            while i < pending.len() {
                let (px, py) = pending[i];
                let (ax, ay) = (px as usize, py as usize);
                i += 1;
                if ax > 0 {
                    push(ax - 1, ay, &mut pending)?;
                }
                if ax + 1 < w {
                    push(ax + 1, ay, &mut pending)?;
                }
                if ay > 0 {
                    push(ax, ay - 1, &mut pending)?;
                }
                if ay + 1 < h {
                    push(ax, ay + 1, &mut pending)?;
                }
            }
            let offset = dest.mapping.offset();
            if offset.x == 0 && offset.y == 0 {
                if !matches!(fill, Ink::None) {
                    let image = dest.image.as_deref_mut().ok_or(6u32)?;
                    if image.depth == 32 {
                        let ptr = image.pixel_ptr();
                        match fill {
                            Ink::Color(c) | Ink::WindowBrush(_, c) => {
                                for (px, py) in pending {
                                    let off = image.row_words(py as usize) + px as usize;
                                    unsafe { ptr.add(off).write(c) };
                                }
                            }
                            Ink::Pattern(..) => {
                                for (px, py) in pending {
                                    let off = image.row_words(py as usize) + px as usize;
                                    unsafe { ptr.add(off).write(fill.sample(px as i32, py as i32)) };
                                }
                            }
                            Ink::None => {}
                        }
                    } else {
                        for (px, py) in pending {
                            image.write(px as usize, py as usize, fill.sample(px as i32, py as i32));
                        }
                    }
                }
            } else {
                for (px, py) in pending {
                    let (left, top) = (px as i32, py as i32);
                    dest.paint(
                        Rect {
                            left,
                            top,
                            right: left + 1,
                            bottom: top + 1,
                        },
                        &fill,
                    )?;
                }
            }
            Ok(())
        })
    })
}

/// A logical RGB halftone palette for true-color displays. Reserve the
/// conventional ten system colors at each end of the palette.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateHalftonePalette(dc: Handle) -> Handle {
    const SYSTEM: [u32; 20] = [
        0, 0x000080, 0x008000, 0x008080, 0x800000, 0x800080, 0x808000, 0xc0c0c0, 0xc0dcc0,
        0xf0caa6, 0xf0fbff, 0xa4a0a0, 0x808080, 0x0000ff, 0x00ff00, 0x00ffff, 0xff0000, 0xff00ff,
        0xffff00, 0xffffff,
    ];
    access(|t| {
        t.style(dc)?;
        let mut entries = Vec::new();
        entries.try_reserve_exact(256).map_err(|_| 8u32)?;
        for index in 0..256 {
            let color = match index {
                0..=9 => SYSTEM[index],
                10..=225 => {
                    let value = (index - 10) as u32;
                    51 * ((value % 6) | ((value / 6 % 6) << 8) | ((value / 36) << 16))
                }
                226..=245 => 0x010101 * ((index - 225) as u32 * 255 / 21),
                _ => SYSTEM[index - 236],
            };
            let [red, green, blue, _] = color.to_le_bytes();
            entries.push(PaletteEntry {
                red,
                green,
                blue,
                flags: if (10..246).contains(&index) { 4 } else { 0 },
            });
        }
        t.add_tool(Tool::Palette(entries))
    })
}
