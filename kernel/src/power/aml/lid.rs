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

    pub(super) fn decode(mut device: Cursor<'_>) -> Result<Self> {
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
        Ok(Self(values))
    }
}
