//! Centered icon cells, active indicators and a wallpaper-tinted bar.
//! See DESIGN-REFERENCES.txt for the LiberNT Explorer design references.
use super::*;
use crate::{computer, desktop, preferences::Preferences};
use deados_abi::{Appearance, MODERN_TASKBAR_HEIGHT as BAR};
use win32::gui::rect;

const CELL: i32 = 44;

struct BarColors {
    face: u32,
    edge: u32,
    ink: u32,
    active: u32,
    hover: u32,
    pressed: u32,
    accent: u32,
    indicator: u32,
    divider: u32,
    tray_hot: u32,
    tray_down: u32,
}

impl BarColors {
    fn for_style(style: Appearance) -> Self {
        if style == Appearance::Dark {
            Self {
                face: 0x202126,
                edge: 0x414247,
                ink: 0xffffff,
                active: 0x41434a,
                hover: 0x36383e,
                pressed: 0x2d2e33,
                accent: 0x79baff,
                indicator: 0xb5b7bc,
                divider: 0x686a70,
                tray_hot: 0x37393e,
                tray_down: 0x45474c,
            }
        } else {
            Self {
                face: 0xe7eff8,
                edge: 0xf7fbff,
                ink: 0x202020,
                active: 0xfafcff,
                hover: 0xf3f8fd,
                pressed: 0xd1dfed,
                accent: 0x0067c0,
                indicator: 0x757b80,
                divider: 0x9caab8,
                tray_hot: 0xf4f8fc,
                tray_down: 0xc6d8eb,
            }
        }
    }
}

// The pinned folder turns into the shell browser's task while it is open.
// All other tasks retain their own HWND, including other Explorer processes.
fn buttons(window: Handle, tray: &Tray) -> Vec<(Press, Rect)> {
    let mut tasks = gui::titled_windows().unwrap_or_default();
    let folder = computer::window();
    let explorer = if let Some(i) = tasks.iter().position(|(w, _)| *w == folder) {
        tasks.remove(i);
        Press::Task(folder)
    } else {
        Press::Explorer
    };
    let status = if unsafe { crate::LEVEL }.is_some() {
        LEVEL_WIDTH
    } else {
        0
    };
    let mut client = Rect::default();
    unsafe {
        GetClientRect(window, &mut client);
    }
    let space = (tray.outer.left - status - 8).max(0);
    let count = tasks.len() as i32 + 2;
    let step = (space / count).clamp(26, CELL);
    let span = step * count;
    // Paint and hit-test the same cells. At the left edge the entire
    // bottom-left corner belongs to Start, including its outer padding.
    let left = if desktop::centered() {
        ((client.right - span) / 2).min(space - span).max(0)
    } else {
        0
    };
    [Press::Start, explorer]
        .into_iter()
        .chain(tasks.into_iter().map(|(w, _)| Press::Task(w)))
        .take((space / step) as usize)
        .enumerate()
        .map(|(i, press)| (press, rect(left + step * i as i32, 0, step, BAR)))
        .collect()
}

pub(super) fn start(window: Handle) -> Rect {
    buttons(window, &tray(window))
        .first()
        .map_or(Rect::default(), |b| b.1)
}

fn button_at(window: Handle, x: i32, y: i32) -> Press {
    buttons(window, &tray(window))
        .into_iter()
        .find_map(|(button, area)| contains(area, x, y).then_some(button))
        .unwrap_or(Press::None)
}

pub(crate) fn hit(window: Handle, x: i32, y: i32) -> Press {
    tray_hit(window, x, y).unwrap_or_else(|| button_at(window, x, y))
}

// A single top-down DIB keeps translucent tiles, icon masks and rounded
// indicators in the same color space. Drawing is clipped to the actual bar.
struct Canvas {
    pixels: Vec<u32>,
    width: i32,
    height: i32,
}

