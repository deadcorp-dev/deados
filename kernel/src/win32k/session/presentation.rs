//! Windowed BasicRender presents use the same retained client plane as GDI.
//! No caller can address nonclient chrome or write the scanout aperture.
use super::{Cursor, Event, Session};
use crate::graphics::{
    device::{Error, Result},
    render::{Blit, RasterOp},
    surface::{Layout, Surface},
    virtio::Region,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DirectClient {
    pub owner: u32,
    pub window: u32,
    pub paint: u32,
    pub region: Region,
}

impl DirectClient {
    /// Successive paints can have different DCs for the same scanout.
    pub fn same_target(self, next: Self) -> bool {
        self.owner == next.owner && self.window == next.window && self.region == next.region
    }
}

/// First window check that requires ordinary desktop composition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapBlock {
    Window,
    Paint,
    Bounds,
    Invalidated,
    ClientDamage,
    PreviousScene,
    Cursor,
    Child,
    Covered,
}

/// Include every supported cursor glyph and hotspot, even when dispatch
/// selects a different shape at the destination.
fn clear_of_cursor(r: Region, (x, y): (u32, u32)) -> bool {
    let margin = Cursor::MAX_SIDE as u32;
    let near = |start: u32, length, point| {
        (start.saturating_sub(margin)..start.saturating_add(length).saturating_add(margin))
            .contains(&point)
    };
    !near(r.x, r.width, x) || !near(r.y, r.height, y)
}

