//! HP 161C F.22 thermal scope. Only GFRM receives a live sample.
//! The wake probe owns private packages and collects notifications.
//! No EC selector, fan target or thermal trip point is ever programmed.
use super::*;

const ZONES: [Name; 5] = [*b"CPUZ", *b"GFXZ", *b"EXTZ", *b"LOCZ", *b"BATZ"];

pub struct Thermal<'a>(Namespace<'a>);

impl<'a> Thermal<'a> {
    pub fn parse(root: &Namespace<'a>, ec: &EcPower<'a>) -> Result<Self> {
        if ec.namespace().field(*b"FRDC")?
            != Some(Field {
                region: *b"ECRM",
                space: 3,
                flags: 1,
                bit: 0x2e * 8,
                width: 8,
            })
        {
            return Err(Error::Type);
        }
        let mut ns = Namespace::empty(2);
        ns.load(
            Cursor(root.thermal?.ok_or(unbound(b"_TZ_"))?),
            Scope::Thermal,
            0,
        )?;
        let thermal = Self(ns);
        // Refuse to start polling when the code does not consume the
        // admitted input, even if it happens to return a plausible RPM.
        thermal.fan_rpm(0)?;
        thermal.fan_rpm(96)?;
        Ok(thermal)
    }

    fn index(&self, name: &Name) -> Result<usize> {
        self.0.find(name).ok_or(unbound(name))
    }

    pub fn fan_rpm(&self, counter: u8) -> Result<u32> {
        let mut io = Fan {
            sample: Some(counter),
            held: false,
        };
        let mut state = self.0.state;
        let value = Engine {
            ns: &self.0,
            vars: &mut state,
            io: &mut io,
            fuel: 256,
        }
        .method(self.index(b"GFRM")?, &[], 0)?
        .number()?;
        if io.sample.is_some() || io.held {
            return Err(Error::Type);
        }
        value.try_into().map_err(|_| Error::Type)
    }

    /// Check the two calls made by HWAK without publishing state or
    /// notifying hardware. This cannot authorize entry to S3.
    pub fn probe_wake(&self) -> Result<u8> {
        let mut wake = self.reset()?;
        self.initialize(&mut wake, 1)?;
        Ok(wake.pending)
    }

    pub(super) fn reset(&self) -> Result<Wake> {
        let mut wake = Wake {
            state: self.0.state,
            held: false,
            pending: 0,
            notifications: 0,
        };
        self.invoke(&mut wake, b"RETD", &[])?;
        for (name, value) in [(b"LARE", 0), (b"LARP", 0), (b"CUZO", 255), (b"LATR", 0)] {
            let Object::Package { first, count: 6 } = self.0.entries[self.index(name)?].object
            else {
                return Err(Error::Type);
            };
            for i in first..first + 6 {
                if wake.state.1 & (1u64 << i) == 0 || wake.state.0[i] != value {
                    return Err(Error::Type);
                }
            }
        }
        if wake.pending != 0
            || wake.state.0[self.index(b"THSC")?] != 31
            || wake.state.0[self.index(b"WHTR")?] != 31
        {
            return Err(Error::Type);
        }
        Ok(wake)
    }

    pub(super) fn initialize(&self, wake: &mut Wake, arg: u64) -> Result<()> {
        for name in ZONES {
            if !matches!(self.0.entries[self.index(&name)?].object, Object::Zone) {
                return Err(Error::Type);
            }
        }
        self.invoke(wake, b"INTM", &[arg])
    }

    fn invoke(&self, wake: &mut Wake, method: &Name, args: &[u64]) -> Result<()> {
        let mut vars = wake.state;
        let result = Engine {
            ns: &self.0,
            vars: &mut vars,
            io: wake,
            fuel: 1024,
        }
        .method(self.index(method)?, args, 0)?;
        if result != Value::Void || wake.held {
            return Err(Error::Type);
        }
        wake.state = vars;
        Ok(())
    }
}

struct Fan {
    sample: Option<u8>,
    held: bool,
}

fn mutex(held: &mut bool, timeout: Option<u16>) -> Result<()> {
    match (*held, timeout) {
        (false, Some(0xffff)) => *held = true,
        (true, None) => *held = false,
        _ => return Err(Error::Type),
    }
    Ok(())
}

impl Bindings for Fan {
    fn read(&mut self, path: &[u8]) -> Result<u64> {
        match path {
            b"_SB_PCI0LPCBEC0_ECRG" if !self.held => Ok(1),
            b"_SB_PCI0LPCBEC0_FRDC" if self.held => {
                self.sample.take().map(u64::from).ok_or(Error::Type)
            }
            _ => Err(unbound(path)),
        }
    }
    fn mutex(&mut self, path: &[u8], timeout: Option<u16>) -> Result<()> {
        if path != b"_SB_PCI0LPCBEC0_ECMX" {
            return Err(unbound(path));
        }
        mutex(&mut self.held, timeout)
    }
}

pub(super) struct Wake {
    state: State,
    held: bool,
    pub(super) pending: u8,
    pub(super) notifications: u16,
}
impl Bindings for Wake {
    fn read(&mut self, path: &[u8]) -> Result<u64> {
        if path != b"_SB_PCI0LPCBEC0_ECRG" {
            return Err(unbound(path));
        }
        Ok(1)
    }
    fn mutex(&mut self, path: &[u8], timeout: Option<u16>) -> Result<()> {
        if path != b"THER" {
            return Err(unbound(path));
        }
        mutex(&mut self.held, timeout)
    }
    fn notify(&mut self, path: &[u8], code: u64) -> Result<()> {
        if code != 0x80 || self.held {
            return Err(Error::Type);
        }
        let zone = ZONES
            .iter()
            .position(|name| name == path)
            .ok_or_else(|| unbound(path))?;
        self.pending |= 1 << zone;
        self.notifications += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fan_requires_a_single_locked_counter_read() {
        let field = b"_SB_PCI0LPCBEC0_FRDC";
        let lock = b"_SB_PCI0LPCBEC0_ECMX";
        let mut io = Fan {
            sample: Some(96),
            held: false,
        };
        assert!(io.read(field).is_err());
        assert!(io.mutex(lock, Some(0)).is_err());
        io.mutex(lock, Some(0xffff)).unwrap();
        assert!(io.mutex(lock, Some(0xffff)).is_err());
        assert!(io.read(b"_SB_PCI0LPCBEC0_FTGC").is_err());
        assert!(io.write(field, 1).is_err());
        assert_eq!(io.read(field), Ok(96));
        assert!(io.read(field).is_err());
        io.mutex(lock, None).unwrap();
        assert!(io.mutex(lock, None).is_err());
    }

    #[test]
    fn wake_probe_only_accepts_known_zone_status_changes_outside_ther() {
        let mut wake = Wake {
            state: Namespace::empty(2).state,
            held: false,
            pending: 0,
            notifications: 0,
        };
        wake.mutex(b"THER", Some(0xffff)).unwrap();
        assert!(wake.notify(b"CPUZ", 0x80).is_err());
        wake.mutex(b"THER", None).unwrap();
        assert!(wake.notify(b"CPUZ", 0x81).is_err());
        assert!(wake.notify(b"PCHZ", 0x80).is_err());
        assert!(wake.write(b"_SB_PCI0LPCBEC0_CRZN", 1).is_err());
        for _ in 0..2 {
            wake.notify(b"GFXZ", 0x80).unwrap();
        }
        assert_eq!((wake.pending, wake.notifications), (2, 2));
    }
}
