//! F.22 sleep service validation. All fields below are private values.
//! There is no port, timer, firmware lock or NVS writer in this binding.
use super::*;
use bus::{
    Declaration,
    Declaration::{Method, Region, Scope},
    once, visit,
};

const REGISTERS: [Name; 5] = [*b"EAX_", *b"EBX_", *b"ECX_", *b"EDX_", *b"REFS"];
const REQUESTS: [[u64; 5]; 4] = [
    [0xea83, 0, 0, 0, 0],
    [0x5d, 3, 0, 0, 0],
    [0xea80, 0, 0, 0, 0],
    [0x5d, 1, 0, 0, 0],
];

pub(super) struct Service<'a> {
    ns: Namespace<'a>,
    entry: usize,
}

impl<'a> Service<'a> {
    pub(super) fn parse(root: &Namespace<'a>) -> Result<Self> {
        let bindings = root.services?;
        if bindings.mutex != Some(0) || root.mask != u64::MAX {
            return Err(Error::Type);
        }
        let ssmi = bindings.ssmi.ok_or(unbound(b"SSMI"))?;
        let pci = bindings.pci.ok_or(unbound(b"PCI0"))?;
        let mut ns = Namespace::empty(2);
        let mut trigger = None;
        // The F.22 PCI0 block reopens the root to declare PMIO and
        // later defines APMS in a second field list for that region.
        visit(Cursor(pci), |decl| {
            match decl {
                Method(b"_SB_PCI0GSWS", true, 1, code) => once(&mut trigger, code)?,
                Method(b"_SB_PCI0GSWS" | b"GSWS", ..) => return Err(Error::Encoding),
                Scope(b"", body) => visit(body, |item| {
                    match item {
                        Region(b"PMIO", 1, Some(0x400), 0x80) => {
                            ns.insert(
                                b"PMIO",
                                Object::Region {
                                    space: 1,
                                    base: 0x400,
                                    bytes: 0x80,
                                },
                            )?;
                        }
                        Region(b"PMIO", ..) => return Err(Error::Type),
                        Declaration::Field(bytes) if Cursor(bytes).path()? == b"PMIO" => {
                            *ns.fields
                                .iter_mut()
                                .find(|f| f.is_empty())
                                .ok_or(Error::Limit)? = bytes;
                        }
                        _ => (),
                    }
                    Ok(())
                })?,
                _ => (),
            }
            Ok(())
        })?;
        let port = root.find(b"SPRT").ok_or(unbound(b"SPRT"))?;
        if !matches!(
            root.entries[port].object,
            Object::Region {
                space: 1,
                base: 0xb2,
                bytes: 2
            }
        ) || root.field(*b"SSMP")?
            != Some(Field {
                region: *b"SPRT",
                space: 1,
                flags: 0x11,
                bit: 0,
                width: 8,
            })
            || ns.field(*b"APMS")?
                != Some(Field {
                    region: *b"PMIO",
                    space: 1,
                    flags: 1,
                    bit: 0x34 * 8 + 5,
                    width: 1,
                })
        {
            return Err(Error::Type);
        }
        for (i, name) in REGISTERS.into_iter().enumerate() {
            if root.field(name)?
                != Some(Field {
                    region: *b"HPDF",
                    space: 0,
                    flags: 0x10,
                    bit: 0x11 * 8 + 32 * i as u64,
                    width: 32,
                })
            {
                return Err(Error::Type);
            }
        }
        let entry = ns.insert(b"SSMI", Object::Method(5, ssmi))?;
        ns.insert(b"GSWS", Object::Method(1, trigger.ok_or(unbound(b"GSWS"))?))?;
        Ok(Self { ns, entry })
    }

    pub(super) fn simulate(&self, args: &[u64], busy: [u16; 2], reply: u32) -> Result<u32> {
        if !REQUESTS.iter().any(|request| args == request) {
            return Err(Error::Type);
        }
        let mut transaction = Transaction {
            phase: Phase::Idle,
            expected: [(args[0] << 16) as u32, args[1] as u32, 0, 0, 0],
            busy,
            reply,
        };
        let mut vars = self.ns.state;
        let result = Engine {
            ns: &self.ns,
            vars: &mut vars,
            io: &mut transaction,
            fuel: 1024,
        }
        .method(self.entry, args, 0)?
        .number()?;
        if transaction.phase != Phase::Done || result != u64::from(reply) {
            return Err(Error::Type);
        }
        Ok(reply)
    }
}

