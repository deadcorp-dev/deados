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
    Enter,
    Write,
    Ehci,
    NoEhci,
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
) -> Result<(&'a str, Framebuffer)> {
    let (safe, frame) = modes.start(&mut set)?;
    if package.timeout == 0 {
        return Ok((package.default, frame));
    }
    let lab = package
        .default
        .split_ascii_whitespace()
        .any(|arg| arg == "dev-lab");
    let options = [
        ("Start DeadOS (verbose)", package.default),
        ("Start DeadOS", ""),
        ("Stop at boot checkpoint", "verbose-boot verify-boot"),
        ("Basic display", "verbose-boot basic-display"),
        (
            if lab {
                "Development USB writes on test disks [W]"
            } else {
                "Experimental USB writes on test disks [W]"
            },
            if lab {
                "verbose-boot dev-lab trace-loader ehci-usb usb-fat32-write"
            } else {
                "usb-fat32-write"
            },
        ),
    ];
    let mut selected = 0;
    let mut ticks = package.timeout * 20;
    let screen = Screen(frame);
    let x = frame.width / 2 - 256;
    let y = frame.height / 2 - 144;
    screen.rect(0, 0, frame.width, frame.height, BG);
    screen.text(
        x,
        y,
        concat!("DeadOS ", env!("CARGO_PKG_VERSION"), "-x86_64"),
        TEXT,
    );
    screen.text(x + 472, y, firmware, DIM);
    screen.rect(x, y + 30, 512, 2, BLUE);
    screen.rect(x, y + 248, 512, 2, BLUE);
    screen.text(x, y + 266, "Up/Down  Select    Enter  Boot", DIM);
    screen.text(x + 408, y + 266, "[N] No EHCI", TEXT);
    let mut redraw = true;
    let command = loop {
        if redraw {
            for (i, (label, _)) in options.iter().enumerate() {
                let top = y + 48 + i as u32 * 38;
                screen.rect(x, top, 512, 34, if i == selected { BLUE } else { BG });
                screen.text(x + 16, top + 9, label, TEXT);
            }
        }
        if redraw || (ticks > 0 && ticks % 20 == 0) {
            screen.rect(x + 272, y + 266, 128, 16, BG);
            if ticks > 0 {
                let sec = (ticks / 20) as u8;
                let digits = [b'0' + sec / 10, b'0' + sec % 10, b's'];
                screen.text(x + 272, y + 266, "Starting in", DIM);
                screen.text(
                    x + 368,
                    y + 266,
                    core::str::from_utf8(&digits).unwrap(),
                    TEXT,
                );
            } else {
                screen.text(x + 272, y + 266, "Timer paused", DIM);
            }
        }
        redraw = false;
        if let Some(key) = poll() {
            match key {
                Key::Enter => break options[selected].1,
                Key::Write => break options[4].1,
                Key::Ehci => break "verbose-boot ehci-usb",
                Key::NoEhci => break "verbose-boot no-ehci-usb",
                Key::Up => selected = (selected + options.len() - 1) % options.len(),
                Key::Down => selected = (selected + 1) % options.len(),
            }
            ticks = 0;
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
    let output = modes.initial(panel, current).unwrap_or(safe);
    if output == safe {
        return Ok((command, frame));
    }
    let frame = modes.switch(output, safe, set)?;
    Ok((command, frame))
}
