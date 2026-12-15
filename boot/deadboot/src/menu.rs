//! Shared boot selector. Each frontend owns the framebuffer until transfer.
use deados_bootinfo::Framebuffer;
use deados_deadboot::{
    Package, Result,
    video::{Mode, Modes, Size},
};

const FONT: &[u8; 4096] = include_bytes!("../../../user/win32/src/console_font.bin");
const BG: u32 = 0x101825;
const TEXT: u32 = 0xe9eff7;
const DIM: u32 = 0xa2b4cb;
const BLUE: u32 = 0x2162ae;

pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Write,
    Laptop,
    Details,
}

struct Screen(Framebuffer);
impl Screen {
    fn rect(&self, x: u32, y: u32, w: u32, h: u32, color: u32) {
        let f = self.0;
        if x + w > f.width || y + h > f.height {
            return;
        }
        for row in y..y + h {
            let at = (f.address + u64::from(row) * u64::from(f.pitch)) as *mut u32;
            for col in x..x + w {
                // Both firmware paths check stride, extent and pixel format.
                unsafe { at.add(col as usize).write_volatile(f.convert(color)) }
            }
        }
    }
    fn size(&self, x: u32, y: u32, (w, h): Size) {
        let mut buf = [0u8; 4];
        self.text(x, y, digits(w, &mut buf), TEXT);
        self.text(x + 40, y, "x", DIM);
        self.text(x + 56, y, digits(h, &mut buf), TEXT);
    }
    fn text(&self, x: u32, y: u32, s: &str, color: u32) {
        for (i, c) in s.bytes().enumerate() {
            for j in 0..16 {
                let bits = FONT[c as usize * 16 + j];
                for k in 0..8 {
                    if bits & (128 >> k) != 0 {
                        self.rect(x + i as u32 * 8 + k, y + j as u32, 1, 1, color);
                    }
                }
            }
        }
    }
}

