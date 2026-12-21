//! HP 161C F.22. Evaluate the EC0 power methods against one sample.
//! ECRG describes the supplied snapshot. No _REG, global EC state change,
//! field write, or notification is permitted during a status query.
use super::*;
use crate::power::battery::{DEVICE, EC_HASH};

pub struct EcPower<'a> {
    ns: Namespace<'a>,
    hp_address: u64,
    source: [Field; 3],
}

impl<'a> EcPower<'a> {
    pub fn parse(dsdt: &'a [u8], root: &Namespace<'a>) -> Result<Self> {
        if dsdt.get(10..24) != Some(b"HPQOEM161C    ") || dsdt[8] != 2 {
            return Err(Error::Table);
        }
        let bytes = dsdt.get(DEVICE).ok_or(Error::Truncated)?;
        if bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        }) != EC_HASH
        {
            return Err(Error::Table);
        }
        let mut outer = Cursor(bytes);
        if outer.take(2)? != b"\x5b\x82" {
            return Err(Error::Encoding);
        }
        let mut body = outer.package()?;
        if !outer.0.is_empty() || body.path()? != b"EC0_" {
            return Err(Error::Encoding);
        }
        let mut ns = Namespace::empty(2);
        ns.load(body, Scope::EmbeddedController, 0)?;
        let region = |ns: &Namespace<'_>, name: &Name, kind: u8, size: u64| -> Result<u64> {
            match ns.entries[ns.find(name).ok_or(Error::Encoding)?].object {
                Object::Region { base, space, bytes } if space == kind && bytes == size => Ok(base),
                _ => Err(Error::Type),
            }
        };
        if region(&ns, b"ECRM", 3, 255)? != 0 {
            return Err(Error::Encoding);
        }
        let hp_address = region(root, b"HPDF", 0, 0x17c)?;
        for (name, bit, width) in [(*b"DTCD", 680, 32), (*b"SLPT", 0, 4)] {
            if root.field(name)?
                != Some(Field {
                    region: *b"HPDF",
                    space: 0,
                    flags: 0x10,
                    bit,
                    width,
                })
            {
                return Err(Error::Encoding);
            }
        }
        let select = |name, shift: u64, width| {
            let field = ns.field(name)?.ok_or(Error::Encoding)?;
            if field
                != (Field {
                    region: *b"ECRM",
                    space: 3,
                    flags: 1,
                    bit: 0x84 * 8 + shift,
                    width,
                })
            {
                return Err(Error::Type);
            }
            Ok(field)
        };
        let source = [
            select(*b"ADP_", 0, 1)?,
            select(*b"ADID", 1, 2)?,
            select(*b"BATP", 4, 4)?,
        ];
        let available = ns.find(b"ECRG").ok_or(Error::Encoding)?;
        if !matches!(ns.entries[available].object, Object::Integer) {
            return Err(Error::Type);
        }
        ns.state.0[available] = 1;
        Ok(Self {
            ns,
            hp_address,
            source,
        })
    }

    /// The caller must independently verify the complete HPDF range as
    /// reserved ACPI NVS and acquire the firmware lock before access.
    pub fn hp_region(&self) -> (u64, u64) {
        (self.hp_address, 0x17c)
    }

    #[cfg(test)]
    pub(super) fn namespace(&self) -> &Namespace<'a> {
        &self.ns
    }

    pub fn source(&self, raw: u8, dtcd: u32) -> Result<(bool, u8)> {
        let mut io = Sample {
            raw,
            dtcd,
            fields: self.source,
            held: None,
        };
        let mut vars = self.ns.state;
        let mut engine = Engine {
            ns: &self.ns,
            vars: &mut vars,
            io: &mut io,
            fuel: 1024,
        };
        let ac = engine.method(self.index(b"GACS")?, &[], 0)?.number()?;
        let packs = engine.method(self.index(b"GBAP")?, &[], 0)?.number()?;
        if io.held.is_some() || ac > 1 || packs > 15 {
            return Err(Error::Type);
        }
        Ok((ac != 0, packs as u8))
    }
    fn index(&self, name: &Name) -> Result<usize> {
        self.ns.find(name).ok_or(Error::Unbound(*name))
    }
}

struct Sample {
    raw: u8,
    dtcd: u32,
    fields: [Field; 3],
    held: Option<Name>,
}
impl Bindings for Sample {
    fn mutex(&mut self, path: &[u8], timeout: Option<u16>) -> Result<()> {
        // Single synchronous owner. No blocking, nesting or lock sharing
        // with live AML. An unmatched release invalidates the whole sample.
        if !matches!(path, b"ECMX" | b"BTMX") {
            return Err(unbound(path));
        }
        match (self.held, timeout) {
            (None, Some(0xffff)) => self.held = Some(path.try_into().unwrap()),
            (Some(lock), None) if lock == path => self.held = None,
            _ => return Err(Error::Type),
        }
        Ok(())
    }
    fn read(&mut self, path: &[u8]) -> Result<u64> {
        if path == b"DTCD" && self.held.is_none() {
            return Ok(u64::from(self.dtcd));
        }
        if self.held != Some(*b"ECMX") {
            return Err(unbound(path));
        }
        let index = match path {
            b"ADP_" => 0,
            b"ADID" => 1,
            b"BATP" => 2,
            _ => return Err(unbound(path)),
        };
        let f = self.fields[index];
        Ok((u64::from(self.raw) >> (f.bit % 8)) & ((1 << f.width) - 1))
    }
}
