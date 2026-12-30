//! Common and private device contexts. A private DC retains its selections
//! until its window is destroyed.
use super::{Error, Font, GdiObject, PaintSnapshot, Session, Window};

// Stock handles occupy a disjoint namespace from allocated session handles
// and COLOR_* brush pseudo-handles. This descriptor uses the packaged font.
pub(super) const SYSTEM_FONT: GdiObject = GdiObject {
    id: 0x4000000d,
    owner: 0,
    kind: 1,
    value: Font::system_selection(),
    delete_pending: false,
};

pub(super) const GUI_FONT: GdiObject = GdiObject {
    id: 0x40000011,
    owner: 0,
    kind: 1,
    value: Font::gui_selection(),
    delete_pending: false,
};

#[derive(Clone, Copy)]
pub(super) struct DeviceContext {
    pub(super) id: u32,
    pub owner: u32,
    // The HDC belongs to its caller, even when the target belongs to
    // the caller's parent process. Only the target owns the surface.
    pub(super) window_owner: u32,
    pub window: u32,
    pub menu: bool,
    created_display: bool,
    private: bool,
    pub(super) outer: bool,
    pub painting: bool,
    pub dirty: bool,
    pub font: u32,
    pub text_color: u32,
    pub background_color: u32,
    pub background_mode: u32,
    stretch_mode: u32,
}

impl DeviceContext {
    pub(super) fn geometry(self, window: Window) -> (usize, usize, deados_abi::Rect) {
        let (left, top, right, bottom) = window.insets();
        if self.outer {
            (
                0,
                0,
                deados_abi::Rect {
                    left: 0,
                    top: 0,
                    right: window.width as i32,
                    bottom: window.height as i32,
                },
            )
        } else if self.menu {
            (
                left,
                top - deados_abi::MENU_BAR_HEIGHT as usize,
                deados_abi::Rect {
                    left: 0,
                    top: 0,
                    right: window.width as i32 - (left + right) as i32,
                    bottom: deados_abi::MENU_BAR_HEIGHT,
                },
            )
        } else {
            (
                left,
                top,
                deados_abi::Rect {
                    left: 0,
                    top: 0,
                    right: window.width as i32 - (left + right) as i32,
                    bottom: window.height as i32 - (top + bottom) as i32,
                },
            )
        }
    }
}