fn digits(n: u32, buf: &mut [u8; 4]) -> &str {
    let mut at = 4;
    let mut value = n;
    loop {
        at -= 1;
        buf[at] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    core::str::from_utf8(&buf[at..]).unwrap()
}

/// # Safety
/// Each successful set must return a writable, aligned 32-bit surface of
/// at least 640 x 480, valid until the next call to set.
pub unsafe fn choose<'a>(
    modes: &Modes,
    panel: Option<Size>,
    current: Option<Size>,
    mut set: impl FnMut(Mode) -> Option<Framebuffer>,
    firmware: &str,
    package: &Package<'a>,
    mut poll: impl FnMut() -> Option<Key>,
    mut wait: impl FnMut(),
) -> Result<(&'a str, Framebuffer, Size)> {
    let (safe, mut frame) = modes.start(&mut set)?;
    if package.timeout == 0 {
        return Ok((package.default, frame, (frame.width, frame.height)));
    }
    let choices = modes.choices(panel, current).ok_or("no display modes")?;
    let mut resolution = choices.initial;
    let list = modes.list();
    let options = [
        ("Start DeadOS (verbose)", package.default),
        ("Start DeadOS", ""),
        ("Stop at boot checkpoint", "verbose-boot verify-boot"),
        ("Basic display", "verbose-boot basic-display"),
        (
            "Experimental USB writes on test disks [W]",
            "usb-fat32-write",
        ),
    ];
    let mut selected = 0;
    let mut ticks = package.timeout * 20;
    let mut failed = false;
    let mut details = false;
    'menu: loop {
        let screen = Screen(frame);
        let x = frame.width / 2 - 256;
        let y = frame.height / 2 - 152;
        screen.rect(0, 0, frame.width, frame.height, BG);
        screen.text(x, y, concat!("DeadOS ", env!("CARGO_PKG_VERSION")), TEXT);
        screen.text(x + 440, y, firmware, DIM);
        screen.rect(x, y + 30, 512, 2, BLUE);
        if details {
            let (output, desktop) = choices.resolve(resolution);
            screen.text(x, y + 52, "Display details", TEXT);
            screen.text(x, y + 92, "Panel preference (EDID)", DIM);
            if let Some(size) = panel {
                screen.size(x + 240, y + 92, size);
            } else {
                screen.text(x + 240, y + 92, "Unavailable", TEXT);
            }
            screen.text(x, y + 120, "Menu resolution", DIM);
            screen.size(x + 240, y + 120, (frame.width, frame.height));
            screen.text(x, y + 148, "Firmware modes", DIM);
            screen.text(
                x + 240,
                y + 148,
                digits(list.len() as u32, &mut [0; 4]),
                TEXT,
            );
            screen.text(x, y + 188, "Requested output", DIM);
            screen.size(x + 240, y + 188, list[output].size);
            screen.text(x, y + 216, "Desktop resolution", DIM);
            screen.size(x + 240, y + 216, desktop);
            if desktop != list[output].size {
                screen.text(x + 352, y + 216, "Scaled", TEXT);
            }
            screen.rect(x, y + 260, 512, 2, BLUE);
            screen.text(x, y + 280, "D or Enter to return", TEXT);
            screen.text(x, y + 308, "Automatic startup paused", DIM);
            loop {
                // A details page is informational. Even W must not boot here.
                if matches!(poll(), Some(Key::Details | Key::Enter)) {
                    details = false;
                    continue 'menu;
                }
                wait();
            }
        }
        screen.text(x, y + 280, "Up / Down to select     Enter to boot", DIM);
        screen.text(x + 328, y + 280, "[D] Display details", TEXT);
        screen.text(x + 328, y + 308, "[L] 1366 x 768", TEXT);
        let mut redraw = true;
        let command = loop {
            let update_timer = redraw || (ticks > 0 && ticks % 20 == 0);
            if redraw {
                for (i, (label, _)) in options.iter().enumerate() {
                    let top = y + 48 + i as u32 * 38;
                    screen.rect(x, top, 512, 34, if i == selected { BLUE } else { BG });
                    screen.text(x + 16, top + 9, label, TEXT);
                }
                screen.rect(x, y + 244, 512, 24, BG);
                screen.text(x, y + 248, "Resolution", DIM);
                let (output, mode) = choices.resolve(resolution);
                screen.size(x + 104, y + 248, mode);
                if list[output].size != mode {
                    screen.text(x + 208, y + 248, "Scaled", DIM);
                } else if Some(mode) == panel {
                    screen.text(x + 208, y + 248, "Preferred", DIM);
                }
                if choices.len() > 1 {
                    screen.text(x + 328, y + 248, "Left / Right to change", TEXT);
                }
                redraw = false;
            }
            if update_timer {
                screen.rect(x, y + 308, 320, 16, BG);
                if failed {
                    screen.text(x, y + 308, "Mode unavailable. Try another size.", 0xffac80);
                } else if ticks > 0 {
                    let sec = (ticks / 20) as u8;
                    let digits = [b'0' + sec / 10, b'0' + sec % 10, b's'];
                    screen.text(x, y + 308, "Starting in", DIM);
                    screen.text(
                        x + 96,
                        y + 308,
                        core::str::from_utf8(&digits).unwrap(),
                        TEXT,
                    );
                } else {
                    screen.text(x, y + 308, "Automatic startup paused", DIM);
                }
            }
            if let Some(key) = poll() {
                match key {
                    Key::Enter => break options[selected].1,
                    Key::Write => break options[4].1,
                    Key::Details => {
                        ticks = 0;
                        details = true;
                        continue 'menu;
                    }
                    Key::Laptop => resolution = choices.laptop,
                    Key::Left => resolution = (resolution + choices.len() - 1) % choices.len(),
                    Key::Right => resolution = (resolution + 1) % choices.len(),
                    Key::Up => selected = (selected + options.len() - 1) % options.len(),
                    Key::Down => selected = (selected + 1) % options.len(),
                }
                ticks = 0;
                failed = false;
                redraw = true;
                continue;
            }
            wait();
            if ticks > 0 {
                ticks -= 1;
                if ticks == 0 {
                    break package.default;
                }
            }
        };
        let (output, desktop) = choices.resolve(resolution);
        if output == safe {
            return Ok((command, frame, desktop));
        }
        if let Some(changed) = set(list[output]) {
            return Ok((command, changed, desktop));
        }
        frame = set(list[safe]).ok_or("unable to restore menu graphics mode")?;
        if desktop != list[output].size {
            // The chosen desktop is already scaled. The restored menu is
            // also a valid backing surface if its preferred output failed.
            return Ok((command, frame, desktop));
        }
        resolution = choices.physical(safe);
        ticks = 0;
        failed = true;
    }
}
