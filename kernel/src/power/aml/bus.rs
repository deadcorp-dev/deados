//! Direct declarations only. Keep the system bus, PCI0 and reopened
//! root scopes separate. Never search arbitrary bytes for a method name.
use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Services<'a> {
    pub ssmi: Option<&'a [u8]>,
    pub pci: Option<&'a [u8]>,
    pub mutex: Option<u8>,
}

pub(super) enum Declaration<'a> {
    Device(&'a [u8], Cursor<'a>),
    Scope(&'a [u8], Cursor<'a>),
    Method(&'a [u8], bool, u8, &'a [u8]),
    Mutex(&'a [u8], u8),
    Region(&'a [u8], u8, Option<u64>, u64),
    Field(&'a [u8]),
}

pub(super) fn visit<'a>(
    mut c: Cursor<'a>,
    mut accept: impl FnMut(Declaration<'a>) -> Result<()>,
) -> Result<()> {
    use Declaration::*;
    while !c.0.is_empty() {
        let term = match c.byte()? {
            0x06 => {
                c.path()?;
                c.path()?;
                continue;
            }
            0x08 => {
                c.path()?;
                match c.peek()? {
                    0x11..=0x13 => {
                        c.byte()?;
                        c.package()?;
                    }
                    0x0d => {
                        let len = c.0.iter().position(|b| *b == 0).ok_or(Error::Truncated)?;
                        c.take(len + 1)?;
                    }
                    _ => {
                        c.integer(u64::MAX)?;
                    }
                }
                continue;
            }
            0x10 => {
                let mut body = c.package()?;
                Scope(body.path()?, body)
            }
            0x14 => {
                let mut body = c.package()?;
                let absolute = body.peek()? == b'\\';
                Method(body.path()?, absolute, body.byte()?, body.0)
            }
            0x5b => match c.byte()? {
                0x01 => Mutex(c.path()?, c.byte()?),
                0x80 => {
                    let name = c.path()?;
                    let space = c.byte()?;
                    // The unrelated THMR region uses a named base. Its
                    // address is never evaluated or eligible for access.
                    let base = if name == b"THMR" && c.0.starts_with(b"TBRB") {
                        c.path()?;
                        None
                    } else {
                        Some(c.integer(u64::MAX)?)
                    };
                    Region(name, space, base, c.integer(u64::MAX)?)
                }
                0x81 => Field(c.package()?.0),
                0x82 => {
                    let mut body = c.package()?;
                    Device(body.path()?, body)
                }
                0x83..=0x87 => {
                    c.package()?;
                    continue;
                }
                op => return Err(Error::Unsupported(op)),
            },
            0xa3 => continue,
            op => return Err(Error::Unsupported(op)),
        };
        accept(term)?;
    }
    Ok(())
}

pub(super) fn once<T>(field: &mut Option<T>, value: T) -> Result<()> {
    if field.replace(value).is_some() {
        return Err(Error::Duplicate);
    }
    Ok(())
}

impl<'a> Namespace<'a> {
    pub(super) fn system_bus(&mut self, scope: Cursor<'a>) {
        use Declaration::*;
        let result = visit(scope, |decl| {
            match decl {
                Device(b"LID_", body) => {
                    self.lid = self.lid.and_then(|mut slot| {
                        once(&mut slot, Lid::decode(body)?)?;
                        Ok(slot)
                    });
                }
                other => {
                    self.services = self.services.and_then(|mut bindings| {
                        match other {
                            Device(b"PCI0", body) => once(&mut bindings.pci, body.0)?,
                            Method(b"SSMI", false, 5, body) => once(&mut bindings.ssmi, body)?,
                            Method(b"SSMI", ..) => return Err(Error::Arity),
                            Mutex(b"MSMI", level) => once(&mut bindings.mutex, level)?,
                            _ => (),
                        }
                        Ok(bindings)
                    });
                }
            }
            Ok(())
        });
        if let Err(error) = result {
            self.lid = Err(error);
            self.services = Err(error);
        }
    }
}