/// Exercise the four observed S3 requests with a busy poll on each
/// side of the trigger. Echo a distinct model response for each one.
/// The result describes only AML execution, never firmware readiness.
pub fn probe_smi(root: &Namespace<'_>) -> Result<usize> {
    let service = Service::parse(root)?;
    for (i, request) in REQUESTS.iter().enumerate() {
        service.simulate(request, [1, 1], 0x1234_0000 + i as u32)?;
    }
    Ok(REQUESTS.len())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Register(usize),
    Poll(usize),
    Busy(usize),
    Trigger,
    Settle,
    Response,
    Release,
    Done,
}

struct Transaction {
    phase: Phase,
    expected: [u32; 5],
    busy: [u16; 2],
    reply: u32,
}

impl Bindings for Transaction {
    fn local_name(&self, path: &[u8], absolute: bool) -> Option<Name> {
        (absolute && path == b"_SB_PCI0GSWS").then_some(*b"GSWS")
    }
    fn mutex(&mut self, path: &[u8], timeout: Option<u16>) -> Result<()> {
        self.phase = match (self.phase, path, timeout) {
            (Phase::Idle, b"MSMI", Some(0xffff)) => Phase::Register(0),
            (Phase::Release, b"MSMI", None) => Phase::Done,
            _ => return Err(Error::Type),
        };
        Ok(())
    }
    fn write(&mut self, path: &[u8], value: u64) -> Result<()> {
        self.phase = match self.phase {
            Phase::Register(i) if path == REGISTERS[i] && value == u64::from(self.expected[i]) => {
                if i + 1 == REGISTERS.len() {
                    Phase::Poll(0)
                } else {
                    Phase::Register(i + 1)
                }
            }
            Phase::Trigger if path == b"SSMP" && value == 0xf3 => Phase::Settle,
            _ => return Err(unbound(path)),
        };
        Ok(())
    }
    fn stall(&mut self, us: u8) -> Result<()> {
        self.phase = match (self.phase, us) {
            (Phase::Busy(i), 1) => Phase::Poll(i),
            (Phase::Settle, 50) => Phase::Poll(1),
            _ => return Err(Error::Type),
        };
        Ok(())
    }
    fn read(&mut self, path: &[u8]) -> Result<u64> {
        match (self.phase, path) {
            (Phase::Poll(i), b"APMS") => {
                if self.busy[i] != 0 {
                    self.busy[i] -= 1;
                    self.phase = Phase::Busy(i);
                    return Ok(1);
                }
                self.phase = if i == 0 {
                    Phase::Trigger
                } else {
                    Phase::Response
                };
                Ok(0)
            }
            (Phase::Response, b"REFS") => {
                self.phase = Phase::Release;
                Ok(u64::from(self.reply))
            }
            _ => Err(unbound(path)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulated_service_rejects_reordering_and_premature_completion() {
        let mut io = Transaction {
            phase: Phase::Idle,
            busy: [1, 1],
            expected: [0x5d0000, 3, 0, 0, 0],
            reply: 0x76543210,
        };
        assert!(io.write(b"EAX_", 0x5d0000).is_err());
        io.mutex(b"MSMI", Some(0xffff)).unwrap();
        assert!(io.write(b"EBX_", 3).is_err());
        assert!(io.write(b"EAX_", 0x5d).is_err());
        for (reg, value) in REGISTERS.iter().zip(io.expected) {
            io.write(reg, u64::from(value)).unwrap();
        }
        assert!(io.write(b"SSMP", 0xf3).is_err());
        for i in 0..2 {
            assert_eq!(io.read(b"APMS"), Ok(1));
            assert!(io.read(b"APMS").is_err());
            assert!(io.read(b"REFS").is_err());
            io.stall(1).unwrap();
            assert_eq!(io.read(b"APMS"), Ok(0));
            if i == 0 {
                assert!(io.write(b"SSMP", 0).is_err());
                io.write(b"SSMP", 0xf3).unwrap();
                assert!(io.stall(49).is_err());
                io.stall(50).unwrap();
            }
        }
        assert!(io.mutex(b"MSMI", None).is_err());
        assert_eq!(io.read(b"REFS"), Ok(0x76543210));
        io.mutex(b"MSMI", None).unwrap();
        assert!(io.read(b"REFS").is_err());
        assert!(io.mutex(b"MSMI", None).is_err());
    }
}