impl Canvas {
    fn new(width: i32, height: i32) -> Self {
        Self {
            pixels: alloc::vec![0; (width * height) as usize],
            width,
            height,
        }
    }
    fn show(&self, dc: Handle, x: i32, y: i32) {
        desktop::blit(
            dc,
            x,
            y,
            self.width as u32,
            self.height as u32,
            &self.pixels,
        );
    }
    fn put(&mut self, x: i32, y: i32, color: u32) {
        if (0..self.width).contains(&x) && (0..self.height).contains(&y) {
            self.pixels[(y * self.width + x) as usize] = color;
        }
    }
    fn fill(&mut self, r: Rect, radius: i32, color: u32) {
        for y in r.top.max(0)..r.bottom.min(self.height) {
            let dy = (radius - (y - r.top).min(r.bottom - 1 - y)).max(0);
            let mut indent = 0;
            while (2 * (radius - indent) - 1).pow(2) + (2 * dy - 1).pow(2) > 4 * radius * radius
                && indent < radius
            {
                indent += 1;
            }
            let a = (r.left + indent).max(0);
            let b = (r.right - indent).min(self.width);
            if a < b {
                self.pixels[(y * self.width + a) as usize..(y * self.width + b) as usize]
                    .fill(color);
            }
        }
    }
    // Composite the mask directly over the wallpaper tint or button state.
    fn chevron(&mut self, cx: i32, cy: i32, scale: usize) {
        let width = CHEVRON.width / scale;
        let height = CHEVRON.height / scale;
        for row in 0..height {
            for col in 0..width {
                // Average each source block for the half-size preview.
                let mut coverage = 0;
                for dy in 0..scale {
                    let i = (row * scale + dy) * CHEVRON.width + col * scale;
                    for &alpha in &CHEVRON.coverage[i..i + scale] {
                        coverage += usize::from(alpha);
                    }
                }
                let x = cx + col as i32 - (width / 2) as i32;
                let y = cy + row as i32 - (height / 2) as i32;
                if coverage != 0 && (0..self.width).contains(&x) && (0..self.height).contains(&y) {
                    let pixel = &mut self.pixels[(y * self.width + x) as usize];
                    *pixel = blend(*pixel, dib_pixel(RED), (coverage / (scale * scale)) as u8);
                }
            }
        }
    }
    fn folder(&mut self, x: i32, y: i32) {
        self.fill(rect(x, y + 2, 11, 8), 2, 0xffb42e);
        self.fill(rect(x, y + 4, 24, 17), 2, 0xf79720);
        self.fill(rect(x + 2, y + 5, 20, 7), 1, 0xfff3cf);
        self.fill(rect(x + 1, y + 7, 22, 13), 1, 0xffd85b);
        self.fill(rect(x, y + 9, 24, 12), 2, 0xffc33e);
        self.fill(rect(x + 5, y + 15, 14, 7), 2, 0x0876c9);
        self.fill(rect(x + 6, y + 15, 12, 2), 1, 0x27adf4);
        self.fill(rect(x + 9, y + 19, 6, 1), 0, 0xe5f5ff);
    }
    fn task(&mut self, w: Handle, x: i32, y: i32, bg: u32) {
        let mut pixels = [0u32; 256];
        if unsafe {
            shell32::SHDesktopService(
                shell32::HOST_TASK_PIXELS,
                w as usize,
                pixels.as_mut_ptr() as isize,
            )
        } != 1
        {
            classic::render(Icon::Window, 16, dib_pixel(bg), true, &mut pixels);
        }
        for item in &mut pixels {
            let base = if *item & 0x80000000 != 0 { bg } else { 0 };
            *item = base ^ (*item & 0xffffff);
        }
        for row in 0..24 {
            for col in 0..24 {
                let (sx, sy) = ((col * 4 - 1).max(0), (row * 4 - 1).max(0));
                let at = |dx: i32, dy: i32| {
                    pixels[((sy / 6 + dy).min(15) * 16 + (sx / 6 + dx).min(15)) as usize]
                };
                let mix = |dy| blend(at(0, dy), at(1, dy), (sx % 6 * 255 / 6) as u8);
                self.put(
                    x + col,
                    y + row,
                    blend(mix(0), mix(1), (sy % 6 * 255 / 6) as u8),
                );
            }
        }
    }
    fn network(&mut self, x: i32, y: i32, ink: u32) {
        let connection = crate::network::icon();
        match connection {
            Icon::Wireless => {
                for row in 0..15 {
                    for col in -7i32..=7 {
                        let d = col * col + row * row;
                        if col.abs() <= row && matches!(d,0..=3 | 21..=30 | 64..=82 | 133..=157) {
                            self.put(x + 7 + col, y + 13 - row, ink);
                        }
                    }
                }
            }
            Icon::Ethernet => {
                self.fill(rect(x + 1, y + 2, 13, 1), 0, ink);
                self.fill(rect(x, y + 3, 1, 9), 0, ink);
                self.fill(rect(x + 14, y + 3, 1, 9), 0, ink);
                self.fill(rect(x + 1, y + 12, 13, 1), 0, ink);
                self.fill(rect(x + 7, y + 13, 1, 2), 0, ink);
                self.fill(rect(x + 4, y + 15, 7, 1), 0, ink);
            }
            _ => {
                // A globe denotes no configured connection.
                for dy in -7..=7 {
                    for dx in -7..=7 {
                        let d = dx * dx + dy * dy;
                        if d <= 55
                            && (d >= 42 || dy == 0 || (39..=63).contains(&(5 * dx * dx + dy * dy)))
                        {
                            self.put(x + 7 + dx, y + 7 + dy, ink);
                        }
                    }
                }
            }
        }
    }
    fn volume(&mut self, x: i32, y: i32, ink: u32) {
        let state = crate::speaker::state();
        let level = (state & 255).saturating_sub(1);
        let muted = state & 256 != 0 || level == 0;
        for row in 0..14 {
            let dy = (row - 7i32).abs();
            if dy <= 6 {
                self.put(x + 7, y + row, ink);
                self.put(x + (dy + 1).max(3), y + row, ink);
            }
            if dy <= 2 {
                self.fill(rect(x, y + row, 4, 1), 0, ink);
            }
            if !muted {
                for col in 2..9 {
                    let d = dy * dy + col * col;
                    if dy <= col
                        && (matches!(d, 8..=12)
                            || level > 33 && matches!(d, 22..=30)
                            || level > 66 && matches!(d, 43..=56))
                    {
                        self.put(x + 7 + col, y + row, ink);
                    }
                }
            }
        }
        if muted {
            for i in 0..5 {
                self.put(x + 10 + i, y + 5 + i, ink);
                self.put(x + 14 - i, y + 5 + i, ink);
            }
        }
        if state & shell32::AUDIO_RECORDING != 0 {
            self.fill(rect(x + 11, y, 5, 5), 2, 0xd01827);
        }
    }
    fn button(
        &mut self,
        button: Press,
        r: Rect,
        active: bool,
        hover: bool,
        down: bool,
        colors: &BarColors,
    ) {
        let cx = (r.left + r.right) / 2;
        let y = (r.top + r.bottom) / 2 - 12 + i32::from(down);
        let bg = if down {
            colors.pressed
        } else if active {
            colors.active
        } else if hover {
            colors.hover
        } else {
            self.pixels[(self.width * 24 + cx) as usize]
        };
        if active || hover || down {
            self.fill(rect(r.left + 2, 4, r.right - r.left - 4, 40), 5, bg);
        }
        match button {
            Press::Start => self.chevron(cx, y + 12, 1),
            Press::Explorer => self.folder(cx - 12, y),
            Press::Task(w) => {
                if w == computer::window() {
                    self.folder(cx - 12, y);
                } else {
                    self.task(w, cx - 12, y, bg);
                }
                let width = if active { 16 } else { 6 };
                self.fill(
                    rect(cx - width / 2, 41, width, 3),
                    2,
                    if active {
                        colors.accent
                    } else {
                        colors.indicator
                    },
                );
            }
            _ => {}
        }
    }
}