impl Session<'_> {
    pub fn stock_object(&self, index: u32) -> Result<u32, Error> {
        match index {
            13 => Ok(SYSTEM_FONT.id),
            17 => Ok(GUI_FONT.id),
            _ => Err(Error::Handle),
        }
    }
    pub fn dc_attributes(&self, owner: u32, id: u32) -> Result<deados_abi::DcAttributes, Error> {
        let dc = self.contexts[self.dc_index(owner, id)?].unwrap();
        Ok(deados_abi::DcAttributes {
            font: dc.font,
            text_color: dc.text_color,
            background_color: dc.background_color,
            background_mode: dc.background_mode,
            stretch_mode: dc.stretch_mode,
        })
    }

    pub fn restore_attributes(
        &mut self,
        owner: u32,
        id: u32,
        state: deados_abi::DcAttributes,
    ) -> Result<(), Error> {
        let index = self.dc_index(owner, id)?;
        // Validate the entire caller-supplied snapshot before touching the DC.
        // Paint transactions, damage and ownership never travel with it.
        if !matches!(state.background_mode, 1 | 2)
            || !matches!(state.stretch_mode, 1..=3)
            || (state.text_color | state.background_color) > 0xffffff
        {
            return Err(Error::Geometry);
        }
        if self.object(owner, state.font, 1)?.delete_pending
            && self.contexts[index].unwrap().font != state.font
        {
            return Err(Error::Handle);
        }
        let dc = self.contexts[index].as_mut().unwrap();
        dc.font = state.font;
        dc.text_color = state.text_color;
        dc.background_color = state.background_color;
        dc.background_mode = state.background_mode;
        dc.stretch_mode = state.stretch_mode;
        self.reap_deleted_fonts();
        Ok(())
    }
    pub fn acquire_dc(&mut self, owner: u32, window: u32) -> Result<u32, Error> {
        let w = self.windows[self.index(owner, window)?].unwrap();
        if !w.own_dc {
            return self.allocate_dc(owner, window, false);
        }
        if let Some(dc) = self.private_dc(owner, window) {
            return Ok(dc);
        }
        let id = self.allocate_dc(owner, window, false)?;
        let index = self.dc_index(owner, id)?;
        self.contexts[index].as_mut().unwrap().private = true;
        Ok(id)
    }
    /// The caller has verified the process relationship and desktop access.
    /// Allocate a new common DC without lending another process's selections.
    pub fn acquire_child_dc(
        &mut self,
        caller: u32,
        parent: u32,
        window: u32,
    ) -> Result<u32, Error> {
        let w = self.windows[self.index(parent, window)?].unwrap();
        if !w.child || w.own_dc {
            return Err(Error::Owner);
        }
        let id = self.allocate_dc(caller, window, false)?;
        let index = self.dc_index(caller, id)?;
        self.contexts[index].as_mut().unwrap().window_owner = parent;
        Ok(id)
    }
    pub fn private_dc(&self, owner: u32, window: u32) -> Option<u32> {
        self.contexts.iter().flatten()
            .find(|dc| dc.owner == owner && dc.window == window && dc.private)
            .map(|dc| dc.id)
    }
    pub fn acquire_cached_dc(&mut self, owner: u32, window: u32) -> Result<u32, Error> {
        self.index(owner, window)?;
        self.allocate_dc(owner, window, false)
    }
    // Screen DCs support font selection and measurement. Raster operations
    // require dc_window(), which rejects the absence of a backing HWND.
    pub fn screen_dc(&mut self, owner: u32, created: bool) -> Result<u32, Error> {
        self.allocate_dc(owner, 0, created)
    }
    /// None denotes a DC created independently of any window. A borrowed
    /// screen DC uses the desktop sentinel (zero) in the session.
    pub fn window_from_dc(&self, owner: u32, id: u32) -> Result<Option<u32>, Error> {
        let dc = self.contexts[self.dc_index(owner, id)?].unwrap();
        Ok((!dc.created_display).then_some(dc.window))
    }
    fn allocate_dc(&mut self, owner: u32, window: u32, created_display: bool) -> Result<u32, Error> {
        let index = self
            .contexts
            .iter()
            .position(Option::is_none)
            .ok_or(Error::Capacity)?;
        let id = self.id()?;
        self.contexts[index] = Some(DeviceContext {
            id,
            owner,
            window_owner: owner,
            window,
            menu: false,
            created_display,
            private: false,
            outer: false,
            painting: false,
            dirty: false,
            font: SYSTEM_FONT.id,
            text_color: 0,
            background_color: 0xffffff,
            background_mode: 2,
            stretch_mode: 1,
        });
        Ok(id)
    }
    /// BeginPaint starts a per-window publication transaction. While any
    /// paint DC is alive the compositor sees the retained client image;
    /// other windows, decorations and cursor can still be updated.
    pub fn acquire_paint_dc(&mut self, owner: u32, window: u32) -> Result<u32, Error> {
        let index = self.index(owner, window)?;
        let w = self.windows[index].unwrap();
        let dc = self.acquire_dc(owner, window)?;
        // A private DC carries a single update clip. Refuse a nested
        // transaction before it can retire the outer snapshot.
        let dc_index = self.dc_index(owner, dc)?;
        if self.contexts[dc_index].unwrap().painting {
            return Err(Error::Capacity);
        }
        if w.paint_snapshot.is_none() {
            let (left, top, right, bottom) = w.insets();
            let width = w.width as usize - left - right;
            let height = w.height as usize - top - bottom;
            let pitch = width * 4;
            let bytes = pitch * height;
            let offset = match self.surface_space(bytes, None) {
                Ok(offset) => offset,
                Err(e) => {
                    self.release_dc(owner, dc)?;
                    return Err(e);
                }
            };
            for y in 0..height {
                let source = w.offset + ((top + y) * w.width as usize + left) * 4;
                self.arena
                    .copy_within(source..source + pitch, offset + y * pitch);
            }
            self.windows[index].as_mut().unwrap().paint_snapshot = Some(PaintSnapshot {
                unpainted: w.unpainted,
                offset,
                bytes,
                width: width as u32,
                height: height as u32,
            });
        }
        self.contexts[dc_index].as_mut().unwrap().painting = true;
        Ok(dc)
    }
    pub fn stretch_mode(&mut self, owner: u32, dc: u32, mode: u64) -> Result<u32, Error> {
        if !matches!(mode, 0..=3) {
            return Err(Error::Geometry);
        }
        let index = self.dc_index(owner, dc)?;
        let dc = self.contexts[index].as_mut().unwrap();
        let old = dc.stretch_mode;
        if mode != 0 {
            dc.stretch_mode = mode as u32;
        }
        Ok(old)
    }
    pub fn acquire_window_dc(&mut self, owner: u32, window: u32) -> Result<u32, Error> {
        let dc = self.acquire_cached_dc(owner, window)?;
        let index = self.dc_index(owner, dc)?;
        self.contexts[index].as_mut().unwrap().outer = true;
        Ok(dc)
    }
    pub fn acquire_menu_dc(&mut self, owner: u32, window: u32) -> Result<u32, Error> {
        if !self.windows[self.index(owner, window)?].unwrap().menu_bar {
            return Err(Error::Geometry);
        }
        let dc = self.acquire_cached_dc(owner, window)?;
        let index = self.dc_index(owner, dc)?;
        self.contexts[index].as_mut().unwrap().menu = true;
        Ok(dc)
    }
    /// A caller may keep a GetDC handle across many complete DIB uploads.
    /// Publish once per upload without ending the DC or its paint transaction.
    pub fn publish_blit(&mut self, owner: u32, dc: u32) -> Result<bool, Error> {
        let index = self.dc_index(owner, dc)?;
        let context = self.contexts[index].unwrap();
        if !context.dirty || context.painting || context.window == 0 {
            return Ok(false);
        }
        let window = self.windows[self.index(context.window_owner, context.window)?].unwrap();
        if !context.menu && window.paint_snapshot.is_some() {
            return Ok(false);
        }
        self.contexts[index].as_mut().unwrap().dirty = false;
        Ok(true)
    }
    /// Whether releasing this context published any visible drawing.
    /// Font measurement and other read-only contexts do not trigger scanout.
    pub fn release_dc(&mut self, owner: u32, dc: u32) -> Result<bool, Error> {
        self.finish_dc(owner, dc, true).map(|(publish, _)| publish)
    }
    /// Return the publication decision and whether GDI selections survive.
    /// A borrowed GetDC on a private painting context does not own the paint.
    pub fn finish_dc(
        &mut self,
        owner: u32,
        dc: u32,
        end_paint: bool,
    ) -> Result<(bool, bool), Error> {
        self.finish_dc_inner(owner, dc, end_paint, false)
    }

    /// EndPaint must retire the snapshot and tell USER whether the DC
    /// survived, even if a GPU fence failed. Only a completed client
    /// copy or an ordinary GDI paint requests desktop publication.
    pub fn finish_scanout(
        &mut self,
        owner: u32,
        dc: u32,
        result: crate::graphics::device::Result<bool>,
    ) -> Result<(bool, bool), Error> {
        if result.is_err() {
            self.invalidate_frame();
        }
        self.finish_dc_inner(owner, dc, true, result != Ok(false))
    }

    fn finish_dc_inner(
        &mut self,
        owner: u32,
        dc: u32,
        end_paint: bool,
        skip_publication: bool,
    ) -> Result<(bool, bool), Error> {
        let index = self.dc_index(owner, dc)?;
        let context = self.contexts[index].unwrap();
        if context.created_display {
            return Err(Error::Handle);
        }
        if context.private {
            if context.painting && !end_paint {
                return Ok((false, true));
            }
            let retained = self.contexts[index].as_mut().unwrap();
            retained.painting = false;
            retained.dirty = false;
        } else {
            self.contexts[index] = None;
        }
        if context.window == 0 {
            self.reap_deleted_fonts();
            return Ok((false, false));
        }
        let window_index = self.index(context.window_owner, context.window)?;
        let w = self.windows[window_index].as_mut().unwrap();
        let publish = if context.painting {
            if self
                .contexts
                .iter()
                .flatten()
                .any(|c| c.window == context.window && c.painting)
            {
                false
            } else {
                w.paint_snapshot = None;
                true
            }
        } else {
            context.dirty && (context.menu || w.paint_snapshot.is_none())
        };
        if context.painting && publish && !skip_publication {
            // Damage recorded during painting may already have been
            // consumed while composing the old snapshot.
            let window = *w;
            self.damage_window(window);
        }
        self.reap_deleted_fonts();
        Ok((publish && !skip_publication, context.private))
    }
    pub fn release_screen_dc(&mut self, owner: u32, dc: u32) -> Result<(), Error> {
        let index = self.dc_index(owner, dc)?;
        if self.contexts[index].unwrap().window != 0 {
            return Err(Error::Handle);
        }
        self.release_dc(owner, dc).map(|_| ())
    }
    pub fn delete_display_dc(&mut self, owner: u32, dc: u32) -> Result<(), Error> {
        let index = self.dc_index(owner, dc)?;
        if !self.contexts[index].unwrap().created_display {
            return Err(Error::Handle);
        }
        self.contexts[index] = None;
        self.reap_deleted_fonts();
        Ok(())
    }
    pub(super) fn mark_dc_dirty(&mut self, owner: u32, dc: u32) -> Result<(), Error> {
        let index = self.dc_index(owner, dc)?;
        let window = self.contexts[index].unwrap().window;
        let slot = self.index(owner, window)?;
        self.windows[slot].as_mut().unwrap().unpainted = false;
        self.damage_window(self.windows[slot].unwrap());
        self.contexts[index].as_mut().unwrap().dirty = true;
        Ok(())
    }
    pub fn current_object(&self, owner: u32, dc: u32, kind: u32) -> Result<u32, Error> {
        let index = self.dc_index(owner, dc)?;
        match kind {
            6 => Ok(self.contexts[index].unwrap().font), // OBJ_FONT
            _ => Err(Error::Handle),
        }
    }
    pub(super) fn dc_index(&self, owner: u32, id: u32) -> Result<usize, Error> {
        let index = self
            .contexts
            .iter()
            .position(|dc| dc.is_some_and(|dc| dc.id == id))
            .ok_or(Error::Handle)?;
        if self.contexts[index].unwrap().owner != owner {
            return Err(Error::Owner);
        }
        Ok(index)
    }
    pub(super) fn dc_window(&self, owner: u32, id: u32) -> Result<(DeviceContext, Window), Error> {
        let dc = self.contexts[self.dc_index(owner, id)?].unwrap();
        Ok((dc, self.windows[self.index(dc.window_owner, dc.window)?].unwrap()))
    }
    pub(super) fn reap_deleted_fonts(&mut self) {
        for object in &mut self.objects {
            if object.is_some_and(|o| {
                o.delete_pending && !self.contexts.iter().flatten().any(|dc| dc.font == o.id)
            }) {
                *object = None;
            }
        }
    }
}