impl Session<'_> {
    /// Queue-only input can leave the latest color on the GPU. The caller
    /// must still restore before publishing any resulting desktop change.
    pub fn retain_direct_input(
        &self,
        front: Option<DirectClient>,
        staged: Option<DirectClient>,
        cursor: &Cursor,
        event: Event,
    ) -> bool {
        let Some(client) = front.or(staged) else {
            return false;
        };
        if front
            .zip(staged)
            .is_some_and(|(old, next)| !old.same_target(next))
            || !self.clean_frame()
            || self.buttons != 0
            || self.capture != 0
            || self.drag.is_some()
            || self.resize_press.is_some()
            || self.size_press.is_some()
            || self.close_press.is_some()
        {
            return false;
        }
        match event {
            Event::Key(_) => cursor.retained_shape(self.cursor_shape()),
            // Cursor hide and show flush separately. A jump across the
            // client only touches the two endpoint rectangles.
            Event::Pointer(p) if p.buttons == 0 && !p.x_overflow && !p.y_overflow => {
                // The cursor reads the last published color. Staging
                // captures draw inputs without replacing that color.
                if front.is_some() {
                    return true;
                }
                let next = cursor.relative_position(i32::from(p.dx), -i32::from(p.dy));
                clear_of_cursor(client.region, cursor.position())
                    && clear_of_cursor(client.region, next)
            }
            _ => false,
        }
    }

    /// A complete client with one active paint can receive the GPU color
    /// plane in its writable surface. The compositor still sees the old
    /// snapshot until EndPaint, even when a retained DC issued the swap.
    pub fn paint_client(&self, owner: u32, dc: u32) -> Option<DirectClient> {
        let (dc, w) = self.dc_window(owner, dc).ok()?;
        if dc.menu
            || dc.outer
            || w.owner != owner
            || w.child
            || w.transparent
            || w.region.is_some()
            || !self.visible(w)
            || w.unpainted
        {
            return None;
        }
        let snapshot = w.paint_snapshot?;
        let mut paints = self
            .contexts
            .iter()
            .flatten()
            .filter(|c| c.window == w.id && c.painting);
        let paint = paints.next()?.id;
        if paints.next().is_some() || snapshot.unpainted {
            return None;
        }
        let r = self.client_bounds(w);
        if r.left < 0
            || r.top < 0
            || r.right > self.width as i32
            || r.bottom > self.height as i32
            || r.right - r.left != snapshot.width as i32
            || r.bottom - r.top != snapshot.height as i32
        {
            return None;
        }
        let region = Region {
            x: r.left as u32,
            y: r.top as u32,
            width: snapshot.width,
            height: snapshot.height,
        };
        Some(DirectClient {
            owner,
            window: w.id,
            paint,
            region,
        })
    }

    /// Only an unobstructed client on a clean desktop can skip composition.
    pub fn direct_client(&self, owner: u32, dc: u32, cursor: &Cursor) -> Option<DirectClient> {
        if !self.clean_frame() {
            return None;
        }
        let client = self.paint_client(owner, dc)?;
        self.unobstructed(client, cursor).ok()
    }

    /// DXGI can replace a complete client outside BeginPaint. Never bypass
    /// an active paint snapshot, including one owned by another DC.
    pub fn swap_client(
        &self,
        owner: u32,
        window: u32,
        cursor: &Cursor,
    ) -> core::result::Result<DirectClient, SwapBlock> {
        let w = self.windows[self.index(owner, window).map_err(|_| SwapBlock::Window)?]
            .ok_or(SwapBlock::Window)?;
        if w.child || w.transparent || w.region.is_some() || !self.visible(w) || w.unpainted {
            return Err(SwapBlock::Window);
        }
        if w.paint_snapshot.is_some() {
            return Err(SwapBlock::Paint);
        }
        let r = self.client_bounds(w);
        if r.left < 0
            || r.top < 0
            || r.right > self.width as i32
            || r.bottom > self.height as i32
            || r.right <= r.left
            || r.bottom <= r.top
        {
            return Err(SwapBlock::Bounds);
        }
        let region = Region {
            x: r.left as u32,
            y: r.top as u32,
            width: (r.right - r.left) as u32,
            height: (r.bottom - r.top) as u32,
        };
        self.check_swap_frame(w, r)?;
        self.unobstructed(
            DirectClient {
                owner,
                window,
                paint: 0,
                region,
            },
            cursor,
        )
    }

    fn unobstructed(
        &self,
        client: DirectClient,
        cursor: &Cursor,
    ) -> core::result::Result<DirectClient, SwapBlock> {
        let slot = self
            .index(client.owner, client.window)
            .map_err(|_| SwapBlock::Window)?;
        let w = self.windows[slot].ok_or(SwapBlock::Window)?;
        let r = self.client_bounds(w);
        if !cursor.retained_shape(self.cursor_shape()) {
            return Err(SwapBlock::Cursor);
        }
        let key = self.stack_key(w);
        for &other in self.windows.iter().flatten() {
            if other.id == w.id || !self.visible(other) {
                continue;
            }
            if other.child {
                if self.root_window(other).id == w.id {
                    return Err(SwapBlock::Child);
                }
                continue;
            }
            if self.stack_key(other) >= key
                && other.x < r.right
                && other.y < r.bottom
                && other.x + other.width as i32 > r.left
                && other.y + other.height as i32 > r.top
            {
                return Err(SwapBlock::Covered);
            }
        }
        Ok(client)
    }

    /// A published image also belongs to the snapshot captured by a
    /// subsequent BeginPaint. A staged replacement belongs only to the
    /// writable client until EndPaint.
    pub fn restore_client(
        &mut self,
        client: DirectClient,
        bytes: &[u8],
        published: bool,
    ) -> Option<()> {
        // The published front may outlive its DC. An uncommitted
        // replacement must still belong to the same active paint.
        if !published && self.paint_client(client.owner, client.paint) != Some(client) {
            return None;
        }
        let w = self.windows[self.index(client.owner, client.window).ok()?]?;
        let region = client.region;
        let (l, t, r, b) = w.insets();
        let pitch = w.width as usize * 4;
        let row = region.width as usize * 4;
        if w.width as usize != l + r + region.width as usize
            || w.height as usize != t + b + region.height as usize
            || bytes.len() != row * region.height as usize
            || row == 0
        {
            return None;
        }
        if published && let Some(s) = w.paint_snapshot {
            if s.width != region.width || s.height != region.height {
                return None;
            }
            self.arena
                .get_mut(s.offset..s.offset + bytes.len())?
                .copy_from_slice(bytes);
        }
        for (y, src) in bytes.chunks_exact(row).enumerate() {
            let dst = w.offset + (t + y) * pitch + l * 4;
            self.arena.get_mut(dst..dst + row)?.copy_from_slice(src);
        }
        Some(())
    }

    pub fn present_client(
        &mut self,
        owner: u32,
        window: u32,
        bytes: &[u8],
        layout: Layout,
        blit: Blit,
    ) -> Result<()> {
        let index = self
            .index(owner, window)
            .map_err(|_| Error::InvalidHandle)?;
        let w = self.windows[index].unwrap();
        if w.paint_snapshot.is_some() {
            return Err(Error::Busy);
        }
        if blit.op != RasterOp::Copy {
            return Err(Error::Unsupported);
        }
        let client = self
            .client_rect(owner, window)
            .map_err(|_| Error::InvalidHandle)?;
        if client.right <= 0 || client.bottom <= 0 {
            return Err(Error::InvalidParameter);
        }
        let (left, top, ..) = w.insets();
        let pitch = w.width as usize * 4;
        let start = w.offset + top * pitch + left * 4;
        let storage = self
            .arena
            .get_mut(start..w.offset + w.bytes)
            .ok_or(Error::Lost)?;
        let mut dst = Surface::new(storage, client.right as u32, client.bottom as u32, pitch)
            .map_err(|_| Error::Lost)?;
        let copied = dst
            .blit(bytes, layout, blit)
            .map_err(|_| Error::InvalidParameter)?;
        if copied != 0 {
            self.windows[index].as_mut().unwrap().unpainted = false;
            let r = blit
                .target
                .clipped((client.right as u32, client.bottom as u32))
                .unwrap();
            self.damage_plane(
                w,
                left,
                top,
                deados_abi::Rect {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                },
            );
        }
        Ok(())
    }
}
