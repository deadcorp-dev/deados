//! Taskbar audio status and master output controls.
use win32::*;

pub mod panel;

pub(super) fn state() -> usize {
    unsafe { shell32::SHDesktopService(shell32::HOST_AUDIO, 0, 0) }
}

pub(super) fn hotkey(window: Handle, id: usize) {
    let before = state();
    if before == 0 {
        return;
    }
    let level = (before & 255).saturating_sub(1);
    let (op, value) = match id {
        6 => (1, 0),
        7 => (2, level.saturating_sub(5)),
        8 => (2, (level + 5).min(100)),
        _ => return,
    };
    let result = unsafe { shell32::SHDesktopService(shell32::HOST_AUDIO, op, value as isize) };
    if result != 0 {
        if result & 256 != 0 {
            crate::show_level(window, "Muted", None);
        } else {
            crate::show_level(window, "Volume", Some(((result & 255) - 1) as u8));
        }
        panel::refresh();
    }
}

pub fn toggle() {
    unsafe {
        shell32::SHDesktopService(shell32::HOST_AUDIO, 1, 0);
    }
}

pub fn menu(window: Handle) {
    let value = state();
    let at = crate::paint::speaker(window);
    unsafe {
        let popup = CreatePopupMenu();
        if popup.is_null() {
            return;
        }
        let test = if value & shell32::AUDIO_HEADPHONES != 0 {
            "Test headphones"
        } else {
            "Test speakers"
        };
        let items = [
            "Mute",
            "25%",
            "50%",
            "75%",
            "100%",
            test,
            "Microphone in use",
        ];
        for (i, label) in items.iter().enumerate() {
            if i == 6 && value & shell32::AUDIO_RECORDING == 0 {
                break;
            }
            let text = if value == 0 { "No audio device" } else { label };
            let mut title = [0u16; 20];
            for (dst, c) in title.iter_mut().zip(text.encode_utf16()) {
                *dst = c;
            }
            let unavailable = value & (256 | shell32::AUDIO_CLAIMED) != 0 || value & 255 <= 1;
            let flags = if value == 0 || i == 6 || (i == 5 && unavailable) {
                3
            } else if (i == 0 && value & 256 != 0) || (i > 0 && (value & 255) == i * 25 + 1) {
                8
            } else {
                0
            };
            if AppendMenuW(popup, flags, i + 1, title.as_ptr()) == 0 {
                DestroyMenu(popup);
                return;
            }
            if value == 0 {
                break;
            }
        }
        let mut point = Point { x: at.left, y: 0 };
        if ClientToScreen(window, &mut point) != 0 {
            let selected =
                TrackPopupMenu(popup, 0x120, point.x, point.y, 0, window, core::ptr::null());
            if selected == 1 && value != 0 {
                toggle();
            }
            if (2..=5).contains(&selected) && value != 0 {
                shell32::SHDesktopService(shell32::HOST_AUDIO, 2, ((selected - 1) * 25) as isize);
            }
            if selected == 6 && shell32::SHDesktopService(shell32::HOST_AUDIO, 3, 0) == 0 {
                gui::alert(
                    window,
                    "Sound test",
                    "Unable to play the test. Check the volume and close any program using the audio output.",
                    MB_ICONWARNING,
                );
            }
        }
        DestroyMenu(popup);
    }
}

// Rows use the taskbar's 16-pixel small-icon grid. Color is in DIB order.
const GLYPH: [&[u8; 16]; 16] = [
    b"................",
    b".......k........",
    b"......kwk...3...",
    b".....kwyk....3..",
    b"....kwyyk.2...3.",
    b".kkkkwyyk..2..3.",
    b".kwwkwyyk...2..3",
    b".kyykyyyk.1.2..3",
    b".kyykyyyk.1.2..3",
    b".kookyyok...2..3",
    b".kkkkyook..2..3.",
    b"....kyook.2...3.",
    b".....kokk....3..",
    b"......kok...3...",
    b".......k........",
    b"................",
];

pub fn draw(dc: Handle, x: i32, y: i32, background: u32) {
    let value = state();
    let muted = value & 256 != 0;
    let level = (value & 255).saturating_sub(1);
    let mut pixels = [branding::dib_pixel(background); 256];
    for (row, line) in GLYPH.iter().enumerate() {
        for (col, &pixel) in line.iter().enumerate() {
            let color = match pixel {
                b'k' => 0x475468,
                b'w' => 0xffffff,
                b'y' => 0xc9d8e6,
                b'o' => 0x8296ae,
                b'1'..=b'3' if !muted && level > usize::from(pixel - b'1') * 33 => 0x39485d,
                _ => continue,
            };
            pixels[row * 16 + col] = if value == 0 {
                if pixel == b'k' { 0x777777 } else { 0xb3b3b3 }
            } else {
                color
            };
        }
    }
    if muted || value == 0 || level == 0 {
        for i in 0..6 {
            for j in [i, 5 - i] {
                let p = (i + 5) * 16 + 9 + j;
                pixels[p] = if value == 0 { 0x666666 } else { 0xc41515 };
                pixels[p + 1] = pixels[p];
            }
        }
    }
    if value & shell32::AUDIO_RECORDING != 0 {
        // Leave the speaker and mute mark visible behind the recording light.
        for y in 0i32..7 {
            for x in 0i32..7 {
                let radius = (x - 3).pow(2) + (y - 3).pow(2);
                pixels[(y * 16 + 9 + x) as usize] = match radius {
                    0..=5 => 0xdb1626,
                    6..=10 => 0xffffff,
                    _ => continue,
                };
            }
        }
    }
    let info = BitmapInfoHeader::top_down_32(16, 16);
    unsafe {
        SetDIBitsToDevice(
            dc,
            x,
            y,
            16,
            16,
            0,
            0,
            0,
            16,
            pixels.as_ptr().cast(),
            (&raw const info).cast(),
            0,
        );
    }
}
