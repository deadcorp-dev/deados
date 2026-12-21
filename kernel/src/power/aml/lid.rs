use super::*;

/// A PNP0C0D method with precisely one input bit and no external side
/// effects. Evaluate both inputs at boot, so polling never interprets
/// firmware or chooses ports. The EC driver independently admits CLID.
#[derive(Clone, Copy)]
pub struct Lid([bool; 2]);

impl Lid {
    pub fn open(&self, clid: bool) -> bool {
        self.0[usize::from(clid)]
    }

    // Only direct devices of \_SB are relevant to the selected profile.
    // Unknown terms invalidate this optional binding without losing S5.
    pub(super) fn scan(mut bus: Cursor<'_>, mut found: Option<Self>) -> Result<Option<Self>> {
        while !bus.0.is_empty() {
            match bus.byte()? {
                0x08 => {
                    bus.path()?;
                    match bus.peek()? {
                        0x11..=0x13 => {
                            bus.byte()?;
                            bus.package()?;
                        }
                        0x0d => {
                            let len = bus.0.iter().position(|b| *b == 0).ok_or(Error::Truncated)?;
                            bus.take(len + 1)?;
                        }
                        _ => {
                            bus.integer(u64::MAX)?;
                        }
                    }
                }
                0x10 | 0x14 => {
                    bus.package()?;
                }
                0x5b => match bus.byte()? {
                    0x01 => {
                        bus.path()?;
                        bus.byte()?;
                    }
                    0x80 => {
                        bus.path()?;
                        bus.byte()?;
                        bus.integer(u64::MAX)?;
                        bus.integer(u64::MAX)?;
                    }
                    0x82 => {
                        let mut device = bus.package()?;
                        if device.path()? != b"LID_" {
                            continue;
                        }
                        if found.is_some() {
                            return Err(Error::Duplicate);
                        }
                        if device.byte()? != 0x08
                            || device.path()? != b"_HID"
                            || device.integer(u64::MAX)? != 0x0d0cd041
                            || device.byte()? != 0x14
                        {
                            return Err(Error::Type);
                        }
                        let mut body = device.package()?;
                        if !device.0.is_empty() || body.path()? != b"_LID" || body.byte()? != 0 {
                            return Err(Error::Type);
                        }
                        let values = [eval::lid(body.0, false)?, eval::lid(body.0, true)?];
                        if values != [false, true] {
                            return Err(Error::Type);
                        }
                        found = Some(Self(values));
                    }
                    0x81 | 0x83..=0x87 => {
                        bus.package()?;
                    }
                    op => return Err(Error::Unsupported(op)),
                },
                0xa3 => (),
                op => return Err(Error::Unsupported(op)),
            }
        }
        Ok(found)
    }
}
