//! Taskbar battery gauge. Only the shell GUI thread accesses the snapshot.
use alloc::format;
use win32::*;

static mut STATUS: Option<SystemPowerStatus> = None;

pub fn refresh() -> bool {
    let mut reading = SystemPowerStatus::default();
    let next = (unsafe { GetSystemPowerStatus(&mut reading) } != 0
        && reading.battery != 255
        && (reading.battery & 128 == 0 || reading.line <= 1))
        .then_some(reading);
    unsafe {
        let old = STATUS;
        STATUS = next;
        old != next
    }
}

pub fn visible() -> bool {
    unsafe { STATUS }.is_some()
}

pub fn show(window: Handle) {
    let Some(status) = (unsafe { STATUS }) else {
        return;
    };
    if status.battery & 128 != 0 {
        let line = if status.line == 1 {
            "AC power"
        } else {
            "AC disconnected"
        };
        gui::alert(
            window,
            "Power status",
            &format!("{line}\nNo battery installed"),
            0,
        );
        return;
    }
    let charge = match status.percent {
        n @ 0..=100 => format!("{n}% remaining"),
        _ => format!("Charge level unknown"),
    };
    let line = match status.line {
        1 => "AC power",
        0 => "On battery",
        _ => "Power source unknown",
    };
    let state = if status.battery & 8 != 0 {
        "Charging"
    } else if status.battery & 4 != 0 {
        "Critical battery level"
    } else if status.battery & 2 != 0 {
        "Low battery"
    } else if status.line == 1 && status.percent == 100 {
        "Fully charged"
    } else {
        "Not charging"
    };
    gui::alert(
        window,
        "Power status",
        &format!("{charge}\n{line}\n{state}"),
        0,
    );
}

pub fn draw(dc: Handle, x: i32, y: i32, background: u32) {
    let Some(status) = (unsafe { STATUS }) else {
        return;
    };
    let mut pixels = [branding::dib_pixel(background); 256];
    let mut rect = |x: usize, y: usize, w: usize, h: usize, color| {
        for row in y..y + h {
            pixels[row * 16 + x..row * 16 + x + w].fill(color);
        }
    };
    let edge = 0x273849;
    rect(5, 0, 6, 2, edge);
    rect(2, 2, 12, 14, edge);
    rect(3, 3, 10, 12, 0xffffff);
    rect(4, 4, 8, 10, 0xd1d9e0);
    if status.percent <= 100 {
        let h = usize::from(status.percent).div_ceil(10);
        let color = match status.percent {
            0..=10 => 0xc53526,
            11..=25 => 0xdf8c13,
            _ => 0x198443,
        };
        rect(4, 14 - h, 8, h, color);
        rect(5, 14 - h, 1, h, 0xf0f6d2);
    }
    if status.battery & 128 != 0 {
        for i in 0..7 {
            rect(4 + i, 5 + i, 2, 1, 0x9e3026);
            rect(10 - i, 5 + i, 2, 1, 0x9e3026);
        }
    } else if status.battery & 8 != 0 {
        for (row, (left, width)) in [
            (9, 1),
            (8, 2),
            (7, 2),
            (6, 3),
            (5, 6),
            (8, 2),
            (7, 2),
            (7, 1),
            (6, 1),
        ]
        .into_iter()
        .enumerate()
        {
            rect(left - 1, row + 4, width + 2, 1, edge);
            rect(left, row + 4, width, 1, 0xffe142);
        }
    } else if status.line == 1 {
        rect(10, 9, 1, 3, edge);
        rect(14, 9, 1, 3, edge);
        rect(9, 11, 7, 3, edge);
        rect(11, 14, 3, 2, edge);
    } else if status.percent > 100 {
        rect(6, 5, 4, 1, edge);
        rect(9, 6, 1, 3, edge);
        rect(7, 8, 2, 1, edge);
        rect(7, 9, 1, 1, edge);
        rect(7, 11, 1, 1, edge);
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
