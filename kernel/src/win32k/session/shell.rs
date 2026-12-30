//! Session-owned copies for the shell host. No foreign pointers or
//! process-local icon handles survive a call into this module.
use super::*;
use deados_abi::{ShellIcon, ShellPath};

#[derive(Default)]
pub(super) struct Host {
    window: u32,
    desktop: u32,
    message: u32,
    icons: [Option<ShellIcon>; 8],
    selection: Option<ShellPath>,
}

impl Session<'_> {
    fn host(&self, owner: Option<u32>) -> Result<Window, Error> {
        let w = self
            .windows
            .iter()
            .flatten()
            .find(|w| w.id == self.shell.window)
            .ok_or(Error::Handle)?;
        if owner.is_some_and(|id| id != w.owner) {
            return Err(Error::Owner);
        }
        Ok(*w)
    }

    pub fn register_shell(&mut self, owner: u32, id: u32, message: u32) -> Result<(), Error> {
        let w = self.windows[self.index(owner, id)?].unwrap();
        if self.shell.window != 0
            || w.child
            || !w.topmost
            || !w.no_activate
            || !(0x8000..=0xbffd).contains(&message)
        {
            return Err(Error::Handle);
        }
        self.shell.window = id;
        self.shell.message = message;
        Ok(())
    }
    pub fn register_shell_desktop(&mut self, owner: u32, id: u32) -> Result<(), Error> {
        self.host(Some(owner))?;
        let w = self.windows[self.index(owner, id)?].unwrap();
        if self.shell.desktop != 0 || w.child || w.message_only || w.topmost {
            return Err(Error::Handle);
        }
        self.shell.desktop = id;
        Ok(())
    }

    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    /// The bar and maximized surfaces compete for the same arena. Reserve
    /// shrinking windows first and check every allocation and notification
    /// before publishing a different work area or repainting any frames.
    pub fn set_appearance(&mut self, owner: u32, appearance: Appearance) -> Result<(), Error> {
        use deados_abi::{MAX_MOVES, MoveWindow, Placement};
        let bar = self.host(Some(owner))?;
        let height = deados_abi::taskbar_height(appearance.modern());
        let work = self.height as i32 - height;
        if work < 0 {
            return Err(Error::Geometry);
        }
        // The two Windows 11 palettes share geometry. Changing only
        // colors must not resize windows or post extra WM_SIZE messages.
        let resize = bar.height as i32 != height;
        if appearance == self.appearance && !resize {
            return Ok(());
        }
        let mut moves = [Placement::default(); MAX_MOVES];
        let mut owners = [0; MAX_MOVES];
        let mut n = 0;
        for shrinking in [true, false].into_iter().filter(|_| resize) {
            for w in self.windows.iter().flatten() {
                let (y, h) = if w.id == bar.id {
                    (work, height)
                } else if w.maximized && !w.child && w.caption {
                    (0, work.max(48))
                } else {
                    continue;
                };
                if (h < w.height as i32) != shrinking {
                    continue;
                }
                *moves.get_mut(n).ok_or(Error::Capacity)? = Placement {
                    window: w.id,
                    position: MoveWindow {
                        x: 0,
                        y,
                        width: self.width as i32,
                        height: h,
                        repaint: 0,
                    },
                };
                owners[n] = w.owner;
                n += 1;
            }
        }
        // Surface fills and user-mode controls share the palette. Schedule
        // full erases for visible children as well as their parents. Show
        // already invalidates hidden or minimized windows on restoration.
        let mut repaint = [false; WINDOWS];
        let mut required = n.saturating_sub(1); // WM_SIZE for each resized application
        for (i, entry) in self.windows.iter().enumerate() {
            let Some(w) = *entry else { continue };
            repaint[i] = w.id == bar.id
                || (w.maximized && !w.child && w.caption)
                || (w.id != self.shell.desktop && !w.message_only && self.visible(w));
            if repaint[i] && !self.paint_queued(w.owner, u64::from(w.id)) {
                required += 1;
            }
        }
        if self.queued + required > self.queue.len() {
            return Err(Error::Queue);
        }
        self.place_batch(&moves[..n], |i| owners[i])?;
        self.appearance = appearance;
        self.hot_caption = None;
        self.close_press = None;
        self.size_press = None;
        for (i, paint) in repaint.into_iter().enumerate() {
            let Some(w) = self.windows[i].as_mut() else { continue };
            if let Some(index) = w.system_background {
                w.surface_color = brush_rgb(index, appearance);
            }
            let w = *w;
            self.repaint_frame(w)?;
            if resize && w.id != bar.id && w.maximized && !w.child && w.caption {
                let client = self.client_rect(w.owner, w.id)?;
                let size = i64::from(client.right | (client.bottom << 16));
                self.send(w, 5, 2, size, 0)?;
            }
            if paint {
                self.windows[i].as_mut().unwrap().full_paint = true;
                self.send(w, 15, 0, 0, 0)?;
            }
        }
        Ok(())
    }

    pub fn shell_desktop(&self) -> u32 {
        self.shell.desktop
    }

    pub fn taskbar(&self) -> Result<Rect, Error> {
        let w = self.host(None)?;
        self.window_rect(w.owner, w.id)
    }
    /// wParam 0x100 asks the registered shell for confirmation. No
    /// shutdown privilege or power action is granted by this message.
    pub fn power_button(&mut self) -> Result<(), Error> {
        let w = self.host(None)?;
        if self.queue[..self.queued].iter().flatten().any(|q| {
            q.message.window == u64::from(w.id)
                && q.message.message == self.shell.message
                && q.message.wparam == 0x100
        }) {
            return Ok(());
        }
        self.send(w, self.shell.message, 0x100, 0, 0)
    }
    /// The shell refresh message reserves wParam 1 through 101 for a
    /// hardware brightness change (confirmed percentage plus one).
    pub fn brightness_changed(&mut self, level: u8) {
        if let Ok(host) = self.host(None) {
            let _ = self.send(host, self.shell.message, u64::from(level) + 1, 0, 0);
        }
    }
    pub fn shell_refresh(&mut self) -> Result<(), Error> {
        let w = self.host(None)?;
        let message = self.shell.message + 2;
        if self.queue[..self.queued]
            .iter()
            .flatten()
            .any(|q| q.message.window == u64::from(w.id) && q.message.message == message)
        {
            return Ok(());
        }
        self.send(w, message, 0, 0, 0)
    }
    pub fn shell_select(&mut self, path: ShellPath) -> Result<(), Error> {
        let w = self.host(None)?;
        if path[0] == 0 || path[259] != 0 || self.shell.selection.is_some() {
            return Err(Error::Capacity);
        }
        self.send(w, self.shell.message + 1, 0, 0, 0)?;
        self.shell.selection = Some(path);
        Ok(())
    }
    pub fn shell_selection(&self, owner: u32) -> Result<ShellPath, Error> {
        self.host(Some(owner))?;
        self.shell.selection.ok_or(Error::Handle)
    }
    pub fn finish_selection(&mut self, owner: u32) -> Result<(), Error> {
        self.host(Some(owner))?;
        self.shell.selection = None;
        Ok(())
    }

    pub fn notify_icon(&mut self, owner: u32, op: u64, mut icon: ShellIcon) -> Result<(), Error> {
        let host = self.host(None)?;
        self.index(owner, icon.window)?;
        if icon.flags & !3 != 0
            || (op != 2 && icon.flags & 1 != 0 && !(0x400..=0xbfff).contains(&icon.callback))
        {
            return Err(Error::Handle);
        }
        let slots = &self.shell.icons;
        let existing = slots
            .iter()
            .position(|v| v.is_some_and(|v| v.window == icon.window && v.id == icon.id));
        let index = match (op, existing) {
            (0, None) if icon.flags & 2 != 0 => slots
                .iter()
                .position(Option::is_none)
                .ok_or(Error::Capacity)?,
            (1 | 2, Some(i)) => i,
            _ => return Err(Error::Handle),
        };
        if op == 1 {
            let old = slots[index].unwrap();
            if icon.flags & 2 == 0 {
                icon.pixels = old.pixels;
            }
            if icon.flags & 1 == 0 {
                icon.callback = old.callback;
            }
            icon.flags |= old.flags;
        }
        self.send(host, self.shell.message, 0, 0, 0)?;
        self.shell.icons[index] = (op != 2).then_some(icon);
        Ok(())
    }
    pub fn shell_count(&self, owner: u32) -> Result<usize, Error> {
        self.host(Some(owner))?;
        Ok(self.shell.icons.iter().flatten().count())
    }
    // The shell cannot dereference a client process's HICON. Read the
    // current frame snapshot by HWND so a recycled slot never aliases it.
    pub fn task_icon(&self, owner: u32, id: u32) -> Result<Option<deados_abi::CaptionIcon>, Error> {
        self.host(Some(owner))?;
        let w = self.windows.iter().flatten()
            .find(|w| w.id == id && !w.child)
            .ok_or(Error::Handle)?;
        Ok(w.icon.and_then(|i| self.caption_icons[i as usize]))
    }

    pub(super) fn task_icon_changed(&mut self) {
        let _ = self.tray_changed();
    }

    pub fn tray_changed(&mut self) -> Result<(), Error> {
        let host = self.host(None)?;
        self.send(host, self.shell.message, 0, 0, 0)
    }
    pub fn shell_icon(&self, owner: u32, index: usize) -> Result<deados_abi::CaptionIcon, Error> {
        self.host(Some(owner))?;
        self.shell
            .icons
            .iter()
            .flatten()
            .nth(index)
            .map(|v| v.pixels)
            .ok_or(Error::Handle)
    }
    pub fn shell_click(&mut self, owner: u32, index: usize, event: u32) -> Result<(), Error> {
        self.host(Some(owner))?;
        if !matches!(event, 0x201 | 0x202 | 0x204 | 0x205) {
            return Err(Error::Handle);
        }
        let icon = self
            .shell
            .icons
            .iter()
            .flatten()
            .nth(index)
            .ok_or(Error::Handle)?;
        if icon.flags & 1 != 0 {
            let w = self
                .windows
                .iter()
                .flatten()
                .find(|w| w.id == icon.window)
                .ok_or(Error::Handle)?;
            self.send(*w, icon.callback, u64::from(icon.id), i64::from(event), 0)?;
        }
        Ok(())
    }
    pub(super) fn remove_shell_window(&mut self, id: u32) {
        if id == self.shell.window {
            self.shell = Host::default();
            return;
        }
        if id == self.shell.desktop {
            self.shell.desktop = 0;
        }
        let mut changed = false;
        for icon in &mut self.shell.icons {
            if icon.is_some_and(|v| v.window == id) {
                *icon = None;
                changed = true;
            }
        }
        if changed && let Ok(w) = self.host(None) {
            let _ = self.send(w, self.shell.message, 0, 0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_owns_icon_pixels_and_delivers_only_to_the_registered_window() {
        super::super::tests::session(|gui| {
            let bar = gui
                .create(
                    1,
                    Create {
                        x: 0,
                        y: 210,
                        width: 320,
                        height: 30,
                        style: 0x80000000,
                        exstyle: 0x08000008,
                        ..Default::default()
                    },
                    &[],
                )
                .unwrap();
            let client = super::super::tests::window(gui, 2, 20);
            gui.register_shell(1, bar, 0x8100).unwrap();
            gui.power_button().unwrap();
            gui.power_button().unwrap();
            let m = gui.receive(1).unwrap();
            assert_eq!((m.message, m.wparam, m.window), (0x8100, 0x100, u64::from(bar)));
            let image = [0x00445566; 256];
            assert_eq!(gui.task_icon(1, client), Ok(None));
            gui.set_caption_icon(2, client, Some(image)).unwrap();
            assert_eq!(gui.task_icon(2, client), Err(Error::Owner));
            assert_eq!(gui.task_icon(1, client), Ok(Some(image)));
            assert_eq!(gui.receive(1).unwrap().message, 0x8100);
            gui.set_caption_icon(2, client, None).unwrap();
            assert_eq!(gui.task_icon(1, client), Ok(None));
            let icon = ShellIcon {
                window: client,
                id: 43,
                callback: 0x8080,
                flags: 3,
                pixels: [0xff003344; 256],
            };
            assert!(gui.notify_icon(1, 0, icon).is_err());
            gui.notify_icon(2, 0, icon).unwrap();
            assert!(gui.notify_icon(2, 0, icon).is_err());
            assert_eq!(gui.shell_icon(1, 0).unwrap(), icon.pixels);
            assert!(gui.shell_click(2, 0, 0x202).is_err());
            gui.shell_click(1, 0, 0x202).unwrap();
            let m = gui.receive(2).unwrap();
            assert_eq!((m.message, m.wparam, m.lparam), (0x8080, 43, 0x202));
            gui.destroy(2, client).unwrap();
            assert_eq!(gui.task_icon(1, client), Err(Error::Handle));
            assert_eq!(gui.shell_count(1), Ok(0));
            let mut path = [0; 260];
            path[0] = 65;
            gui.shell_select(path).unwrap();
            assert!(gui.shell_selection(2).is_err());
            assert_eq!(gui.shell_selection(1).unwrap(), path);
            gui.destroy(1, bar).unwrap();
            assert!(gui.shell_selection(1).is_err());
            assert!(gui.power_button().is_err());
        });
    }
}