fn label(dc: Handle, mut r: Rect, text: &[u16], align: u32) {
    unsafe {
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32,
            &mut r,
            DT_SINGLELINE | 4 | DT_NOPREFIX | align,
        );
    }
}

pub(super) fn paint(window: Handle, dc: Handle, pressed: Press, hot: Press, tracking: bool) {
    let mut client = Rect::default();
    unsafe {
        GetClientRect(window, &mut client);
    }
    let width = client.right;
    if width <= 0 {
        return;
    }
    let mut bar = Canvas::new(width, BAR);
    let settings = desktop::current();
    let colors = BarColors::for_style(settings.appearance);
    let height = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(BAR);
    let sampler = settings.sampler(width as u32, height as u32);
    // Soften the wallpaper into a tint, sampling on a coarse grid.
    let mut left = sampler.pixel(0, (height - 24) as u32);
    for x in (0..width).step_by(48) {
        let right = sampler.pixel((x + 48).min(width - 1) as u32, (height - 24) as u32);
        for col in x..(x + 48).min(width) {
            let tint = blend(left, right, ((col - x) * 255 / 48) as u8);
            bar.pixels[col as usize] = blend(tint, colors.face, 224);
        }
        left = right;
    }
    for y in 1..BAR {
        bar.pixels
            .copy_within(..width as usize, (y * width) as usize);
    }
    bar.fill(rect(0, 0, width, 1), 0, colors.edge);
    let tray = tray(window);
    let foreground = unsafe { GetForegroundWindow() };
    for (button, area) in buttons(window, &tray) {
        let active = matches!(button, Press::Task(w) if w == foreground);
        let down = button == pressed || button == Press::Start && tracking;
        bar.button(button, area, active, button == hot, down, &colors);
    }
    for (area, button, open) in [
        (tray.usb, Press::UsbStorage, false),
        (tray.battery, Press::Battery, false),
        (tray.network, Press::Network, crate::network::visible()),
        (
            tray.speaker,
            Press::Speaker,
            crate::speaker::panel::visible(),
        ),
        (tray.desktop, Press::Desktop, false),
    ] {
        if open || button == pressed || button == hot {
            bar.fill(
                rect(area.left, 5, area.right - area.left, 38),
                4,
                if open || button == pressed {
                    colors.tray_down
                } else {
                    colors.tray_hot
                },
            );
        }
    }
    bar.fill(rect(tray.desktop.left, 10, 1, 28), 0, colors.divider);
    bar.network(tray.network.left + 2, 16, colors.ink);
    bar.volume(tray.speaker.left + 2, 17, colors.ink);
    bar.show(dc, 0, 0);
    let bg = |r: Rect| {
        dib_pixel(
            bar.pixels
                .get((width * 24 + r.left + 2) as usize)
                .copied()
                .unwrap_or(colors.face),
        )
    };
    unsafe {
        for index in 0..tray.icons {
            let item = [index, tray.outer.left + 3 + index * 20, 16];
            shell32::SHDesktopService(shell32::HOST_DRAW, dc as usize, item.as_ptr() as isize);
        }
        if tray.usb.right > tray.usb.left {
            icon(
                dc,
                Icon::UsbStorage,
                tray.usb.left + 2,
                16,
                16,
                bg(tray.usb),
                true,
            );
        }
        if tray.battery.right > tray.battery.left {
            crate::battery::draw(dc, tray.battery.left + 2, 16, bg(tray.battery));
        }
        let old = SelectObject(dc, clock_font());
        let mode = SetBkMode(dc, 1);
        let color = SetTextColor(dc, dib_pixel(colors.ink));
        let clock = tray.clock;
        label(
            dc,
            Rect {
                top: 7,
                bottom: 23,
                ..clock
            },
            crate::clock::time().as_units(),
            DT_RIGHT,
        );
        label(
            dc,
            Rect {
                top: 23,
                bottom: 39,
                ..clock
            },
            crate::clock::date().as_units(),
            DT_RIGHT,
        );
        if let Some((name, value)) = crate::LEVEL {
            let text = value.map_or_else(|| String::from(name), |n| alloc::format!("{name} {n}%"));
            label(
                dc,
                rect(tray.outer.left - LEVEL_WIDTH, 0, LEVEL_WIDTH, BAR),
                &text.encode_utf16().collect::<Vec<_>>(),
                1,
            );
        }
        SetTextColor(dc, color);
        SetBkMode(dc, mode);
        SelectObject(dc, old);
    }
}

