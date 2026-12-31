//! USER child geometry, clipping, focus and captured input for this session.
use super::*;
#[path = "exchange.rs"]
mod exchange;
pub use exchange::{Frame, Scene, Fragment};

#[derive(Clone, Copy)]
struct SceneLayer {
    id: u32,
    owner: u32,
    width: u32,
    offset: usize,
    paint_snapshot: Option<PaintSnapshot>,
    rounded: bool,
    surface_color: u32,
    bounds: Rect,
    visible: Rect,
    client: Rect,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Footprint {
    id: u32,
    origin: (i32, i32),
    visible: [i32; 4],
}
impl From<&SceneLayer> for Footprint {
    fn from(layer: &SceneLayer) -> Self {
        let v = layer.visible;
        Self {
            id: layer.id,
            origin: (layer.bounds.left, layer.bounds.top),
            visible: [v.left, v.top, v.right, v.bottom],
        }
    }
}
impl Footprint {
    fn rect(self) -> Rect {
        let [left, top, right, bottom] = self.visible;
        Rect { left, top, right, bottom }
    }
}

pub(super) struct Publication {
    previous: [Option<Footprint>; WINDOWS],
    pending: crate::graphics::present::Damage,
    previous_count: u16,
    initialized: bool,
}
impl Default for Publication {
    fn default() -> Self {
        Self {
            previous: [None; WINDOWS],
            pending: Default::default(),
            previous_count: 0,
            initialized: false,
        }
    }
}

impl Session<'_> {
    pub fn clean_frame(&self) -> bool {
        self.publication.initialized && self.publication.pending.rectangles().is_empty()
    }

    /// The caller also checks the live stack and any publication in
    /// progress. Pending GDI drawing elsewhere stays queued.
    pub(super) fn check_swap_frame(&self, w: Window, client: Rect) -> Result<(), SwapBlock> {
        let p = &self.publication;
        if !p.initialized {
            return Err(SwapBlock::Invalidated);
        }
        let pending = p.pending.rectangles();
        if pending.is_empty() {
            return Ok(());
        }
        let overlaps = |d: Rect| {
            d.left < client.right && d.right > client.left
                && d.top < client.bottom && d.bottom > client.top
        };
        if pending.iter().copied().any(overlaps) {
            return Err(SwapBlock::ClientDamage);
        }
        // Stack changes are detected at scene collection, independently
        // of pixel damage. Check the last published layers front to back.
        for layer in p.previous[..usize::from(p.previous_count)].iter().rev().flatten() {
            let r = layer.rect();
            if layer.id == w.id {
                if layer.origin == (w.x, w.y)
                    && r.left <= client.left && r.right >= client.right
                    && r.top <= client.top && r.bottom >= client.bottom
                {
                    return Ok(());
                }
                break;
            }
            if overlaps(r) {
                break;
            }
        }
        Err(SwapBlock::PreviousScene)
    }

    pub(super) fn damage_window(&mut self, w: Window) {
        self.publication.pending.add(self.bounds(w));
    }

    pub(super) fn damage_plane(&mut self, w: Window, left: usize, top: usize, r: Rect) {
        let (x, y) = self.origin(w);
        let x = x.saturating_add(left as i32);
        let y = y.saturating_add(top as i32);
        self.publication.pending.add(Rect {
            left: x.saturating_add(r.left),
            top: y.saturating_add(r.top),
            right: x.saturating_add(r.right),
            bottom: y.saturating_add(r.bottom),
        });
    }

    pub(super) fn damage_dc(&mut self, owner: u32, id: u32, rect: Rect) -> Result<(), Error> {
        let index = self.dc_index(owner, id)?;
        let dc = self.contexts[index].unwrap();
        let slot = self.index(dc.window_owner, dc.window)?;
        let w = self.windows[slot].unwrap();
        let (left, top, client) = dc.geometry(w);
        let r = intersect(rect, client);
        if r.left < r.right && r.top < r.bottom {
            self.windows[slot].as_mut().unwrap().unpainted = false;
        }
        self.damage_plane(w, left, top, r);
        self.contexts[index].as_mut().unwrap().dirty = true;
        Ok(())
    }
}

fn copy_scene_pixels(arena: &[u8], offset: usize, pixels: &mut [u32]) {
    // All window rows and snapshots are packed BGRX little-endian data.
    const RGB2: u64 = 0x00ff_ffff_00ff_ffff;
    let bytes = &arena[offset..offset + pixels.len() * 4];
    let mut dst_pairs = pixels.chunks_exact_mut(2);
    let mut src_pairs = bytes.chunks_exact(8);
    for (out, chunk) in (&mut dst_pairs).zip(&mut src_pairs) {
        let pair = u64::from_le_bytes(chunk.try_into().unwrap()) & RGB2;
        out[0] = pair as u32;
        out[1] = (pair >> 32) as u32;
    }
    if let (Some(out), Some(tail)) = (
        dst_pairs.into_remainder().first_mut(),
        src_pairs.remainder().get(..4),
    ) {
        *out = u32::from_le_bytes(tail.try_into().unwrap()) & 0x00ff_ffff;
    }
}

// Both the compositor and hit testing use the unclipped outer bounds.
fn corner_inset(bounds: Rect, y: i32) -> i32 {
    let edge = (y - bounds.top).min(bounds.bottom - 1 - y);
    frame::CORNER.get(edge as usize).copied().unwrap_or(0)
}

impl SceneLayer {
    fn covers(&self, area: Rect) -> bool {
        let v = self.visible;
        if v.left > area.left || v.top > area.top || v.right < area.right || v.bottom < area.bottom
        {
            return false;
        }
        if !self.rounded {
            return true;
        }
        let inset =
            corner_inset(self.bounds, area.top).max(corner_inset(self.bounds, area.bottom - 1));
        area.left >= self.bounds.left + inset && area.right <= self.bounds.right - inset
    }

    fn offset(&self, x: i32, y: i32) -> usize {
        let local_x = (x - self.bounds.left) as usize;
        let local_y = (y - self.bounds.top) as usize;
        self.offset + (local_y * self.width as usize + local_x) * 4
    }

    fn composite_span(&self, arena: &[u8], y: i32, v: Rect, origin_x: i32, span: &mut [u32]) {
        let mut v = v;
        if self.rounded {
            let inset = corner_inset(self.bounds, y);
            v.left = v.left.max(self.bounds.left + inset);
            v.right = v.right.min(self.bounds.right - inset);
            if v.left >= v.right {
                return;
            }
        }
        let start = (v.left - origin_x) as usize;
        let end = (v.right - origin_x) as usize;
        let offset = self.offset(v.left, y);
        copy_scene_pixels(arena, offset, &mut span[start..end]);

        // While GDI paints a window, its new working client is not visible.
        // The frame and menu continue to come from the current live surface.
        if let Some(snapshot) = self.paint_snapshot {
            let client = intersect(v, self.client);
            if y >= client.top && y < client.bottom && client.left < client.right {
                let c_start = (client.left - origin_x) as usize;
                let c_end = (client.right - origin_x) as usize;
                let clipped = &mut span[c_start..c_end];
                let sy = (y - self.client.top) as usize;
                let sx = (client.left - self.client.left) as usize;
                if sy < snapshot.height as usize && sx < snapshot.width as usize {
                    let count = clipped.len().min(snapshot.width as usize - sx);
                    let source = snapshot.offset + (sy * snapshot.width as usize + sx) * 4;
                    copy_scene_pixels(arena, source, &mut clipped[..count]);
                    clipped[count..].fill(self.surface_color);
                } else {
                    // A resize may expose new client pixels before EndPaint.
                    clipped.fill(self.surface_color);
                }
            }
        }
    }

