//! Per-owner cursor state, one-shot client mouse tracking and caption flashing.
use super::*;
use crate::{drivers::input::PointerEvent, win32k::user::Shape};

#[derive(Clone, Copy)]
struct Settings {
    owner: u32,
    shape: Shape,
    count: i32,
}
#[derive(Clone, Copy)]
struct Track {
    owner: u32,
    window: u32,
    flags: u32,
    delay: u32,
    anchor: (i32, i32),
    due: u64,
}
#[derive(Clone, Copy)]
struct Flash {
    owner: u32,
    window: u32,
    original: bool,
    left: Option<u64>,
    until_active: bool,
    delay: u64,
    due: u64,
}
pub(super) struct Pointers {
    settings: [Option<Settings>; 64],
    tracking: [Option<Track>; 32],
    flashes: [Option<Flash>; 32],
}
impl Pointers {
    pub(super) const fn new() -> Self {
        Self {
            settings: [None; 64],
            tracking: [None; 32],
            flashes: [None; 32],
        }
    }
    pub(super) fn remove_owner(&mut self, owner: u32) {
        for entry in &mut self.settings {
            if entry.is_some_and(|s| s.owner == owner) {
                *entry = None;
            }
        }
    }
    pub(super) fn destroy(&mut self, window: u32) {
        for entry in &mut self.tracking {
            if entry.is_some_and(|s| s.window == window) {
                *entry = None;
            }
        }
        for entry in &mut self.flashes {
            if entry.is_some_and(|s| s.window == window) {
                *entry = None;
            }
        }
    }
    fn settings(&mut self, owner: u32) -> Result<&mut Settings, Error> {
        let i = self
            .settings
            .iter()
            .position(|v| v.is_some_and(|s| s.owner == owner))
            .or_else(|| self.settings.iter().position(Option::is_none))
            .ok_or(Error::Capacity)?;
        Ok(self.settings[i].get_or_insert(Settings {
            owner,
            count: 0,
            shape: Shape::Arrow,
        }))
    }
}
impl Session<'_> {
    pub(super) fn selected_shape(&self, id: u32) -> Shape {
        let Some(window) = self.windows.iter().flatten().find(|w| w.id == id) else {
            return Shape::Arrow;
        };
        let Some(s) = self
            .pointers
            .settings
            .iter()
            .flatten()
            .find(|s| s.owner == window.owner)
        else {
            return Shape::Arrow;
        };
        if s.count < 0 {
            Shape::Hidden
        } else if id == self.capture
            || hierarchy::contains(self.client_bounds(*window), self.pointer)
        {
            s.shape
        } else {
            Shape::Arrow
        }
    }
    pub fn select_cursor(
        &mut self,
        owner: u32,
        id: u64,
        glyph: Option<deados_abi::CursorGlyph>,
    ) -> Result<(), Error> {
        let shape = match id {
            0 => Shape::Hidden,
            1 => Shape::Custom(
                glyph
                    .filter(|g| g.hot_x < 16 && g.hot_y < 16)
                    .ok_or(Error::Geometry)?,
            ),
            32512 => Shape::Arrow,
            32513 => Shape::IBeam,
            32515 => Shape::Cross,
            32642 => Shape::SizeNwse,
            32643 => Shape::SizeNesw,
            32644 => Shape::SizeWe,
            32645 => Shape::SizeNs,
            _ => return Err(Error::Handle),
        };
        self.pointers.settings(owner)?.shape = shape;
        Ok(())
    }
    pub fn show_cursor(&mut self, owner: u32, show: bool) -> Result<i32, Error> {
        let state = self.pointers.settings(owner)?;
        state.count = state.count.saturating_add(if show { 1 } else { -1 });
        Ok(state.count)
    }
    /// The device motion that moves the pointer to (x, y) on the screen.
    pub fn warp_event(&self, x: i32, y: i32) -> Event {
        let dx = x.clamp(0, self.width as i32 - 1) - self.pointer.0;
        let dy = self.pointer.1 - y.clamp(0, self.height as i32 - 1);
        Event::Pointer(PointerEvent {
            dx: dx as i16,
            dy: dy as i16,
            buttons: self.buttons,
            wheel: 0,
            x_overflow: false,
            y_overflow: false,
        })
    }
    /// Move the pointer as device motion would. True when the desktop
    /// must be presented, as for input_at.
    pub fn warp(&mut self, x: i32, y: i32, now: u64) -> Result<bool, Error> {
        self.input_at(self.warp_event(x, y), now)
    }
    pub fn track(
        &mut self,
        owner: u32,
        [window, flags, delay]: [u32; 3],
        now: u64,
    ) -> Result<[u32; 3], Error> {
        let slots = &self.pointers.tracking;
        let found = slots
            .iter()
            .position(|entry| entry.is_some_and(|t| t.owner == owner));
        if flags == 0x40000000 {
            return Ok(found
                .and_then(|i| slots[i])
                .map_or([0; 3], |t| [t.window, t.flags, t.delay]));
        }
        self.index(owner, window)?;
        if flags & !0x80000003 != 0 || flags & 3 == 0 {
            return Err(Error::Geometry);
        }
        let Some(i) = found.or_else(|| slots.iter().position(Option::is_none)) else {
            return Err(Error::Capacity);
        };
        let previous = slots[i].filter(|t| t.window == window);
        if flags & 0x80000000 != 0 {
            if let Some(mut t) = previous {
                t.flags &= !flags;
                self.pointers.tracking[i] = (t.flags != 0).then_some(t);
            }
        } else {
            let delay = if matches!(delay, 0 | u32::MAX) {
                400
            } else {
                delay
            };
            let mut item = previous.unwrap_or(Track {
                owner,
                window,
                flags: 0,
                delay,
                anchor: self.pointer,
                due: now.saturating_add(delay as u64),
            });
            item.flags |= flags;
            if flags & 1 != 0 {
                item.delay = delay;
                item.anchor = self.pointer;
                item.due = now.saturating_add(delay as u64);
            }
            self.pointers.tracking[i] = Some(item);
            self.track_pointer(now);
        }
        Ok([window, flags, delay])
    }
    pub(super) fn track_pointer(&mut self, now: u64) {
        if self.pointers.tracking.iter().all(Option::is_none) {
            return;
        }
        let hit = self.window_at_point(self.pointer);
        for i in 0..self.pointers.tracking.len() {
            let Some(mut t) = self.pointers.tracking[i] else {
                continue;
            };
            let Ok(index) = self.index(t.owner, t.window) else {
                self.pointers.tracking[i] = None;
                continue;
            };
            let w = self.windows[index].unwrap();
            let client = self.client_bounds(w);
            if hit != w.id || !hierarchy::contains(client, self.pointer) {
                if t.flags & 2 == 0 || self.send(w, 0x2a3, 0, 0, 0).is_ok() {
                    t.flags = 0;
                }
            } else if t.flags & 1 != 0 {
                if (self.pointer.0 - t.anchor.0).abs() >= 2
                    || (self.pointer.1 - t.anchor.1).abs() >= 2
                {
                    t.anchor = self.pointer;
                    t.due = now.saturating_add(t.delay as u64);
                } else if now >= t.due {
                    let pos = (self.pointer.0 - client.left) as u16 as u32
                        | (((self.pointer.1 - client.top) as u32) << 16);
                    let keys = self.mouse_keys(self.buttons);
                    if self
                        .send(w, 0x2a1, keys, i64::from(pos), 0)
                        .is_ok()
                    {
                        t.flags &= !1;
                    }
                }
            }
            self.pointers.tracking[i] = (t.flags != 0).then_some(t);
        }
    }

    pub fn flash(
        &mut self,
        owner: u32,
        [window, flags, count, timeout]: [u32; 4],
        now: u64,
    ) -> Result<bool, Error> {
        let w = self.windows[self.index(owner, window)?].unwrap();
        if !w.caption || !matches!(flags, 0 | 1 | 5 | 13) {
            return Err(Error::Geometry);
        }
        let previous = w.caption_active;
        let slots = &self.pointers.flashes;
        let found = slots
            .iter()
            .position(|s| s.is_some_and(|f| f.window == window));
        if flags == 0 {
            if let Some(i) = found {
                self.pointers.flashes[i] = None;
                self.caption_activation(owner, window, self.foreground_window() == window, true)?;
            }
            return Ok(previous);
        }
        let index = found
            .or_else(|| slots.iter().position(Option::is_none))
            .ok_or(Error::Capacity)?;
        let delay = if timeout == 0 {
            500
        } else {
            u64::from(timeout)
        };
        let original = slots[index].map_or(previous, |f| f.original);
        let until_active = flags == 13;
        if until_active && self.foreground_window() == window {
            self.pointers.flashes[index] = None;
            self.caption_activation(owner, window, true, true)?;
        } else {
            self.caption_activation(owner, window, !original, true)?;
            self.pointers.flashes[index] = Some(Flash {
                owner,
                window,
                original,
                until_active,
                left: (flags == 1).then_some(2 * u64::from(count.max(1)) - 1),
                delay,
                due: now.saturating_add(delay),
            });
        }
        Ok(previous)
    }
    pub(super) fn flash_tick(&mut self, now: u64) -> bool {
        let mut redraw = false;
        for i in 0..self.pointers.flashes.len() {
            let Some(mut f) = self.pointers.flashes[i] else {
                continue;
            };
            if now < f.due {
                continue;
            }
            let Ok(index) = self.index(f.owner, f.window) else {
                self.pointers.flashes[i] = None;
                continue;
            };
            let finish =
                f.left == Some(1) || (f.until_active && self.foreground_window() == f.window);
            let active = if finish {
                self.foreground_window() == f.window
            } else {
                !self.windows[index].unwrap().caption_active
            };
            if self
                .caption_activation(f.owner, f.window, active, true)
                .is_ok()
            {
                redraw = true;
            }
            f.due = now.saturating_add(f.delay);
            f.left = f.left.map(|n| n - 1);
            self.pointers.flashes[i] = (!finish).then_some(f);
        }
        redraw
    }
}