/// The preview uses the pending wallpaper and appearance without applying
/// either to the session. Use a miniature client to leave the controls live.
pub(crate) fn preview(dc: Handle, width: i32, settings: &Preferences) {
    let (w, h) = (300, 168);
    let mut image = Canvas::new(w, h);
    let wallpaper = settings.sampler(w as u32, h as u32);
    for y in 0..h {
        for x in 0..w {
            image.put(x, y, wallpaper.pixel(x as u32, y as u32));
        }
    }
    let modern = settings.appearance.modern();
    let dark = settings.appearance == Appearance::Dark;
    let colors = BarColors::for_style(settings.appearance);
    let system = deados_abi::system_colors_rgb(settings.appearance);
    for (x, y, active) in [(31, 16, false), (80, 44, true)] {
        let radius = if modern { 5 } else { 0 };
        image.fill(
            rect(x, y, 186, 92),
            radius,
            if modern { 0x798590 } else { 0x383838 },
        );
        image.fill(rect(x + 1, y + 1, 184, 90), radius, system[15]);
        if !modern {
            image.fill(rect(x + 1, y + 1, 184, 1), 0, 0xffffff);
            let (a, b) = if active {
                (0x0a246a, 0xa6caf0)
            } else {
                (0x808080, 0xc0c0c0)
            };
            for i in 0..180 {
                image.fill(
                    rect(x + 3 + i, y + 3, 1, 14),
                    0,
                    blend(a, b, (i * 255 / 180) as u8),
                );
            }
        }
        let title = if modern { colors.ink } else { 0xffffff };
        image.fill(rect(x + 8, y + 6, 8, 8), 1, colors.accent);
        image.fill(rect(x + 20, y + 9, 48, 2), 1, title);
        for i in 0..3 {
            let bx = x + 172 - i * if modern { 26 } else { 13 };
            if !modern {
                image.fill(rect(bx - 3, y + 5, 11, 10), 0, 0xd4d0c8);
            }
            match i {
                0 => {
                    for j in 0..5 {
                        image.put(bx + j, y + 7 + j, colors.ink);
                        image.put(bx + 4 - j, y + 7 + j, colors.ink);
                    }
                }
                1 => {
                    image.fill(rect(bx, y + 7, 5, 5), 0, colors.ink);
                    image.fill(rect(bx + 1, y + 8, 3, 3), 0, system[15]);
                }
                _ => image.fill(rect(bx, y + 11, 5, 1), 0, colors.ink),
            }
        }
        image.fill(rect(x + 3, y + 20, 180, 69), 0, system[5]);
        for (i, len) in [84, 152, 134, 112].into_iter().enumerate() {
            image.fill(
                rect(x + 14, y + 32 + i as i32 * 10, len, 3),
                1,
                match (dark, i == 0) {
                    (true, true) => 0xc9d2de,
                    (true, false) => 0x50555e,
                    (false, true) => 0x637386,
                    (false, false) => 0xd3dae0,
                },
            );
        }
    }
    if modern {
        image.fill(rect(0, h - 24, w, 24), 0, colors.face);
        let step = CELL / 2;
        let start = if settings.centered() {
            w / 2 - step
        } else {
            step / 2
        };
        let task = start + 2 * step;
        image.chevron(start, h - 12, 2);
        image.fill(rect(start + step - 6, h - 17, 12, 10), 2, 0xffb335);
        image.fill(rect(task - 10, h - 22, 20, 20), 3, colors.active);
        image.fill(rect(task - 6, h - 18, 12, 12), 2, colors.accent);
        image.fill(rect(task - 4, h - 14, 8, 6), 0, 0xf6faff);
        image.fill(rect(task - 4, h - 4, 8, 2), 1, colors.accent);
        for y in [h - 16, h - 10] {
            image.fill(
                rect(w - 33, y, 24, 2),
                1,
                if dark { colors.ink } else { 0x596a76 },
            );
        }
    } else {
        image.fill(rect(0, h - 17, w, 17), 0, 0xd4d0c8);
        for (x, len) in [(2, 38), (44, 75), (121, 75), (256, 42)] {
            image.fill(rect(x, h - 15, len, 13), 0, 0x787878);
            image.fill(rect(x, h - 15, len - 1, 12), 0, 0xffffff);
            image.fill(rect(x + 1, h - 14, len - 2, 11), 0, 0xd4d0c8);
            if x == 2 {
                image.chevron(x + 7, h - 8, 2);
            } else {
                image.fill(rect(x + 4, h - 12, 7, 7), 0, colors.accent);
            }
            image.fill(rect(x + 15, h - 10, len - 20, 2), 0, 0x505050);
        }
    }
    image.show(dc, (width - w) / 2, 45);
}
