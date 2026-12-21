//! HP 161C wiring. Active PS/2 Multiplexing 1.1 §§3.2–3.8,
//! Synaptics PS/2 TouchPad Interfacing Guide §§4.2–4.4.
use super::{Bus, Channel, Error, MouseFormat, command, data, gate, receive, receive_if};

const PAD: u8 = 3;
const STICK: u8 = 0;
const ABSOLUTE_W: u8 = 0xc1;

fn switch(bus: &mut impl Bus, enable: bool) -> Result<(), Error> {
    let action = if enable { 0xa4 } else { 0xa5 };
    for (value, expected) in [(0xf0, 0xf0), (0x56, 0x56), (action, 0x11)] {
        command(bus, 0xd3)?;
        data(bus, value)?;
        let reply = receive(bus, true, |_| true)?;
        if reply != expected {
            return Err(Error::Configuration(reply));
        }
    }
    Ok(())
}

fn route(bus: &mut impl Bus, port: u8, enabled: bool) -> Result<(), Error> {
    command(bus, 0x90 | port)?;
    gate(bus, Channel::Mouse, enabled)
}

fn read(bus: &mut impl Bus, port: u8, ack: bool) -> Result<u8, Error> {
    // The top two bits now select the source, bit 2 signals an error.
    // Never use a keyboard or stick byte to complete a pad command.
    receive_if(bus, |s, byte| {
        s & 0xe4 == (port << 6) | 0x20 && (!ack || matches!(byte, 0xfa | 0xfe | 0xfc | 0xfd))
    })
}

fn send(bus: &mut impl Bus, port: u8, value: u8) -> Result<(), Error> {
    for _ in 0..3 {
        command(bus, 0x90 | port)?;
        data(bus, value)?;
        match read(bus, port, true)? {
            0xfa => return Ok(()),
            0xfe => continue,
            reply => return Err(Error::Rejected(reply)),
        }
    }
    Err(Error::ResendLimit)
}

fn encode(bus: &mut impl Bus, value: u8) -> Result<(), Error> {
    for shift in [6, 4, 2, 0] {
        send(bus, PAD, 0xe8)?;
        send(bus, PAD, (value >> shift) & 3)?;
    }
    Ok(())
}

fn query(bus: &mut impl Bus, number: u8) -> Result<[u8; 3], Error> {
    encode(bus, number)?;
    send(bus, PAD, 0xe9)?;
    Ok([
        read(bus, PAD, false)?,
        read(bus, PAD, false)?,
        read(bus, PAD, false)?,
    ])
}

fn probe(bus: &mut impl Bus) -> Result<MouseFormat, Error> {
    for port in 0..4 {
        route(bus, port, port == PAD)?;
    }
    gate(bus, Channel::Mouse, true)?;
    send(bus, PAD, 0xf5)?;
    send(bus, PAD, 0xf6)?;
    let [minor, signature, model] = query(bus, 0)?;
    if signature != 0x47 || (model & 15, minor) != (7, 5) {
        return Err(Error::MouseId(signature));
    }
    // Extended packets, multi-finger and width sensing, no guest device
    // or four-button encoding. The middle capability byte varies by model.
    let [high, _, low] = query(bus, 2)?;
    if high & 0x80 == 0 || low & 0x8b != 3 {
        return Err(Error::Configuration(low));
    }
    encode(bus, ABSOLUTE_W)?;
    send(bus, PAD, 0xf3)?;
    send(bus, PAD, 20)?;
    let mode = query(bus, 1)?[2];
    if mode != ABSOLUTE_W {
        return Err(Error::Configuration(mode));
    }
    // AUX0 is an independent three-byte pointing stick on the 8460p.
    route(bus, STICK, true)?;
    let stick = (|| {
        for byte in [0xf5, 0xf6, 0xf2] {
            send(bus, STICK, byte)?;
        }
        let id = read(bus, STICK, false)?;
        if id != 0 {
            return Err(Error::MouseId(id));
        }
        send(bus, STICK, 0xf4)
    })()
    .is_ok();
    if !stick {
        route(bus, STICK, false)?;
    }
    send(bus, PAD, 0xf4)?;
    Ok(MouseFormat::Synaptics { stick })
}

pub(super) fn restore(bus: &mut impl Bus) -> Result<(), Error> {
    // F6 clears absolute mode. Always attempt deactivation, even when
    // the pad stopped answering. D4 also reverts the KBC on legacy retry.
    let reset = send(bus, PAD, 0xf5).and_then(|_| send(bus, PAD, 0xf6));
    let inhibit = gate(bus, Channel::Mouse, false);
    reset.and(inhibit).and(switch(bus, false))
}

pub(super) fn start(bus: &mut impl Bus) -> Result<MouseFormat, Error> {
    if let Err(e) = switch(bus, true) {
        let _ = switch(bus, false);
        return Err(e);
    }
    probe(bus).inspect_err(|_| {
        let _ = restore(bus);
    })
}
