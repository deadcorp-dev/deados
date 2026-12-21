//! Polled legacy 8042 transport, independent of the CPU's port instructions.
//! Each device is admitted independently; an unresponsive auxiliary device
//! must not prevent the keyboard (or the rest of the system) from starting.
//!
//! Register contracts: IBM Hardware Interface Technical Reference, Common
//! Interfaces (October 1990), Keyboard/Auxiliary Device Controller.
use super::Channel;
mod mux;

pub trait Bus {
    fn status(&mut self) -> u8;
    fn read_data(&mut self) -> u8;
    fn write_command(&mut self, value: u8);
    fn write_data(&mut self, value: u8);
    fn begin_wait(&mut self);
    fn expired(&mut self) -> bool;
    /// Allow the output register to settle after observing its full bit.
    fn settle(&mut self);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Unavailable,
    Timeout { status: u8, last: Option<(u8, u8)> },
    Rejected(u8),
    ResendLimit,
    Configuration(u8),
    MouseId(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Failure {
    pub channel: Option<Channel>,
    pub operation: &'static str,
    pub error: Error,
}

#[derive(Debug)]
pub struct Start {
    pub config: u8,
    pub keyboard: Result<(), Failure>,
    pub mouse: Result<MouseFormat, Failure>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MouseFormat {
    #[default]
    Standard,
    Wheel,
    Synaptics {
        stick: bool,
    },
}

fn stage<T>(
    result: Result<T, Error>,
    channel: Option<Channel>,
    operation: &'static str,
) -> Result<T, Failure> {
    result.map_err(|error| Failure {
        channel,
        operation,
        error,
    })
}

// Drain stale firmware bytes before issuing commands. This is used only before
// publishing input or at terminal stop, not during normal event delivery.
fn writable(bus: &mut impl Bus) -> Result<(), Error> {
    bus.begin_wait();
    let mut last = None;
    loop {
        let status = bus.status();
        if status == 0xff {
            return Err(Error::Unavailable);
        }
        if status & 1 != 0 {
            bus.settle();
            last = Some((status, bus.read_data()));
        } else if status & 2 == 0 {
            return Ok(());
        }
        if bus.expired() {
            return Err(Error::Timeout { status, last });
        }
    }
}

fn command(bus: &mut impl Bus, value: u8) -> Result<(), Error> {
    writable(bus)?;
    bus.write_command(value);
    Ok(())
}

fn data(bus: &mut impl Bus, value: u8) -> Result<(), Error> {
    writable(bus)?;
    bus.write_data(value);
    Ok(())
}

fn receive(bus: &mut impl Bus, auxiliary: bool, accept: impl Fn(u8) -> bool) -> Result<u8, Error> {
    receive_if(bus, |status, byte| {
        status & 0xc0 == 0 && (status & 0x20 != 0) == auxiliary && accept(byte)
    })
}

fn receive_if(bus: &mut impl Bus, accept: impl Fn(u8, u8) -> bool) -> Result<u8, Error> {
    bus.begin_wait();
    let mut last = None;
    loop {
        let status = bus.status();
        if status == 0xff {
            return Err(Error::Unavailable);
        }
        if status & 1 != 0 {
            bus.settle();
            let byte = bus.read_data();
            last = Some((status, byte));
            if accept(status, byte) {
                return Ok(byte);
            }
        }
        // An unrelated scan byte, parity error or stale firmware response is
        // not an acknowledgement. Wait for a valid response within the budget.
        if bus.expired() {
            return Err(Error::Timeout { status, last });
        }
    }
}

fn device(bus: &mut impl Bus, channel: Channel, value: u8) -> Result<(), Error> {
    let auxiliary = channel == Channel::Mouse;
    for _ in 0..3 {
        if auxiliary {
            command(bus, 0xd4)?;
        }
        data(bus, value)?;
        match receive(bus, auxiliary, |b| matches!(b, 0xfa | 0xfe | 0xfc | 0xfd))? {
            0xfa => return Ok(()),
            0xfe => continue,
            byte => return Err(Error::Rejected(byte)),
        }
    }
    Err(Error::ResendLimit)
}

fn gate(bus: &mut impl Bus, channel: Channel, enabled: bool) -> Result<(), Error> {
    command(
        bus,
        match (channel, enabled) {
            (Channel::Keyboard, false) => 0xad,
            (Channel::Keyboard, true) => 0xae,
            (Channel::Mouse, false) => 0xa7,
            (Channel::Mouse, true) => 0xa8,
        },
    )?;
    writable(bus)
}

fn configuration(bus: &mut impl Bus) -> Result<u8, Error> {
    command(bus, 0x20)?;
    receive(bus, false, |_| true)
}

fn configure(bus: &mut impl Bus) -> Result<u8, Failure> {
    for channel in [Channel::Keyboard, Channel::Mouse] {
        stage(gate(bus, channel, false), Some(channel), "disable port")?;
    }
    let config = stage(configuration(bus), None, "read command byte")?;
    // Polling, both ports inhibited during setup, translated scan code set 1.
    let desired = (config & !0x03) | 0x70;
    stage(command(bus, 0x60), None, "write command byte command")?;
    stage(data(bus, desired), None, "write command byte data")?;
    let actual = stage(configuration(bus), None, "verify command byte")?;
    if actual & 3 != 0 {
        return stage(
            Err(Error::Configuration(actual)),
            None,
            "interrupts still enabled",
        );
    }
    Ok(actual)
}

fn keyboard(bus: &mut impl Bus, config: u8) -> Result<(), Failure> {
    let channel = Channel::Keyboard;
    stage(gate(bus, channel, true), Some(channel), "enable port")?;
    stage(
        device(bus, channel, 0xf5),
        Some(channel),
        "disable scanning (F5)",
    )?;
    // When translation cannot be enabled, request native set 1 instead.
    let set = if config & 0x40 != 0 { 2 } else { 1 };
    stage(
        device(bus, channel, 0xf0),
        Some(channel),
        "select scan set (F0)",
    )?;
    stage(
        device(bus, channel, set),
        Some(channel),
        "scan set parameter",
    )?;
    stage(
        device(bus, channel, 0xf4),
        Some(channel),
        "enable scanning (F4)",
    )
}

fn mouse(bus: &mut impl Bus) -> Result<MouseFormat, Failure> {
    let channel = Channel::Mouse;
    stage(gate(bus, channel, true), Some(channel), "enable port")?;
    stage(
        device(bus, channel, 0xf5),
        Some(channel),
        "disable reporting (F5)",
    )?;
    stage(
        device(bus, channel, 0xf6),
        Some(channel),
        "set defaults (F6)",
    )?;
    // Microsoft, "Activating buttons 4-5 and wheel on PS/2 mice".
    // Request just the three-button wheel mode while reporting is off.
    // Standard mice accept the rates but continue to identify as ID 0.
    for rate in [200, 100, 80] {
        match device(bus, channel, 0xf3) {
            Err(Error::Rejected(_) | Error::ResendLimit) => break,
            result => stage(result, Some(channel), "set sample rate (F3)")?,
        }
        stage(device(bus, channel, rate), Some(channel), "sample rate")?;
    }
    stage(
        device(bus, channel, 0xf2),
        Some(channel),
        "identify mouse (F2)",
    )?;
    let id = stage(receive(bus, true, |_| true), Some(channel), "mouse ID")?;
    let format = match id {
        0 => MouseFormat::Standard,
        3 => MouseFormat::Wheel,
        _ => {
            return stage(
                Err(Error::MouseId(id)),
                Some(channel),
                "unsupported packet format",
            );
        }
    };
    stage(
        device(bus, channel, 0xf4),
        Some(channel),
        "enable reporting (F4)",
    )?;
    Ok(format)
}

pub fn start(bus: &mut impl Bus, elitebook: bool) -> Result<Start, Failure> {
    let result = (|| {
        let config = configure(bus)?;
        let keyboard = keyboard(bus, config);
        if keyboard.is_err() {
            stage(
                gate(bus, Channel::Keyboard, false),
                Some(Channel::Keyboard),
                "inhibit failed port",
            )?;
        }
        let mouse = if elitebook {
            mux::start(bus).or_else(|_| mouse(bus))
        } else {
            mouse(bus)
        };
        if mouse.is_err() {
            stage(
                gate(bus, Channel::Mouse, false),
                Some(Channel::Mouse),
                "inhibit failed port",
            )?;
        }
        Ok(Start {
            config,
            keyboard,
            mouse,
        })
    })();
    if result.is_err() {
        // A partially configured controller is not published. Attempt to
        // inhibit both ports independently even if one command fails.
        let _ = stop(bus, None);
    }
    result
}

pub fn stop(bus: &mut impl Bus, format: Option<MouseFormat>) -> Result<(), Failure> {
    let restore = if matches!(format, Some(MouseFormat::Synaptics { .. })) {
        stage(
            mux::restore(bus),
            Some(Channel::Mouse),
            "restore PS/2 relative mode",
        )
    } else {
        Ok(())
    };
    let keyboard = stage(
        gate(bus, Channel::Keyboard, false),
        Some(Channel::Keyboard),
        "stop port",
    );
    let mouse = stage(
        gate(bus, Channel::Mouse, false),
        Some(Channel::Mouse),
        "stop port",
    );
    restore.and(keyboard).and(mouse)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{collections::VecDeque, vec::Vec};

    // Model the controller gates, next-byte routing, command responses and
    // output buffer independently of the initialization routine.
    struct Fake {
        config: u8,
        output: VecDeque<(u8, u8)>,
        commands: Vec<u8>,
        writes: Vec<(Channel, u8)>,
        config_next: bool,
        aux_next: bool,
        elapsed: u32,
        delay: u32,
        missing: Option<Channel>,
        reject_keyboard: bool,
        resend_keyboard: bool,
        reject_rate: bool,
        mouse_id: u8,
        absent: bool,
        stuck_irq: bool,
        translation_supported: bool,
        route: Option<u8>,
        active: bool,
        mux: bool,
        echoes: Vec<u8>,
        pad: Vec<u8>,
        mode: u8,
        reject_mode: bool,
        missing_stick: bool,
    }
    impl Fake {
        fn new() -> Self {
            Self {
                config: 0x07,
                output: VecDeque::new(),
                commands: Vec::new(),
                writes: Vec::new(),
                config_next: false,
                aux_next: false,
                elapsed: 0,
                delay: 0,
                missing: None,
                reject_keyboard: false,
                resend_keyboard: false,
                reject_rate: false,
                mouse_id: 0,
                absent: false,
                stuck_irq: false,
                translation_supported: true,
                route: None,
                active: false,
                mux: false,
                echoes: Vec::new(),
                pad: Vec::new(),
                mode: 0,
                reject_mode: false,
                missing_stick: false,
            }
        }
        fn queue(&mut self, channel: Channel, value: u8) {
            self.output
                .push_back((if channel == Channel::Mouse { 0x21 } else { 1 }, value));
        }
    }
    impl Bus for Fake {
        fn status(&mut self) -> u8 {
            if self.absent {
                return 0xff;
            }
            if self.delay != 0 {
                self.delay -= 1;
                return 0;
            }
            self.output.front().map_or(0, |entry| entry.0)
        }
        fn read_data(&mut self) -> u8 {
            self.output.pop_front().unwrap().1
        }
        fn write_command(&mut self, value: u8) {
            assert!(self.output.is_empty());
            self.commands.push(value);
            if self.route.take().is_some() {
                assert!(matches!(value, 0xa7 | 0xa8));
                return;
            }
            match value {
                0xad => self.config |= 0x10,
                0xae => self.config &= !0x10,
                0xa7 => self.config |= 0x20,
                0xa8 => self.config &= !0x20,
                0x20 => self.queue(Channel::Keyboard, self.config),
                0x60 => self.config_next = true,
                0xd4 => self.aux_next = true,
                0xd3 => {}
                0x90..=0x93 if self.active => self.route = Some(value - 0x90),
                _ => panic!("unexpected controller command {value:#x}"),
            }
        }
        fn write_data(&mut self, value: u8) {
            assert!(self.output.is_empty());
            if self.commands.last() == Some(&0xd3) {
                self.echoes.push(value);
                if self.mux
                    && (self.echoes.ends_with(&[0xf0, 0x56, 0xa4])
                        || self.echoes.ends_with(&[0xf0, 0x56, 0xa5]))
                {
                    self.active = value == 0xa4;
                    self.queue(Channel::Mouse, 0x11);
                } else {
                    self.queue(Channel::Mouse, value);
                }
                return;
            }
            if let Some(port) = self.route.take() {
                assert_eq!(self.config & 0x20, 0);
                if port == 0 {
                    if !self.missing_stick {
                        self.queue(Channel::Mouse, 0xfa);
                        if value == 0xf2 {
                            self.queue(Channel::Mouse, 0);
                        }
                    }
                    return;
                }
                assert_eq!(port, 3);
                self.pad.push(value);
                // Neither a stick ACK nor an error on the pad is an ACK.
                self.output
                    .extend([(0x21, 0xfa), (0xe5, 0xfe), (0xe1, 0xfa)]);
                match value {
                    0xf6 => self.mode = 0,
                    20 if self
                        .pad
                        .ends_with(&[0xe8, 3, 0xe8, 0, 0xe8, 0, 0xe8, 1, 0xf3, 20]) =>
                    {
                        if !self.reject_mode {
                            self.mode = 0xc1;
                        }
                    }
                    0xe9 => {
                        let command = &self.pad[self.pad.len() - 9..];
                        let reply = match command {
                            [0xe8, 0, 0xe8, 0, 0xe8, 0, 0xe8, 0, 0xe9] => [5, 0x47, 0x17],
                            [0xe8, 0, 0xe8, 0, 0xe8, 0, 0xe8, 2, 0xe9] => [0xd0, 0, 0x73],
                            [0xe8, 0, 0xe8, 0, 0xe8, 0, 0xe8, 1, 0xe9] => [0x18, 0x57, self.mode],
                            _ => panic!("invalid Synaptics query {command:x?}"),
                        };
                        self.output.extend(reply.map(|b| (0xe1, b)));
                    }
                    _ => {}
                }
                return;
            }
            if core::mem::take(&mut self.config_next) {
                self.config = value | if self.stuck_irq { 1 } else { 0 };
                if !self.translation_supported {
                    self.config &= !0x40;
                }
                return;
            }
            let channel = if core::mem::take(&mut self.aux_next) {
                Channel::Mouse
            } else {
                Channel::Keyboard
            };
            assert_eq!(
                self.config
                    & if channel == Channel::Mouse {
                        0x20
                    } else {
                        0x10
                    },
                0
            );
            self.writes.push((channel, value));
            if self.missing == Some(channel) {
                return;
            }
            if channel == Channel::Mouse && value == 0xf3 && self.reject_rate {
                self.queue(channel, 0xfc);
                return;
            }
            if channel == Channel::Keyboard && value == 0xf5 {
                if self.reject_keyboard {
                    self.queue(channel, 0xfc);
                    return;
                }
                if core::mem::take(&mut self.resend_keyboard) {
                    // Firmware data and a damaged ACK must not be accepted.
                    self.queue(Channel::Mouse, 0xfa);
                    self.output.push_back((0x81, 0xfa));
                    self.queue(channel, 0x1e);
                    self.queue(channel, 0xfe);
                    self.delay = 8;
                    return;
                }
            }
            self.queue(channel, 0xfa);
            if channel == Channel::Mouse && value == 0xf2 {
                self.queue(channel, self.mouse_id);
            }
        }
        fn begin_wait(&mut self) {
            self.elapsed = 0;
        }
        fn expired(&mut self) -> bool {
            self.elapsed += 1;
            self.elapsed >= 32
        }
        fn settle(&mut self) {}
    }

    #[test]
    fn native_pad_checks_mode_and_restores_relative_packets_on_stop() {
        for missing in [false, true] {
            let mut bus = Fake::new();
            bus.mux = true;
            bus.missing_stick = missing;
            let result = start(&mut bus, true).unwrap();
            assert_eq!(result.mouse, Ok(MouseFormat::Synaptics { stick: !missing }));
            assert_eq!(result.keyboard, Ok(()));
            assert!(bus.active && bus.mode == 0xc1);
            assert_eq!(bus.pad.last(), Some(&0xf4));
            stop(&mut bus, result.mouse.ok()).unwrap();
            assert!(!bus.active);
            assert_eq!(bus.mode, 0);
            assert_eq!(bus.config & 0x30, 0x30);
        }
    }

    #[test]
    fn missing_mux_or_unconfirmed_mode_falls_back_to_relative_mouse() {
        for mux in [false, true] {
            let mut bus = Fake::new();
            bus.mux = mux;
            bus.reject_mode = true;
            let result = start(&mut bus, true).unwrap();
            assert_eq!(result.mouse, Ok(MouseFormat::Standard));
            assert_eq!(result.keyboard, Ok(()));
            assert!(!bus.active);
            assert_eq!(bus.pad.is_empty(), !mux);
            if mux {
                assert!(bus.pad.ends_with(&[0xf5, 0xf6]));
            }
        }
    }

    #[test]
    fn admits_both_ports_and_stops_without_waiting_for_device_ack() {
        let mut bus = Fake::new();
        bus.queue(Channel::Keyboard, 0x1e); // firmware residue
        let result = start(&mut bus, false).unwrap();
        assert_eq!(result.config & 0x73, 0x70);
        assert_eq!(result.keyboard, Ok(()));
        assert_eq!(result.mouse, Ok(MouseFormat::Standard));
        assert_eq!(
            bus.writes,
            [
                (Channel::Keyboard, 0xf5),
                (Channel::Keyboard, 0xf0),
                (Channel::Keyboard, 2),
                (Channel::Keyboard, 0xf4),
                (Channel::Mouse, 0xf5),
                (Channel::Mouse, 0xf6),
                (Channel::Mouse, 0xf3),
                (Channel::Mouse, 200),
                (Channel::Mouse, 0xf3),
                (Channel::Mouse, 100),
                (Channel::Mouse, 0xf3),
                (Channel::Mouse, 80),
                (Channel::Mouse, 0xf2),
                (Channel::Mouse, 0xf4),
            ]
        );
        assert_eq!(bus.config & 0x33, 0);
        bus.missing = Some(Channel::Mouse);
        stop(&mut bus, result.mouse.ok()).unwrap();
        assert_eq!(bus.config & 0x33, 0x30);
    }

    #[test]
    fn controller_without_translation_requests_native_scan_set_one() {
        let mut bus = Fake::new();
        bus.translation_supported = false;
        let result = start(&mut bus, false).unwrap();
        assert_eq!(result.config & 0x40, 0);
        assert_eq!(result.keyboard, Ok(()));
        assert_eq!(result.mouse, Ok(MouseFormat::Standard));
        assert_eq!(
            &bus.writes[..4],
            &[
                (Channel::Keyboard, 0xf5),
                (Channel::Keyboard, 0xf0),
                (Channel::Keyboard, 1),
                (Channel::Keyboard, 0xf4),
            ]
        );
    }

    #[test]
    fn missing_auxiliary_keeps_keyboard_and_inhibits_mouse() {
        let mut bus = Fake::new();
        bus.missing = Some(Channel::Mouse);
        let result = start(&mut bus, false).unwrap();
        assert_eq!(result.keyboard, Ok(()));
        assert_eq!(
            result.mouse,
            Err(Failure {
                channel: Some(Channel::Mouse),
                operation: "disable reporting (F5)",
                error: Error::Timeout {
                    status: 0,
                    last: None
                }
            })
        );
        assert_eq!(bus.config & 0x33, 0x20);
        assert!(!bus.writes.contains(&(Channel::Mouse, 0xf4)));
    }

    #[test]
    fn refused_keyboard_does_not_prevent_mouse() {
        let mut bus = Fake::new();
        bus.reject_keyboard = true;
        let result = start(&mut bus, false).unwrap();
        assert_eq!(result.keyboard.unwrap_err().error, Error::Rejected(0xfc));
        assert_eq!(result.mouse, Ok(MouseFormat::Standard));
        assert_eq!(bus.config & 0x33, 0x10);
    }

    #[test]
    fn retries_only_real_resend_and_ignores_stale_and_damaged_responses() {
        let mut bus = Fake::new();
        bus.resend_keyboard = true;
        let result = start(&mut bus, false).unwrap();
        assert_eq!(result.keyboard, Ok(()));
        assert_eq!(result.mouse, Ok(MouseFormat::Standard));
        assert_eq!(
            bus.writes
                .iter()
                .filter(|entry| **entry == (Channel::Keyboard, 0xf5))
                .count(),
            2
        );
    }

    #[test]
    fn refused_rate_command_keeps_standard_mouse() {
        let mut bus = Fake::new();
        bus.reject_rate = true;
        let result = start(&mut bus, false).unwrap();
        assert_eq!(result.mouse, Ok(MouseFormat::Standard));
        assert!(bus.writes.ends_with(&[
            (Channel::Mouse, 0xf3),
            (Channel::Mouse, 0xf2),
            (Channel::Mouse, 0xf4),
        ]));
    }

    #[test]
    fn admits_three_button_wheel_format() {
        let mut bus = Fake::new();
        bus.mouse_id = 3;
        let result = start(&mut bus, false).unwrap();
        assert_eq!(result.mouse, Ok(MouseFormat::Wheel));
        assert_eq!(bus.writes.last(), Some(&(Channel::Mouse, 0xf4)));
    }

    #[test]
    fn refuses_unknown_mouse_packet_format_and_disables_failed_port() {
        let mut bus = Fake::new();
        bus.mouse_id = 4;
        let result = start(&mut bus, false).unwrap();
        assert_eq!(result.mouse.unwrap_err().error, Error::MouseId(4));
        assert_eq!(result.keyboard, Ok(()));
        assert_eq!(bus.config & 0x30, 0x20);
        assert!(!bus.writes.contains(&(Channel::Mouse, 0xf4)));
    }

    #[test]
    fn absent_controller_never_writes_ports_and_configuration_failure_gates_both() {
        let mut bus = Fake::new();
        bus.absent = true;
        assert_eq!(
            start(&mut bus, false).unwrap_err().error,
            Error::Unavailable
        );
        assert!(bus.commands.is_empty() && bus.writes.is_empty());
        let mut bus = Fake::new();
        bus.stuck_irq = true;
        assert!(matches!(
            start(&mut bus, false).unwrap_err().error,
            Error::Configuration(_)
        ));
        assert_eq!(bus.config & 0x30, 0x30);
        assert!(bus.writes.is_empty());
    }
}
