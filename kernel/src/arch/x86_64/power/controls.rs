//! Desktop BSP only. Poll fixed events without unmasking the SCI route.
use super::{Firmware, SleepState, Tables, read, write};
use crate::arch::{in8, out8};
use crate::drivers::{clock::Clock, display::Display, serial::Serial};
use core::fmt::Write;
use deados_bootinfo::BootInfo;
use deados_kernel::power::{
    Manager,
    buttons::{self, Buttons, PWRBTN_EN, PWRBTN_STS},
};

#[derive(Default)]
pub(crate) struct Controls {
    lid: bool,
    status: Option<u16>,
    armed: Option<u16>,
    last: Option<u64>,
    buttons: Buttons,
    lid_request: bool,
    requested: bool,
    retry: bool,
}

impl Controls {
    pub(crate) fn start(
        tables: &Tables,
        boot: &BootInfo<'_>,
        ec: bool,
        sleep: Option<SleepState>,
        clock: &Clock,
    ) -> Self {
        let mut controls = Self::default();
        let Some(fadt) = tables.find(u32::from_le_bytes(*b"FACP")) else {
            return controls;
        };
        controls.lid = ec && buttons::elitebook_lid(fadt, &Firmware(boot));
        if controls.lid {
            let _ = writeln!(Serial::emergency(), "deados: EliteBook lid CLID");
        }
        let (Some(status), Some(sleep)) = (buttons::fixed_button(fadt, ec), sleep) else {
            return controls;
        };
        if sleep.control_a != status + 4 || sleep.control_b != 0 {
            return controls;
        }
        // Request the same firmware handoff used for S5. Never acknowledge
        // a status bit while the firmware still owns legacy events.
        let control = read(sleep.control_a);
        if control == u16::MAX {
            return controls;
        }
        if control & 1 == 0 {
            // SAFETY: admitted FADT and SleepState describe the same SMI_CMD.
            unsafe { out8(sleep.smi_command, sleep.enable) };
            let start = clock.milliseconds();
            for _ in 0..2_000_000 {
                if read(sleep.control_a) & 1 != 0 || clock.milliseconds().wrapping_sub(start) >= 500
                {
                    break;
                }
                core::hint::spin_loop();
            }
        }
        let control = read(sleep.control_a);
        if control != u16::MAX && control & 1 != 0 {
            controls.status = Some(status);
            // Discard the press that may have started this boot.
            let _ = controls.take_press();
            if controls.status.is_some() {
                // PM1_EN is the upper half of the four-byte event block.
                // QEMU only latches button events while this bit is set.
                let port = status + 2;
                let enabled = read(port);
                if enabled == u16::MAX {
                    controls.status = None;
                } else if enabled & PWRBTN_EN == 0 {
                    write(port, enabled | PWRBTN_EN);
                    controls.armed = Some(port);
                    if read(port) != enabled | PWRBTN_EN {
                        controls.stop();
                    }
                }
            }
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: fixed power button status={:?}",
            controls.status
        );
        controls
    }

    pub(crate) fn stop(&mut self) {
        self.status = None;
        if let Some(port) = self.armed.take() {
            let control = read(port + 2);
            let enabled = read(port);
            if control != u16::MAX && control & 1 != 0 && enabled != u16::MAX {
                write(port, enabled & !PWRBTN_EN);
            }
        }
    }

    fn take_press(&mut self) -> bool {
        let Some(port) = self.status else {
            return false;
        };
        let control = read(port + 4);
        let status = read(port);
        if control == u16::MAX || control & 1 == 0 || status == u16::MAX {
            self.status = None;
            return false;
        }
        if status & PWRBTN_STS == 0 {
            return false;
        }
        write(port, PWRBTN_STS);
        true
    }

    fn lid_open(&self) -> Option<bool> {
        if !self.lid {
            return None;
        }
        // SAFETY: the matched F.22 EC0 declares MAIO as a dedicated
        // ByteAcc IndexField. Write only the selector, never the data port.
        let sample = unsafe {
            out8(0x200, 0x8c);
            in8(0x201)
        };
        (sample != 0xff).then_some(sample & 0x80 != 0)
    }

    pub(crate) fn poll(&mut self, now: u64, power: &mut Manager, display: &mut Display) -> bool {
        if self.last.is_some_and(|t| now.wrapping_sub(t) < 100) {
            return false;
        }
        self.last = Some(now);
        let status = self.take_press();
        let pressed = self.buttons.press(now, status);
        if pressed {
            power.user_activity(now);
        }
        let (change, request) = self.buttons.sample_lid(self.lid_open(), power);
        self.lid_request = request && !pressed && self.can_sleep();
        if let Some(closed) = change {
            let _ = writeln!(Serial::emergency(), "deados: lid closed={closed}");
            if !closed {
                power.user_activity(now);
            }
        }
        self.panel(display, self.buttons.blank(power, now));
        pressed
    }

    pub(crate) fn take_lid_request(&mut self) -> bool {
        core::mem::take(&mut self.lid_request)
    }

    pub(crate) fn can_sleep(&self) -> bool {
        self.status.is_some_and(|port| {
            let control = read(port + 4);
            let enabled = read(port + 2);
            control != u16::MAX
                && control & 1 != 0
                && enabled != u16::MAX
                && enabled & PWRBTN_EN != 0
        })
    }

    pub(crate) fn prepare_sleep(&mut self, display: &mut Display) -> bool {
        // Abort on a pending event or a lost handoff. No status is
        // discarded between this check and the first sleeping poll.
        if self.take_press() || !self.can_sleep() {
            return false;
        }
        self.panel(display, true);
        true
    }

    pub(crate) fn wake(&mut self, now: u64, power: &mut Manager) -> Option<&'static str> {
        let status = self.take_press();
        // Consume this edge even when a short sleep falls inside debounce.
        self.buttons.press(now, status);
        let open = self.lid_open();
        let (change, _) = self.buttons.sample_lid(open, power);
        if status {
            Some("power button")
        } else if !self.can_sleep() {
            Some("wake source lost")
        } else if change == Some(false) {
            Some(if open.is_some() {
                "lid opened"
            } else {
                "lid unavailable"
            })
        } else {
            None
        }
    }

    pub(crate) fn resume(&mut self, display: &mut Display) {
        self.panel(display, self.buttons.closed());
        self.last = None;
    }

    fn panel(&mut self, display: &mut Display, blank: bool) {
        if display.intel_panel() && (self.requested != blank || self.retry) {
            let result = display.set_blank(blank);
            if self.requested != blank || result == Some(true) {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: panel blank={blank} confirmed={result:?}"
                );
            }
            self.requested = blank;
            self.retry = result == Some(false);
        }
    }
}