    fn composite(&self, arena: &[u8], y: i32, damage: Rect, row: &mut [u32]) {
        let v = intersect(self.visible, damage);
        if y < v.top || y >= v.bottom || v.left >= v.right {
            return;
        }
        self.composite_span(arena, y, v, 0, row);
    }
}

impl Window {
    pub(super) fn rounded(self, modern: bool) -> bool {
        modern
            && self.caption
            && !self.child
            && !self.maximized
            && self.width >= 32
            && self.height >= 32
    }

    pub(super) fn insets(self) -> (usize, usize, usize, usize) {
        // A popup can be shorter than its caption. Clip the insets to the
        // current surface and preserve the style for the next resize.
        let (width, height) = (self.width as usize, self.height as usize);
        let left = self.border.min(width);
        let mut top = self.border;
        if self.caption {
            top += deados_abi::CAPTION_HEIGHT as usize;
            if self.menu_bar {
                top += deados_abi::MENU_BAR_HEIGHT as usize;
            }
        }
        let top = top.min(height);
        (left, top, self.border.min(width - left), self.border.min(height - top))
    }
}
fn intersect(a: Rect, b: Rect) -> Rect {
    Rect {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}
pub(super) fn contains(rect: Rect, point: (i32, i32)) -> bool {
    point.0 >= rect.left && point.0 < rect.right && point.1 >= rect.top && point.1 < rect.bottom
}
impl Session<'_> {
    fn parent_window(&self, window: Window) -> Option<Window> {
        self.windows
            .iter()
            .flatten()
            .find(|w| w.id == window.parent)
            .copied()
    }
    pub(super) fn root_window(&self, mut window: Window) -> Window {
        while window.child {
            window = self.parent_window(window).expect("retained child parent");
        }
        window
    }
    /// The topmost band is independent of activation and ordinary z-order.
    /// An owned popup inherits its owner's band; ownership can only point to
    /// an existing HWND in this process.
    pub(super) fn stack_key(&self, window: Window) -> (bool, u64) {
        let mut root = self.root_window(window);
        let mut topmost = root.topmost;
        while root.parent != 0 {
            let Some(owner) = self.parent_window(root) else {
                break;
            };
            root = self.root_window(owner);
            topmost |= root.topmost;
        }
        (topmost, window.z)
    }
    pub(super) fn origin(&self, mut window: Window) -> (i32, i32) {
        let mut origin = (window.x, window.y);
        while window.child {
            let parent = self.parent_window(window).expect("retained child parent");
            let (left, top, _, _) = parent.insets();
            origin.0 += parent.x + left as i32;
            origin.1 += parent.y + top as i32;
            window = parent;
        }
        origin
    }
    pub(super) fn visible(&self, mut window: Window) -> bool {
        loop {
            if !window.visible || window.minimized {
                return false;
            }
            if !window.child {
                return true;
            }
            window = self.parent_window(window).expect("retained child parent");
        }
    }
    pub(super) fn input_enabled(&self, mut window: Window) -> bool {
        loop {
            if !window.enabled {
                return false;
            }
            if !window.child {
                return true;
            }
            window = self.parent_window(window).expect("retained child parent");
        }
    }
    pub(super) fn belongs_to(&self, mut window: Window, ancestor: u32) -> bool {
        loop {
            if window.id == ancestor {
                return true;
            }
            if !window.child {
                return false;
            }
            window = self.parent_window(window).expect("retained child parent");
        }
    }
    fn bounds(&self, window: Window) -> Rect {
        let (x, y) = self.origin(window);
        Rect {
            left: x,
            top: y,
            right: x + window.width as i32,
            bottom: y + window.height as i32,
        }
    }
    pub fn window_region(&self, owner: u32, id: u32) -> Result<Option<Rect>, Error> {
        Ok(self.windows[self.index(owner, id)?].unwrap().region)
    }
    pub fn set_window_region(
        &mut self,
        owner: u32,
        id: u32,
        region: Option<Rect>,
    ) -> Result<(), Error> {
        let index = self.index(owner, id)?;
        self.windows[index].as_mut().unwrap().region = region;
        Ok(())
    }
    // A window region uses outer window coordinates. Keep the uncut
    // surface origin for pixel addressing and client coordinate mapping.
    fn clipped_bounds(&self, window: Window) -> Rect {
        let bounds = self.bounds(window);
        let Some(r) = window.region else {
            return bounds;
        };
        intersect(
            bounds,
            Rect {
                left: bounds.left.saturating_add(r.left),
                top: bounds.top.saturating_add(r.top),
                right: bounds.left.saturating_add(r.right),
                bottom: bounds.top.saturating_add(r.bottom),
            },
        )
    }

    pub(super) fn client_bounds(&self, window: Window) -> Rect {
        let bounds = self.bounds(window);
        let (l, t, r, b) = window.insets();
        Rect {
            left: bounds.left + l as i32,
            top: bounds.top + t as i32,
            right: bounds.right - r as i32,
            bottom: bounds.bottom - b as i32,
        }
    }
    /// Normal bounds and current state from one window snapshot. Child
    /// coordinates are parent-relative. The work area starts at (0, 0).
    pub fn normal_placement(&self, id: u32) -> Result<(Rect, bool, bool), Error> {
        let w = self.windows.iter().flatten().find(|w| w.id == id).ok_or(Error::Handle)?;
        let normal = w.restore.unwrap_or(Rect {
            left: w.x,
            top: w.y,
            right: w.x + w.width as i32,
            bottom: w.y + w.height as i32,
        });
        Ok((normal, w.minimized, w.maximized))
    }

    /// Current styles of any window. The provider's retained styles have no
    /// live state, which belongs to this session.
    pub fn window_styles(&self, id: u32) -> Result<(u32, u32), Error> {
        let w = self.windows.iter().flatten().find(|w| w.id == id).ok_or(Error::Handle)?;
        let state = [
            (0x1000_0000, w.visible),
            (0x0800_0000, !w.enabled),
            (0x2000_0000, w.minimized),
            (0x0100_0000, w.maximized && !w.minimized),
        ];
        let style = state.iter().fold(w.style, |style, &(bit, set)| {
            if set { style | bit } else { style & !bit }
        });
        Ok((style, if w.child { w.exstyle } else { w.exstyle & !8 | u32::from(w.topmost) << 3 }))
    }
    pub fn restyle(&mut self, owner: u32, id: u32, style: u32) -> Result<(), Error> {
        let index = self.index(owner, id)?;
        self.windows[index].as_mut().unwrap().style = style;
        Ok(())
    }
    pub fn name_class(&mut self, owner: u32, id: u32, name: &[u16]) -> Result<(), Error> {
        let index = self.index(owner, id)?;
        self.classes[index].1.get_mut(..name.len()).ok_or(Error::Capacity)?.copy_from_slice(name);
        Ok(())
    }
    /// The class name of any window, if it was retained completely.
    pub fn window_class(&self, id: u32) -> Result<&[u16], Error> {
        let index = self.windows.iter().position(|w| w.is_some_and(|w| w.id == id)).ok_or(Error::Handle)?;
        let (units, name) = &self.classes[index];
        name.get(..usize::from(*units)).filter(|name| !name.is_empty()).ok_or(Error::Capacity)
    }

    pub fn window_geometry(&self, id: u32) -> Result<deados_abi::WindowGeometry, Error> {
        let w = self
            .windows
            .iter()
            .flatten()
            .find(|w| w.id == id)
            .copied()
            .ok_or(Error::Handle)?;
        Ok(deados_abi::WindowGeometry {
            bounds: self.bounds(w),
            client: self.client_bounds(w),
            parent: if w.child { w.parent } else { 0 },
            owner: if w.child { 0 } else { w.parent },
            enabled: u32::from(w.enabled),
            popup: u32::from(w.popup),
        })
    }

    pub fn class_double_clicks(
        &mut self,
        owner: u32,
        ids: &[u32],
        enabled: bool,
    ) -> Result<(), Error> {
        for &id in ids {
            self.index(owner, id)?;
        }
        for window in self.windows.iter_mut().flatten() {
            if ids.contains(&window.id) {
                window.double_clicks = enabled;
            }
        }
        Ok(())
    }

    pub fn cursor_position(&self) -> deados_abi::Point {
        deados_abi::Point {
            x: self.pointer.0,
            y: self.pointer.1,
        }
    }

    /// HWND_TOP without activation leaves a topmost window in its own band.
    /// Report whether the order actually changed, even for an owned popup.
    pub fn raise_visible(&mut self, owner: u32, id: u32) -> Result<bool, Error> {
        let index = self.index(owner, id)?;
        let window = self.windows[index].ok_or(Error::Handle)?;
        if window.child || window.message_only || !window.visible || window.minimized {
            return Err(Error::Handle);
        }
        let (band, z) = self.stack_key(window);
        let above = self.windows.iter().flatten().any(|other| {
            !other.child && !other.message_only && other.z > z && self.stack_key(*other).0 == band
        });
        if above {
            self.z += 1;
            self.windows[index].as_mut().unwrap().z = self.z;
        }
        Ok(above)
    }

    /// Change sibling order without changing activation or keyboard focus.
    pub fn raise_child(&mut self, owner: u32, id: u32) -> Result<(), Error> {
        let index = self.index(owner, id)?;
        let child = self.windows[index].as_mut().ok_or(Error::Handle)?;
        if !child.child {
            return Err(Error::Handle);
        }
        self.z += 1;
        child.z = self.z;
        Ok(())
    }

    // Snapshot the complete subtree before any user callback can mutate it.
    // Append siblings in z order, then insert descendants directly after
    // their parent. Each live child occupies at most one snapshot slot.
    pub fn enumerate_children(&self, parent: u32) -> Result<[u32; WINDOWS], Error> {
        self.window_geometry(parent)?;
        let mut ids = [0; WINDOWS];
        let mut length = 0;
        let mut at = 0;
        loop {
            let id = if at == 0 { parent } else { ids[at - 1] };
            let mut end = at;
            for child in self
                .windows
                .iter()
                .flatten()
                .filter(|w| w.child && w.parent == id)
            {
                ids.copy_within(end..length, end + 1);
                ids[end] = child.id;
                end += 1;
                length += 1;
            }
            ids[at..end].sort_unstable_by_key(|id| {
                core::cmp::Reverse(
                    self.windows
                        .iter()
                        .flatten()
                        .find(|w| w.id == *id)
                        .unwrap()
                        .z,
                )
            });
            if at == length {
                break;
            }
            at += 1;
        }
        Ok(ids)
    }

    fn child_at(&self, parent: u32, point: (i32, i32), skip: u32) -> Option<Window> {
        self.windows
            .iter()
            .flatten()
            .filter(|w| {
                w.child
                    && w.parent == parent
                    && (skip & 1 == 0 || w.visible)
                    && (skip & 2 == 0 || w.enabled)
                    && (skip & 4 == 0 || !w.transparent)
                    && contains(self.clipped_bounds(**w), point)
            })
            .max_by_key(|w| w.z)
            .copied()
    }

    pub fn child_at_point(&self, parent: u32, point: (i32, i32), skip: u32) -> Result<u32, Error> {
        let client = self.window_geometry(parent)?.client;
        let screen = (
            point.0.saturating_add(client.left),
            point.1.saturating_add(client.top),
        );
        if !contains(client, screen) {
            return Ok(0);
        }
        Ok(self.child_at(parent, screen, skip).map_or(parent, |w| w.id))
    }

    fn hit_root(&self, window: Window, point: (i32, i32)) -> bool {
        if !contains(self.clipped_bounds(window), point) {
            return false;
        }
        if !window.rounded(self.appearance.modern()) {
            return true;
        }
        let bounds = self.bounds(window);
        let inset = corner_inset(bounds, point.1);
        point.0 >= bounds.left + inset && point.0 < bounds.right - inset
    }

    pub fn window_at_point(&self, point: (i32, i32)) -> u32 {
        let Some(mut w) = self
            .windows
            .iter()
            .flatten()
            .filter(|w| {
                !w.child && w.visible && !w.minimized && w.enabled && self.hit_root(**w, point)
            })
            .max_by_key(|w| self.stack_key(**w))
            .copied()
        else {
            return 0;
        };
        while contains(self.client_bounds(w), point) {
            let Some(child) = self.child_at(w.id, point, 3) else {
                break;
            };
            w = child;
        }
        w.id
    }

    fn top_at(&self, point: (i32, i32)) -> Option<Window> {
        self.windows
            .iter()
            .flatten()
            .filter(|w| !w.child && w.visible && !w.minimized && self.hit_root(**w, point))
            .max_by_key(|w| self.stack_key(**w))
            .copied()
    }
    fn resize_hit(&self, window: Window) -> u32 {
        if !window.resizable || window.maximized || !self.input_enabled(window) {
            return 0;
        }
        let origin = self.origin(window);
        deados_abi::sizing_hit(
            window.width as i32,
            window.height as i32,
            window.border as i32,
            self.pointer.0 - origin.0,
            self.pointer.1 - origin.1,
        )
    }
    pub fn cursor_shape(&self) -> crate::win32k::user::Shape {
        use crate::win32k::user::Shape;
        if let Some((_, hit)) = self.resize_press {
            return Shape::from_hit(hit);
        }
        if self.capture != 0 {
            return self.selected_shape(self.capture);
        }
        if self.drag.is_some()
            || self.close_press.is_some()
            || self.size_press.is_some()
        {
            return Shape::Arrow;
        }
        let hit = self.top_at(self.pointer).map_or(0, |w| self.resize_hit(w));
        if hit != 0 {
            return Shape::from_hit(hit);
        }
        self.selected_shape(self.window_at_point(self.pointer))
    }
    pub(super) fn cancel_resize(&mut self) -> Result<(), Error> {
        if let Some((id, _)) = self.resize_press.take() {
            if let Some(window) = self.windows.iter().flatten().find(|w| w.id == id).copied() {
                self.send(window, 0x1f, 0, 0, 0)?;
            }
        }
        Ok(())
    }
    fn screen_pointer(&self) -> i64 {
        ((u64::from(self.pointer.1 as u16) << 16) | u64::from(self.pointer.0 as u16)) as i64
    }
    pub fn window_rect(&self, owner: u32, id: u32) -> Result<Rect, Error> {
        Ok(self.bounds(self.windows[self.index(owner, id)?].unwrap()))
    }
    pub fn close_enabled(&mut self, owner: u32, id: u32, enabled: bool) -> Result<(), Error> {
        let index = self.index(owner, id)?;
        if !enabled
            && (self.close_press.is_some_and(|(pressed, _)| pressed == id)
                || self.size_press.is_some_and(|(pressed, _, _)| pressed == id))
        {
            self.cancel_close()?;
        }
        self.windows[index].as_mut().unwrap().close_enabled = enabled;
        self.repaint_frame(self.windows[index].unwrap())
    }
    pub fn reparent(&mut self, owner: u32, id: u32, parent: u32) -> Result<u32, Error> {
        let index = self.index(owner, id)?;
        let child = self.windows[index].unwrap();
        if !child.child {
            return Err(Error::Geometry);
        }
        // Follow owner links too. Destruction walks both kinds of links.
        let mut ancestor = parent;
        while ancestor != 0 {
            if ancestor == id {
                return Err(Error::Geometry);
            }
            ancestor = self.windows[self.index(owner, ancestor)?].unwrap().parent;
        }
        let target = self.windows[self.index(owner, parent)?].unwrap();
        if child.parent != parent {
            self.send(child, 15, 0, 0, 0)?;
            self.z += 1;
            let w = self.windows[index].as_mut().unwrap();
            w.parent = target.id;
            w.full_paint = true;
            w.z = self.z;
        }
        Ok(child.parent)
    }

    pub fn get_focus(&self, owner: u32) -> u32 {
        self.windows
            .iter()
            .flatten()
            .find(|w| {
                w.id == self.focus && (w.owner == owner || self.input_peer(owner) == Some(w.owner))
            })
            .map_or(0, |w| w.id)
    }
    pub fn set_focus(&mut self, owner: u32, id: u32) -> Result<u32, Error> {
        self.set_focus_delivery(owner, id, false)
    }
    /// USER performs callbacks synchronously in its own process. Foreign-owner
    /// notifications still travel through that owner's queue.
    pub fn set_focus_inline(&mut self, owner: u32, id: u32) -> Result<u32, Error> {
        self.set_focus_delivery(owner, id, true)
    }
    fn set_focus_delivery(&mut self, owner: u32, id: u32, inline: bool) -> Result<u32, Error> {
        let old = self.get_focus(owner);
        if id == 0 {
            if old != 0 {
                let window = self
                    .windows
                    .iter()
                    .flatten()
                    .copied()
                    .find(|w| w.id == old)
                    .ok_or(Error::Handle)?;
                if !inline || window.owner != owner {
                    self.send(window, 8, 0, 0, 0)?;
                }
                self.focus = 0;
                if self.root_window(window).no_activate {
                    // Closing a shell popup restores the actual foreground
                    // control, even if it belongs to a different process.
                    if let Some(previous) = self.windows.iter().flatten().copied().find(|w| {
                        w.id == self.active_focus
                            && self.root_window(*w).id == self.active
                            && self.visible(*w)
                            && self.input_enabled(*w)
                    }) {
                        self.activate_delivery(previous, None)?;
                    }
                }
            }
            return Ok(old);
        }
        let window = self
            .windows
            .iter()
            .flatten()
            .copied()
            .find(|w| w.id == id)
            .ok_or(Error::Handle)?;
        if window.owner != owner && self.input_peer(owner) != Some(window.owner) {
            return Err(Error::Owner);
        }
        if !self.input_enabled(window) {
            return Err(Error::Handle);
        }
        self.activate_delivery(window, inline.then_some(owner))?;
        Ok(old)
    }
    pub fn get_capture(&self, owner: u32) -> u32 {
        self.windows
            .iter()
            .flatten()
            .find(|w| w.id == self.capture && w.owner == owner)
            .map_or(0, |w| w.id)
    }
    pub fn set_capture(&mut self, owner: u32, id: u32) -> Result<u32, Error> {
        self.set_capture_delivery(owner, id, false)
    }
    pub fn set_capture_inline(&mut self, owner: u32, id: u32) -> Result<u32, Error> {
        self.set_capture_delivery(owner, id, true)
    }
    fn set_capture_delivery(&mut self, owner: u32, id: u32, inline: bool) -> Result<u32, Error> {
        self.index(owner, id)?;
        self.cancel_close()?;
        self.cancel_resize()?;
        let previous = self.get_capture(owner);
        if self.capture != id {
            if let Some(old) = self
                .windows
                .iter()
                .flatten()
                .find(|w| w.id == self.capture)
                .copied()
            {
                if !inline || old.owner != owner {
                    self.send(old, 0x215, 0, i64::from(id), 0)?;
                }
            }
            self.capture = id;
        }
        Ok(previous)
    }
    pub fn release_capture(&mut self, owner: u32) -> Result<bool, Error> {
        self.release_capture_delivery(owner, false)
    }
    pub fn release_capture_inline(&mut self, owner: u32) -> Result<bool, Error> {
        self.release_capture_delivery(owner, true)
    }
    fn release_capture_delivery(&mut self, owner: u32, inline: bool) -> Result<bool, Error> {
        let id = self.get_capture(owner);
        if id == 0 {
            return Ok(false);
        }
        let window = self.windows[self.index(owner, id)?].unwrap();
        if !inline {
            self.send(window, 0x215, 0, 0, 0)?;
        }
        self.capture = 0;
        Ok(true)
    }
    fn delivered(&self, owner: u32) -> KeySnapshot {
        self.delivered_keys
            .iter()
            .find(|(id, _)| *id == owner)
            .map_or_else(KeySnapshot::default, |(_, keys)| *keys)
    }

    pub fn key_state(&self, owner: u32, key: u32) -> i16 {
        if key >= 256 {
            return 0;
        }
        let state = self.delivered(owner).byte(key as usize);
        i16::from(state as i8)
    }

    pub fn keyboard_state(&self, owner: u32) -> [u8; 256] {
        let keys = self.delivered(owner);
        core::array::from_fn(|index| keys.byte(index))
    }

    fn set_physical_key(&mut self, key: usize, down: bool) {
        if down && !self.keys[key] {
            self.pressed_keys[key / 64] |= 1u64 << (key % 64);
        }
        self.keys[key] = down;
    }

    pub fn async_key_state(&mut self, key: u32) -> i16 {
        let key = key as usize;
        if key >= 256 {
            return 0;
        }
        let mask = 1u64 << (key % 64);
        let pressed = self.pressed_keys[key / 64] & mask != 0;
        self.pressed_keys[key / 64] &= !mask;
        (if self.keys[key] { i16::MIN } else { 0 }) | i16::from(pressed)
    }

    fn collect_scene(
        &self,
        window: Window,
        clip: Rect,
        children: &[u16],
        visit: &mut impl FnMut(SceneLayer),
    ) {
        if !window.visible || window.minimized {
            return;
        }
        let bounds = self.bounds(window);
        let visible = intersect(self.clipped_bounds(window), clip);
        if visible.left >= visible.right || visible.top >= visible.bottom {
            return;
        }
        let client = self.client_bounds(window);
        // A borderless WS_EX_TRANSPARENT child can validate WM_PAINT without
        // ever producing pixels. Keep the underlying scene and still visit
        // descendants. Once drawn, the child publishes its retained surface.
        if !window.paint_snapshot.map_or(window.unpainted, |p| p.unpainted) {
            // Each visible window is enumerated at most once via its parent.
            visit(SceneLayer {
                id: window.id,
                owner: window.owner,
                width: window.width,
                offset: window.offset,
                paint_snapshot: window.paint_snapshot,
                rounded: window.rounded(self.appearance.modern()),
                surface_color: window.surface_color,
                bounds,
                visible,
                client,
            });
        }
        if children.is_empty() {
            return;
        }
        let child_clip = intersect(visible, client);
        let mut previous = 0;
        loop {
            let mut next: Option<Window> = None;
            for &slot in children {
                let Some(w) = self.windows[usize::from(slot)] else {
                    continue;
                };
                if w.parent == window.id
                    && w.z > previous
                    && next.is_none_or(|best| w.z < best.z)
                {
                    next = Some(w);
                }
            }
            let Some(child) = next else {
                break;
            };
            self.collect_scene(child, child_clip, children, visit);
            previous = child.z;
        }
    }
    pub fn invalidate_frame(&mut self) {
        self.publication.initialized = false;
    }

    fn scan_visible(&self, roots: &mut [((bool, u64), u16); WINDOWS], children: &mut [u16; WINDOWS]) -> (usize, usize) {
        let mut root_count = 0;
        let mut child_count = 0;
        for (slot, entry) in self.windows.iter().enumerate() {
            let Some(window) = *entry else {
                continue;
            };
            if !window.visible {
                continue;
            }
            if window.child {
                children[child_count] = slot as u16;
                child_count += 1;
            } else {
                let key = if window.parent == 0 {
                    (window.topmost, window.z)
                } else {
                    self.stack_key(window)
                };
                roots[root_count] = (key, slot as u16);
                root_count += 1;
            }
        }
        if root_count > 1 {
            roots[..root_count].sort_unstable_by_key(|&(key, _)| key);
        }
        (root_count, child_count)
    }

    fn visit_layers(
        &self,
        roots: &[((bool, u64), u16)],
        children: &[u16],
        mut visit: impl FnMut(SceneLayer),
    ) {
        let screen = Rect {
            left: 0,
            top: 0,
            right: self.width as i32,
            bottom: self.height as i32,
        };
        for &(_, slot) in roots {
            if let Some(window) = self.windows[usize::from(slot)] {
                self.collect_scene(window, screen, children, &mut visit);
            }
        }
    }

    /// A compositor wake without an exported scene has no transfer list.
    /// Recheck the exact client and all pending rectangles. Require an
    /// unchanged stack so collection cannot introduce additional damage
    /// from old or new layer footprints. Do not consume the damage here.
    #[inline(never)]
    pub fn pending_swap(
        &self,
        display: &impl Pixels,
        cursor: &Cursor,
        client: DirectClient,
    ) -> bool {
        if !display.retains_frame()
            || self.swap_client(client.owner, client.window, cursor) != Ok(client)
        {
            return false;
        }
        let mut roots = [((false, 0u64), 0u16); WINDOWS];
        let mut children = [0u16; WINDOWS];
        let (rc, cc) = self.scan_visible(&mut roots, &mut children);
        let mut count = 0;
        let mut same = true;
        self.visit_layers(&roots[..rc], &children[..cc], |layer| {
            same &= self.publication.previous[count] == Some(Footprint::from(&layer));
            count += 1;
        });
        same && count == usize::from(self.publication.previous_count)
    }

    fn finish_collect(
        &mut self,
        display: &impl Pixels,
        cursor: &Cursor,
        roots: &[((bool, u64), u16)],
        children: &[u16],
        layers: &mut [Option<SceneLayer>],
        prev_scene_count: usize,
    ) -> (usize, bool, crate::graphics::present::Damage) {
        let screen = Rect {
            left: 0,
            top: 0,
            right: self.width as i32,
            bottom: self.height as i32,
        };
        layers[..prev_scene_count].fill(None);
        let mut count = 0;
        self.visit_layers(roots, children, |layer| {
            layers[count] = Some(layer);
            count += 1;
        });
        let shape = self.cursor_shape();
        let full = !display.retains_frame()
            || !self.publication.initialized
            || !cursor.retained_shape(shape);
        let mut changes = core::mem::take(&mut self.publication.pending);
        if full {
            changes = Default::default();
            changes.add(screen);
        }
        // Compare in stacking order. A move, hide, reparent or reorder
        // invalidates both footprints, even if neither client repainted.
        let compare_len = count.max(usize::from(self.publication.previous_count));
        for i in 0..compare_len {
            let old = &mut self.publication.previous[i];
            let new = layers.get(i).and_then(|l| l.as_ref()).map(Footprint::from);
            if !full && *old != new {
                for area in [*old, new].into_iter().flatten() {
                    changes.add(area.rect());
                }
            }
            *old = new;
        }
        self.publication.previous_count = count as u16;
        self.publication.initialized = true;
        let mut damage = crate::graphics::present::Damage::default();
        for &rect in changes.rectangles() {
            damage.add(intersect(rect, screen));
        }
        (count, full, damage)
    }

    /// Take accumulated damage exactly once, under the session owner. Both
    /// consumers use identical geometry, clipping and paint visibility.
    pub fn prepare_scene(&mut self, display: &impl Pixels, cursor: &Cursor, scene: &mut Scene) {
        scene.frame = Frame::default();
        let mut roots = [((false, 0u64), 0u16); WINDOWS];
        let mut children = [0u16; WINDOWS];
        let (rc, cc) = self.scan_visible(&mut roots, &mut children);
        let (count, full, damage) = self.finish_collect(
            display,
            cursor,
            &roots[..rc],
            &children[..cc],
            &mut scene.layers,
            scene.count,
        );
        scene.count = count;
        scene.frame.full = full;
        scene.frame.damage = damage;
    }

    #[inline(never)]
    fn present_with_layers<const L: usize>(
        &mut self,
        display: &mut impl Pixels,
        cursor: &mut Cursor,
        roots: &[((bool, u64), u16)],
        children: &[u16],
    ) {
        let mut layers = [None; L];
        let (count, full, damage) =
            self.finish_collect(display, cursor, roots, children, &mut layers, 0);
        let shape = self.cursor_shape();
        display.begin_frame();
        let overlay = cursor.begin_composite(self.width, self.height, shape, full).is_ok();
        let rects = damage.rectangles();
        if !rects.is_empty() {
            let max_span = rects
                .iter()
                .map(|r| (r.right - r.left) as usize)
                .max()
                .unwrap_or(0);
            if max_span <= 256 {
                self.composite_damage::<256>(&layers[..count], rects, display, cursor, overlay);
            } else {
                self.composite_damage::<8192>(&layers[..count], rects, display, cursor, overlay);
            }
        }
        display.finish_frame();
    }

    #[inline(never)]
    fn composite_damage<const N: usize>(
        &self,
        layers: &[Option<SceneLayer>],
        damage: &[Rect],
        display: &mut impl Pixels,
        cursor: &mut Cursor,
        overlay: bool,
    ) {
        let mut row = [0u32; N];
        let mut active: [(usize, Rect); WINDOWS] = [(0, Rect::default()); WINDOWS];
        for &area in damage {
            let span_len = (area.right - area.left) as usize;
            // Opaque BGRX layers fully beneath a covering window cannot affect
            // this rectangle, and a covering base needs no background fill.
            let covered = layers
                .iter()
                .rposition(|layer| layer.as_ref().is_some_and(|l| l.covers(area)));
            let first = covered.unwrap_or(0);
            let mut active_count = 0;
            for (i, layer) in layers.iter().enumerate().skip(first) {
                if let Some(l) = layer {
                    let v = intersect(l.visible, area);
                    if v.left < v.right && v.top < v.bottom {
                        active[active_count] = (i, v);
                        active_count += 1;
                    }
                }
            }
            let span = &mut row[..span_len];
            for y in area.top..area.bottom {
                if covered.is_none() {
                    span.fill(0x3a6ea5);
                }
                for &(idx, v) in &active[..active_count] {
                    if y >= v.top && y < v.bottom {
                        layers[idx]
                            .as_ref()
                            .unwrap()
                            .composite_span(self.arena, y, v, area.left, span);
                    }
                }
                if overlay {
                    cursor.composite_row(y as u32, area.left, span);
                }
                display.write_row(area.left as u32, y as u32, span);
            }
        }
    }

    pub fn present(&mut self, display: &mut impl Pixels, cursor: &mut Cursor) {
        if display.dimensions() != (self.width, self.height) || self.width > 8192 {
            return;
        }
        let mut roots = [((false, 0u64), 0u16); WINDOWS];
        let mut children = [0u16; WINDOWS];
        let (rc, cc) = self.scan_visible(&mut roots, &mut children);
        if rc + cc <= 16 {
            self.present_with_layers::<16>(display, cursor, &roots[..rc], &children[..cc]);
        } else {
            self.present_with_layers::<WINDOWS>(display, cursor, &roots[..rc], &children[..cc]);
        }
    }
    fn hit_child(&self, window: Window, point: (i32, i32)) -> Window {
        if contains(self.client_bounds(window), point) {
            if let Some(child) = self
                .windows
                .iter()
                .flatten()
                .filter(|w| {
                    w.child
                        && w.parent == window.id
                        && w.visible
                        && contains(self.clipped_bounds(**w), point)
                })
                .max_by_key(|w| w.z)
                .copied()
            {
                return self.hit_child(child, point);
            }
        }
        window
    }
    pub fn input_at(&mut self, event: Event, milliseconds: u64) -> Result<bool, Error> {
        self.input_time = milliseconds as u32;
        self.last_input = self.input_time;
        let pointer = matches!(event, Event::Pointer(_));
        let result = self.input(event);
        if pointer {
            self.track_pointer(milliseconds);
        }
        result
    }
    pub(super) fn mouse_keys(&self, buttons: u8) -> u64 {
        u64::from(buttons & 3)
            | (u64::from(buttons & 4) << 2)
            | (u64::from(self.keys[16]) << 2)
            | (u64::from(self.keys[17]) << 3)
    }

    pub fn input(&mut self, event: Event) -> Result<bool, Error> {
        let changed = self.dispatch_input(event)?;
        // WM_MOUSEWHEEL targets focus, independently of the hit-test or
        // capture target. Use the final screen position and key snapshot.
        if let Event::Pointer(p) = event
            && p.wheel != 0
            && let Some(window) = self.windows.iter().flatten()
                .find(|w| w.id == self.focus && self.visible(**w) && self.input_enabled(**w))
                .copied()
        {
            let delta = i16::from(p.wheel) * 120;
            let keys = self.mouse_keys(p.buttons) | (u64::from(delta as u16) << 16);
            self.send(window, 0x20a, keys, self.screen_pointer(), 0)?;
        }
        Ok(changed)
    }

    fn caption_button(&self, window: Window) -> Option<u32> {
        if !window.caption || !window.system_menu {
            return None;
        }
        let (x, y) = self.origin(window);
        let (x, y) = (self.pointer.0 - x, self.pointer.1 - y);
        // With no resize border, maximized buttons are reachable at
        // the very top and right edges of the screen.
        let (x, y) = if self.appearance.modern() && window.maximized && self.hit_root(window, self.pointer) {
            (x.min(window.width as i32 - 2), y.max(1))
        } else {
            (x, y)
        };
        [frame::CLOSE, frame::MAXIMIZE, frame::MINIMIZE]
            .into_iter()
            .find(|&button| {
                let r = frame::button_rect(window.width, self.appearance.modern(), button);
                (button == frame::CLOSE || window.size_buttons != 0)
                    && (r.left..r.right).contains(&x)
                    && (r.top..r.bottom).contains(&y)
            })
    }

    fn update_caption_hover(&mut self, target: Option<Window>) -> Result<bool, Error> {
        let next = target
            .filter(|w| w.caption && self.input_enabled(*w) && self.resize_hit(*w) == 0)
            .and_then(|w| self.caption_button(w).map(|button| (w.id, button)));
        if next == self.hot_caption {
            return Ok(false);
        }
        let old = core::mem::replace(&mut self.hot_caption, next);
        if let Some((id, _)) = old
            && next.is_none_or(|(new, _)| new != id)
            && let Some(w) = self.windows.iter().flatten().find(|w| w.id == id).copied()
        {
            self.repaint_frame(w)?;
        }
        if next.is_some()
            && let Some(w) = target
        {
            self.repaint_frame(w)?;
        }
        Ok(true)
    }

    fn dispatch_input(&mut self, event: Event) -> Result<bool, Error> {
        let mut changed = false;
        match event {
            Event::Pointer(p) => {
                for (button, key) in [(1, 1), (2, 2), (4, 4)] {
                    self.set_physical_key(key, p.buttons & button != 0);
                }
                let previous = self.pointer;
                self.pointer.0 = (self.pointer.0 + i32::from(p.dx)).clamp(0, self.width as i32 - 1);
                self.pointer.1 =
                    (self.pointer.1 - i32::from(p.dy)).clamp(0, self.height as i32 - 1);
                let down = p.buttons & 1 != 0 && self.buttons & 1 == 0;
                let up = p.buttons & 1 == 0 && self.buttons & 1 != 0;
                let pressed = p.buttons & !self.buttons & 7 != 0;
                if pressed {
                    self.startup_grants.fill(None);
                }
                let right_pressed = p.buttons & 2 != 0 && self.buttons & 2 == 0;
                let right_released = p.buttons & 2 == 0 && self.buttons & 2 != 0;
                let middle_pressed = p.buttons & 4 != 0 && self.buttons & 4 == 0;
                let middle_released = p.buttons & 4 == 0 && self.buttons & 4 != 0;
                let previous_click = self.last_click;
                if down {
                    self.last_click = None;
                }
                if self.last_click.is_some_and(|(_, x, y, _)| {
                    self.pointer.0 < x - 2
                        || self.pointer.0 >= x + 2
                        || self.pointer.1 < y - 2
                        || self.pointer.1 >= y + 2
                }) {
                    self.last_click = None;
                }
                if pressed {
                    if let Some((popup, anchor)) = self.popup {
                        let popup = self
                            .windows
                            .iter()
                            .flatten()
                            .find(|w| w.id == popup)
                            .copied();
                        let anchor = self
                            .windows
                            .iter()
                            .flatten()
                            .find(|w| w.id == anchor)
                            .copied();
                        if let (Some(popup), Some(anchor)) = (popup, anchor) {
                            if !contains(self.clipped_bounds(popup), self.pointer)
                                && !contains(self.clipped_bounds(anchor), self.pointer)
                            {
                                self.popup = None;
                                self.send(popup, 0x1f, 0, 0, 0)?;
                            }
                        } else {
                            self.popup = None;
                        }
                    }
                }
                if let Some((id, flag, was_inside)) = self.size_press {
                    let window = self
                        .windows
                        .iter()
                        .flatten()
                        .find(|w| w.id == id)
                        .copied()
                        .ok_or(Error::Handle)?;
                    let inside = self.visible(window)
                        && self.input_enabled(window)
                        && window.size_buttons & flag != 0
                        && self.caption_button(window) == Some(flag);
                    if up {
                        self.hot_caption = None;
                        self.cancel_close()?;
                        if inside {
                            let command = if flag == 0x20000 {
                                0xf020
                            } else if window.maximized {
                                0xf120
                            } else {
                                0xf030
                            };
                            self.send(window, 0x112, command, 0, 0)?;
                        }
                    } else if inside != was_inside {
                        self.hot_caption = None;
                        self.size_press = Some((id, flag, inside));
                        self.repaint_frame(window)?;
                    }
                    self.buttons = p.buttons;
                    return Ok(true);
                }
                if let Some((id, was_inside)) = self.close_press {
                    let window = self
                        .windows
                        .iter()
                        .flatten()
                        .find(|w| w.id == id)
                        .copied()
                        .ok_or(Error::Handle)?;
                    let inside = self.visible(window)
                        && self.input_enabled(window)
                        && window.close_enabled
                        && self.caption_button(window) == Some(frame::CLOSE);
                    if up {
                        self.hot_caption = None;
                        self.cancel_close()?;
                        if inside {
                            self.send(window, 0x10, 0, 0, 0)?;
                        }
                    } else if inside != was_inside {
                        self.hot_caption = None;
                        self.close_press = Some((id, inside));
                        self.repaint_frame(window)?;
                    }
                    self.buttons = p.buttons;
                    return Ok(true);
                }
                if let Some((id, dx, dy)) = self.drag {
                    if let Some(window) = self.windows.iter_mut().flatten().find(|w| w.id == id) {
                        let before = (window.x, window.y);
                        window.x = (self.pointer.0 - dx)
                            .clamp(32 - window.width as i32, self.width as i32 - 32);
                        window.y = (self.pointer.1 - dy).clamp(
                            0,
                            self.height as i32
                                - (deados_abi::FRAME_BORDER + deados_abi::CAPTION_HEIGHT),
                        );
                        let window = *window;
                        if (window.x, window.y) != before {
                            self.drag_event(&window);
                            self.window_event(events::LOCATION_CHANGED, &window);
                        }
                        changed = true;
                    }
                    if p.buttons & 1 == 0 {
                        self.end_drag();
                    }
                    self.buttons = p.buttons;
                    return Ok(changed);
                }
                if let Some((id, hit)) = self.resize_press {
                    if let Some(window) =
                        self.windows.iter().flatten().find(|w| w.id == id).copied()
                    {
                        if !self.visible(window) || !self.input_enabled(window) || window.maximized
                        {
                            self.cancel_resize()?;
                        } else if up {
                            self.resize_press = None;
                            self.send(window, 0xa2, u64::from(hit), self.screen_pointer(), 0)?;
                        } else if self.pointer != previous {
                            self.send(window, 0xa0, u64::from(hit), self.screen_pointer(), 0)?;
                        }
                    } else {
                        self.resize_press = None;
                    }
                    self.buttons = p.buttons;
                    return Ok(changed);
                }
                let captured = self
                    .windows
                    .iter()
                    .flatten()
                    .find(|w| w.id == self.capture && self.visible(**w) && self.input_enabled(**w))
                    .copied();
                let hit = self
                    .top_at(self.pointer)
                    .map(|w| self.hit_child(w, self.pointer));
                if self.appearance.modern() {
                    changed |= self.update_caption_hover(hit.filter(|_| captured.is_none()))?;
                }
                if let Some(window) = captured.or(hit) {
                    if !self.input_enabled(window) {
                        self.buttons = p.buttons;
                        return Ok(false);
                    }
                    if pressed {
                        self.last_input_owner = window.owner;
                    }
                    if pressed && !self.root_window(window).no_activate && captured.is_none() {
                        let root = self.root_window(window);
                        self.grant_foreground(root)?;
                        let focused = self
                            .windows
                            .iter()
                            .flatten()
                            .find(|w| w.id == self.focus)
                            .copied();
                        if focused.is_none_or(|focus| self.root_window(focus).id != root.id) {
                            self.activate(root)?;
                        } else {
                            let index = self.index(root.owner, root.id)?;
                            self.z += 1;
                            self.windows[index].as_mut().unwrap().z = self.z;
                            self.foreground_event();
                        }
                        changed = true;
                    }
                    let origin = self.origin(window);
                    let (left, top, _, _) = window.insets();
                    let menu_top = origin.1 + window.border as i32 + deados_abi::CAPTION_HEIGHT;
                    let sizing = if captured.is_none() {
                        self.resize_hit(window)
                    } else {
                        0
                    };
                    if sizing != 0 {
                        if down {
                            self.send(window, 0xa1, u64::from(sizing), self.screen_pointer(), 0)?;
                            self.resize_press = Some((window.id, sizing));
                        }
                    } else if captured.is_none()
                        && window.menu_bar
                        && self.pointer.1 >= menu_top
                        && self.pointer.1 < menu_top + deados_abi::MENU_BAR_HEIGHT
                        && self.pointer.0 >= origin.0 + window.border as i32
                        && self.pointer.0 < origin.0 + window.width as i32 - window.border as i32
                    {
                        let position = (u64::from(self.pointer.1 as u16) << 16)
                            | u64::from(self.pointer.0 as u16);
                        if down || up {
                            self.send(
                                window,
                                if down { 0xa1 } else { 0xa2 },
                                5,
                                position as i64,
                                0,
                            )?;
                        }
                    } else if captured.is_none()
                        && window.caption
                        && self.pointer.1 < origin.1 + top as i32
                    {
                        let local = (self.pointer.0 - origin.0, self.pointer.1 - origin.1);
                        if down {
                            if let Some(button) = self.caption_button(window) {
                                if button == frame::CLOSE && window.close_enabled {
                                    self.close_press = Some((window.id, true));
                                    self.repaint_frame(window)?;
                                    changed = true;
                                } else if window.size_buttons & button != 0 {
                                    self.size_press = Some((window.id, button, true));
                                    self.repaint_frame(window)?;
                                    changed = true;
                                }
                            } else if local.0 >= deados_abi::FRAME_BORDER
                                && local.0 < window.width as i32 - deados_abi::FRAME_BORDER
                                && local.1 >= deados_abi::FRAME_BORDER
                                && local.1 < top as i32
                            {
                                self.drag = Some((window.id, local.0, local.1));
                            }
                        }
                    } else {
                        let x = self.pointer.0 - origin.0 - left as i32;
                        let y = self.pointer.1 - origin.1 - top as i32;
                        let packed = ((u64::from(y as u16) << 16) | u64::from(x as u16)) as i64;
                        let buttons = self.mouse_keys(p.buttons);
                        if captured.is_some() || x >= 0 && y >= 0 {
                            if self.pointer != previous {
                                self.send(window, 0x200, buttons, packed, 0)?;
                            }
                            if down || up {
                                let double = down
                                    && window.double_clicks
                                    && previous_click.is_some_and(|(id, x, y, time)| {
                                        id == window.id
                                            && self.input_time.wrapping_sub(time) <= deados_abi::DOUBLE_CLICK_MS
                                            && self.pointer.0 >= x - 2
                                            && self.pointer.0 < x + 2
                                            && self.pointer.1 >= y - 2
                                            && self.pointer.1 < y + 2
                                    });
                                if down && !double {
                                    self.last_click = Some((
                                        window.id,
                                        self.pointer.0,
                                        self.pointer.1,
                                        self.input_time,
                                    ));
                                }
                                self.send(
                                    window,
                                    if double {
                                        0x203
                                    } else if down {
                                        0x201
                                    } else {
                                        0x202
                                    },
                                    buttons,
                                    packed,
                                    0,
                                )?;
                            }
                            for (transition, message) in [
                                (right_pressed, 0x204),
                                (right_released, 0x205),
                                (middle_pressed, 0x207),
                                (middle_released, 0x208),
                            ] {
                                if transition {
                                    self.send(window, message, buttons, packed, 0)?;
                                }
                            }
                        }
                    }
                }
                self.buttons = p.buttons;
            }
            Event::Key(key) => {
                if key.pressed {
                    self.startup_grants.fill(None);
                }
                if key.pressed
                    && key.virtual_key == 27
                    && (self.close_press.is_some()
                        || self.size_press.is_some()
                        || self.resize_press.is_some())
                {
                    self.cancel_close()?;
                    self.cancel_resize()?;
                    return Ok(true);
                }
                let alt_before = self.keys[18];
                let previous = self
                    .keys
                    .get(key.virtual_key as usize)
                    .copied()
                    .unwrap_or(false);
                self.caps_lock = key.modifiers.caps_lock();
                let vk = usize::from(key.virtual_key);
                if (16..=18).contains(&vk) {
                    let left = 0xa0 + (vk - 16) * 2;
                    let right = if vk == 16 { key.scan == 0x36 } else { key.extended };
                    self.set_physical_key(left + usize::from(right), key.pressed);
                    self.set_physical_key(vk, self.keys[left] || self.keys[left + 1]);
                } else if vk < 256 {
                    self.set_physical_key(vk, key.pressed);
                }
                let focus = self
                    .windows
                    .iter()
                    .flatten()
                    .find(|w| w.id == self.focus && self.visible(**w) && self.input_enabled(**w))
                    .copied();
                if key.pressed
                    && focus.is_none_or(|w| self.application_hotkeys(w.owner))
                    && self.hotkey(key.virtual_key, previous)?
                {
                    return Ok(true);
                }
                if let Some(window) = focus
                    && key.pressed
                {
                    self.last_input_owner = window.owner;
                    changed |= self.grant_foreground(self.root_window(window))?;
                    self.foreground_event();
                }
                let alt = self.keys[18] || key.virtual_key == 18 && alt_before;
                let system = alt || key.virtual_key == 121;
                let packet = deados_abi::raw_input::Keyboard {
                    scan: key.scan,
                    flags: u8::from(!key.pressed) | u8::from(key.extended) << 1,
                    virtual_key: key.virtual_key as u8,
                    system,
                    sink: false,
                };
                self.raw_keyboard(packet, focus)?;
                if let Some(window) = focus
                    && self.legacy_keys(window.owner)
                {
                    let lparam = 1
                        | (i64::from(key.scan) << 16)
                        | (i64::from(key.extended) << 24)
                        | (i64::from(alt) << 29)
                        | (i64::from(previous) << 30)
                        | (i64::from(!key.pressed) << 31);
                    self.send(
                        window,
                        if system {
                            if key.pressed { 0x104 } else { 0x105 }
                        } else if key.pressed {
                            0x100
                        } else {
                            0x101
                        },
                        u64::from(key.virtual_key),
                        lparam,
                        key.character.map_or(0, |c| 0x80000000 | u32::from(c)),
                    )?;
                }
            }
            Event::Lost(_) => {
                self.startup_grants.fill(None);
                self.last_click = None;
                if let Some(window) = self
                    .windows
                    .iter()
                    .flatten()
                    .find(|w| w.id == self.capture)
                    .copied()
                {
                    self.release_capture(window.owner)?;
                }
                self.buttons = 0;
                self.keys.fill(false);
                self.pressed_keys.fill(0);
                self.caps_lock = false;
                self.end_drag();
                self.cancel_resize()?;
            }
        }
        Ok(changed)
    }
}
