//! Shared desktop freeze for S0 idle and the opt-in SeaBIOS S3 path.
//! The BSP retains the kernel root and owns all device transitions.
use super::*;
use deados_kernel::drivers::input::{Channel, Event};

impl World {
    pub(crate) fn sleep_available(&self) -> bool {
        self.power.action().is_none()
            && !self.devices.partitions.installing()
            && self.power_controls.can_sleep()
    }

    pub(crate) fn sleep_request(&mut self, slot: usize) -> bool {
        self.job_ui(slot) & 0x80 == 0
            && self
                .effective_token(slot)
                .privilege_enabled(Privilege::Shutdown)
            && self.suspend()
    }

    pub(super) fn suspend(&mut self) -> bool {
        if !self.sleep_available() {
            return false;
        }
        // Even a fast GUI call can arrive with other cores executing user
        // slices. Save those contexts before touching shared files or DMA.
        self.stop_users();
        // If a driver was retired after a failed restore, subsequent
        // requests must use suspend-to-idle.
        if self
            .deep
            .as_ref()
            .is_some_and(|(resume, _)| !resume.matches_devices(&self.devices))
        {
            self.deep = None;
        }
        let now = self.clock.milliseconds();
        let (input, output) = if let Some((_, audio)) = &mut self.devices.audio {
            let Ok(input) = audio.suspend_input(now) else {
                return false;
            };
            (input, audio.suspend_output())
        } else {
            (None, Ok(None))
        };
        let slept = output.is_ok() && self.freeze_desktop();
        // Both rollback and normal wake restore only previously running
        // endpoints. The drivers invalidate a stream on a failed restart.
        let now = self.clock.milliseconds();
        if let Some((_, audio)) = &mut self.devices.audio {
            audio.service(now);
            if let Ok(Some(pid)) = output
                && let Err(reason) = audio.resume_output(pid)
            {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: playback resume failed {reason}"
                );
            }
            if let Some(pid) = input
                && let Err(reason) = audio.resume_input(pid, now)
            {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: capture resume failed {reason}"
                );
            }
        }
        slept
    }

    fn freeze_desktop(&mut self) -> bool {
        if let Err(status) = self.flush_all_sections() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: sleep blocked by section {status:#x}"
            );
            return false;
        }
        if let Some(storage) = self.storage.as_mut()
            && let Err(error) = storage.store.get_mut().flush_writable()
        {
            let _ = writeln!(
                Serial::emergency(),
                "deados: sleep blocked by volume {error:?}"
            );
            return false;
        }
        // Discard pending pairing, input and media before freezing the BSP.
        // Never replay reports accumulated behind the sleeping desktop.
        if self.radio.active() {
            self.radio.fail();
            if let Some(stereo) = &mut self.stereo {
                stereo.update(false);
            }
            for (_, host) in self.devices.ehci.iter().flatten() {
                let hc = host.controller();
                if hc.radio_id().is_some() {
                    if hc.reset_radio().is_err() {
                        return false;
                    }
                    break;
                }
            }
        }
        // A camera must be explicitly restarted after wake.
        for (_, host) in self.devices.ehci.iter().flatten() {
            if host.controller().stop_camera().is_err() {
                return false;
            }
        }
        if let Some(owner) = self.devices.wlan_owner
            && self.devices.release_wlan(owner) != 0
        {
            return false;
        }
        if !self.power_controls.prepare_sleep(&mut self.display) {
            return false;
        }
        self.clock.silence();
        self.invalidate_desktop();
        let _ = self.cursor.hide(&mut self.display);
        self.display.clear(0);
        let start = self.clock.milliseconds();
        self.account_cpu(0);
        let (mode, reason, slept) = if let Some((deep, hooks)) = self.deep.as_mut() {
            let _ = writeln!(Serial::emergency(), "deados: entering S3");
            let before = self.clock.performance_count();
            let mut stalled_us = 0u32;
            let resumed = hooks.suspend(
                || deep.enter(&mut self.devices),
                |us| {
                    // A fresh start stamp on either side of the firmware
                    // handoff avoids depending on a continuous TSC epoch.
                    let ticks = (u128::from(self.clock.frequency()) * u128::from(us))
                        .div_ceil(1_000_000) as u64;
                    let start = crate::drivers::clock::stamp();
                    while crate::drivers::clock::stamp().wrapping_sub(start) < ticks {
                        core::hint::spin_loop();
                    }
                    stalled_us += u32::from(us);
                },
            );
            if stalled_us != 0 {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: S3 AML Stall requested {stalled_us} us"
                );
            }
            if let Err(error) = resumed {
                let _ = writeln!(Serial::emergency(), "deados: S3 AML cancelled {error:?}");
            }
            if resumed == Ok(true) {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: S3 AML PTS/WAK={:?}",
                    hooks.methods()
                );
                self.clock.resume(before);
                assert!(self.display.resume_vga(), "S3 VGA restore");
                // The old decoder may contain half a packet or a modifier.
                self.input = Controller::initialize(false).ok();
                assert!(
                    self.input
                        .as_ref()
                        .is_some_and(|c| c.channels() == (true, true)),
                    "S3 PS/2 restore"
                );
                let _ = self
                    .gui
                    .input_at(Event::Lost(Channel::Mouse), self.clock.milliseconds());
                ("S3", "firmware", true)
            } else {
                ("S3", "entry rejected", false)
            }
        } else {
            let _ = writeln!(Serial::emergency(), "deados: entering S0 idle");
            arch::interrupts::sleep_timer();
            let reason = loop {
                arch::idle();
                // Drain input without dispatching it to the hidden desktop.
                self.poll_input(true);
                let now = self.clock.milliseconds();
                if let Some(reason) = self.power_controls.wake(now, &mut self.power) {
                    break reason;
                }
            };
            ("S0 idle", reason, true)
        };
        arch::timer_period(self.timer_period());
        self.account_cpu(1);
        let now = self.clock.milliseconds();
        self.power.user_activity(now);
        let _ = self.gui.input_at(Event::Lost(Channel::Keyboard), now);
        self.power_controls.resume(&mut self.display);
        if slept && let Some(monitor) = &mut self.battery {
            monitor.refresh(&self.clock);
        }
        self.resume_desktop();
        self.wifi_profiles.reconnect.wake();
        let _ = writeln!(
            Serial::emergency(),
            "deados: {} {mode} after {} ms via {reason}",
            if slept { "resumed" } else { "cancelled" },
            now.saturating_sub(start)
        );
        slept
    }
}
