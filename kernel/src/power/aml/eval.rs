use super::*;
pub(super) mod ec;
pub(super) mod smi;
pub(super) mod thermal;

// Hardware owners supply snapshots, never raw pointers or ports.
// Hardware writes and notifications stay in private models.
trait Bindings {
    fn local_name(&self, path: &[u8], _absolute: bool) -> Option<Name> {
        path.try_into().ok()
    }
    fn read(&mut self, path: &[u8]) -> Result<u64> {
        Err(unbound(path))
    }
    fn write(&mut self, path: &[u8], _: u64) -> Result<()> {
        Err(unbound(path))
    }
    fn arity(&self, _: &[u8]) -> Option<usize> {
        None
    }
    fn call(&mut self, path: &[u8], _: &[u64]) -> Result<Option<u64>> {
        Err(unbound(path))
    }
    fn notify(&mut self, path: &[u8], _: u64) -> Result<()> {
        Err(unbound(path))
    }
    fn stall(&mut self, _: u8) -> Result<()> {
        Err(Error::Unsupported(0x21))
    }
    fn mutex(&mut self, path: &[u8], _: Option<u16>) -> Result<()> {
        Err(unbound(path))
    }
}
impl Bindings for () {}
fn unbound(path: &[u8]) -> Error {
    Error::Unbound(path.last_chunk::<4>().copied().unwrap_or_default())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    Int(u64),
    Pair([u64; 2]),
    Void,
}
impl Value {
    fn number(self) -> Result<u64> {
        if let Self::Int(v) = self {
            Ok(v)
        } else {
            Err(Error::Type)
        }
    }
}
struct Frame([Option<u64>; 15]);
struct Engine<'s, 'a, B> {
    ns: &'s Namespace<'a>,
    vars: &'s mut State,
    io: &'s mut B,
    fuel: usize,
}
impl<B: Bindings> Engine<'_, '_, B> {
    fn step(&mut self, depth: usize) -> Result<()> {
        if depth > 24 || self.fuel == 0 {
            return Err(Error::Limit);
        }
        self.fuel -= 1;
        Ok(())
    }
    fn method(&mut self, index: usize, args: &[u64], depth: usize) -> Result<Value> {
        self.step(depth)?;
        let Object::Method(flags, code) = self.ns.entries[index].object else {
            return Err(Error::Type);
        };
        if flags & 7 != args.len() as u8 {
            return Err(Error::Arity);
        }
        // Single interpreter owner. Nonzero serialization levels would
        // require AML mutex ordering that this profile does not implement.
        if flags & 0xf0 != 0 {
            return Err(Error::Unsupported(0x14));
        }
        let mut frame = Frame([None; 15]);
        for (i, &v) in args.iter().enumerate() {
            frame.0[8 + i] = Some(v);
        }
        Ok(self
            .run(Cursor(code), &mut frame, depth + 1)?
            .unwrap_or(Value::Void))
    }
    fn run(&mut self, mut c: Cursor<'_>, frame: &mut Frame, depth: usize) -> Result<Option<Value>> {
        self.step(depth)?;
        while !c.0.is_empty() {
            self.step(depth)?;
            match c.peek()? {
                0xa0 => {
                    c.byte()?;
                    let mut yes = c.package()?;
                    let predicate = self.num(&mut yes, frame, depth + 1)? != 0;
                    let no = if c.consume(0xa1) {
                        c.package()?
                    } else {
                        Cursor(&[])
                    };
                    if let Some(value) =
                        self.run(if predicate { yes } else { no }, frame, depth + 1)?
                    {
                        return Ok(Some(value));
                    }
                }
                0xa2 => {
                    c.byte()?;
                    let body = c.package()?.0;
                    loop {
                        // Re-read the predicate each time, charging the
                        // same fuel budget even for an empty loop body.
                        let mut iteration = Cursor(body);
                        if self.num(&mut iteration, frame, depth + 1)? == 0 {
                            break;
                        }
                        if let Some(value) = self.run(iteration, frame, depth + 1)? {
                            return Ok(Some(value));
                        }
                    }
                }
                0xa3 => {
                    c.byte()?;
                }
                0xa4 => {
                    c.byte()?;
                    let result = self.eval(&mut c, frame, depth + 1)?;
                    if result == Value::Void {
                        return Err(Error::Type);
                    }
                    return Ok(Some(result));
                }
                0x86 => {
                    c.byte()?;
                    let name = c.path()?;
                    let code = self.num(&mut c, frame, depth + 1)?;
                    self.io.notify(name, code)?;
                }
                0x5b => {
                    c.byte()?;
                    match c.byte()? {
                        0x21 => {
                            // ACPI Stall is a short, non-yielding delay.
                            let us = self.num(&mut c, frame, depth + 1)?;
                            if us > 100 {
                                return Err(Error::Limit);
                            }
                            self.io.stall(us as u8)?;
                        }
                        0x23 => {
                            let path = c.path()?;
                            let timeout = u16::from_le_bytes(c.take(2)?.try_into().unwrap());
                            self.io.mutex(path, Some(timeout))?;
                        }
                        0x27 => self.io.mutex(c.path()?, None)?,
                        op => return Err(Error::Unsupported(op)),
                    }
                }
                0x70
                | 0x72
                | 0x74..=0x75
                | 0x77..=0x7f
                | 0x90..=0x95
                | b'A'..=b'Z'
                | b'_'
                | b'\\'
                | b'.'
                | b'/' => {
                    self.eval(&mut c, frame, depth + 1)?;
                }
                op => return Err(Error::Unsupported(op)),
            }
        }
        Ok(None)
    }
    // Only immediate Index uses are accepted. No reference can escape
    // to another method, survive a rollback or alias a hardware field.
    fn element(&mut self, c: &mut Cursor<'_>, frame: &mut Frame, depth: usize) -> Result<usize> {
        self.step(depth)?;
        if !c.consume(0x88) {
            return Err(Error::Type);
        }
        let name = c.path()?;
        let i = self.ns.find(name).ok_or_else(|| unbound(name))?;
        let Object::Package { first, count } = self.ns.entries[i].object else {
            return Err(Error::Type);
        };
        let index = self.num(c, frame, depth + 1)?;
        if index >= count as u64 || !c.consume(0) {
            return Err(Error::Encoding);
        }
        Ok(first + index as usize)
    }

    fn target(
        &mut self,
        c: &mut Cursor<'_>,
        frame: &mut Frame,
        value: u64,
        nullable: bool,
    ) -> Result<()> {
        match c.peek()? {
            0 if nullable => {
                c.byte()?;
            }
            0x60..=0x6e => frame.0[(c.byte()? - 0x60) as usize] = Some(value),
            _ => {
                let name = c.path()?;
                if let Some(i) = self.ns.find(name) {
                    if !matches!(self.ns.entries[i].object, Object::Integer) {
                        return Err(Error::Type);
                    }
                    self.vars.0[i] = value;
                } else {
                    self.io.write(name, value)?
                }
            }
        }
        Ok(())
    }
    fn num(&mut self, c: &mut Cursor<'_>, frame: &mut Frame, depth: usize) -> Result<u64> {
        self.eval(c, frame, depth)?.number()
    }
    fn eval(&mut self, c: &mut Cursor<'_>, frame: &mut Frame, depth: usize) -> Result<Value> {
        self.step(depth)?;
        let mask = self.ns.mask;
        let op = c.peek()?;
        let n = match op {
            0 | 1 | 0xff | 0x0a..=0x0c | 0x0e => c.integer(mask)?,
            0x12 => {
                c.byte()?;
                return Ok(Value::Pair(c.pair(mask, false)?));
            }
            0x60..=0x6e => frame.0[(c.byte()? - 0x60) as usize].ok_or(Error::Type)?,
            0x70 => {
                c.byte()?;
                let v = self.num(c, frame, depth + 1)?;
                if c.peek()? == 0x88 {
                    let slot = self.element(c, frame, depth + 1)?;
                    self.vars.0[slot] = v;
                    self.vars.1 |= 1u64 << slot;
                } else {
                    self.target(c, frame, v, false)?;
                }
                v
            }
            0x83 => {
                c.byte()?;
                let slot = self.element(c, frame, depth + 1)?;
                if self.vars.1 & (1u64 << slot) == 0 {
                    return Err(Error::Type);
                }
                self.vars.0[slot]
            }
            0x75 => {
                c.byte()?;
                let local @ 0x60..=0x67 = c.byte()? else {
                    return Err(Error::Type);
                };
                let slot = &mut frame.0[(local - 0x60) as usize];
                let v = slot.ok_or(Error::Type)?.wrapping_add(1) & mask;
                *slot = Some(v);
                v
            }
            0x78 => {
                c.byte()?;
                let dividend = self.num(c, frame, depth + 1)?;
                let divisor = self.num(c, frame, depth + 1)?;
                if divisor == 0 {
                    return Err(Error::Encoding);
                }
                self.target(c, frame, dividend % divisor, true)?;
                self.target(c, frame, dividend / divisor, true)?;
                dividend / divisor
            }
            0x72 | 0x74 | 0x77 | 0x79..=0x7f => {
                c.byte()?;
                let a = self.num(c, frame, depth + 1)?;
                let b = self.num(c, frame, depth + 1)?;
                let v = match op {
                    0x72 => a.wrapping_add(b),
                    0x74 => a.wrapping_sub(b),
                    0x77 => a.wrapping_mul(b),
                    0x79 | 0x7a if b >= 64 => 0,
                    0x79 => a << b,
                    0x7a => a >> b,
                    0x7b => a & b,
                    0x7c => !(a & b),
                    0x7d => a | b,
                    0x7e => !(a | b),
                    _ => a ^ b,
                } & mask;
                self.target(c, frame, v, true)?;
                v
            }
            0x90..=0x95 => {
                c.byte()?;
                let a = self.num(c, frame, depth + 1)?;
                let yes = if op == 0x92 {
                    a == 0
                } else {
                    let b = self.num(c, frame, depth + 1)?;
                    match op {
                        0x90 => a != 0 && b != 0,
                        0x91 => a != 0 || b != 0,
                        0x93 => a == b,
                        0x94 => a > b,
                        _ => a < b,
                    }
                };
                if yes { mask } else { 0 }
            }
            b'A'..=b'Z' | b'_' | b'\\' | b'.' | b'/' => {
                let path = c.path()?;
                let index = self
                    .io
                    .local_name(path, op == b'\\')
                    .and_then(|name| self.ns.find(&name));
                let arity = if let Some(i) = index {
                    match self.ns.entries[i].object {
                        Object::Method(flags, _) => usize::from(flags & 7),
                        Object::Integer => return Ok(Value::Int(self.vars.0[i])),
                        _ => return Err(Error::Type),
                    }
                } else if let Some(n) = self.io.arity(path) {
                    n
                } else {
                    return Ok(Value::Int(self.io.read(path)? & mask));
                };
                let mut args = [0; 7];
                let args = args.get_mut(..arity).ok_or(Error::Arity)?;
                for arg in args.iter_mut() {
                    *arg = self.num(c, frame, depth + 1)?;
                }
                if let Some(i) = index {
                    return self.method(i, args, depth + 1);
                }
                return Ok(self
                    .io
                    .call(path, args)?
                    .map_or(Value::Void, |v| Value::Int(v & mask)));
            }
            _ => return Err(Error::Unsupported(op)),
        };
        Ok(Value::Int(n))
    }
}

// Only privately declared, level-zero SSDT mutexes are available here.
// The BSP is the sole executor. Reject nesting and unbalanced ownership.
struct Hook<'s, 'a, F> {
    ns: &'s Namespace<'a>,
    held: Option<usize>,
    remaining_us: u16,
    delay: F,
}
impl<F: FnMut(u8)> Bindings for Hook<'_, '_, F> {
    fn stall(&mut self, us: u8) -> Result<()> {
        self.remaining_us = self
            .remaining_us
            .checked_sub(u16::from(us))
            .ok_or(Error::Limit)?;
        (self.delay)(us);
        Ok(())
    }
    fn mutex(&mut self, path: &[u8], timeout: Option<u16>) -> Result<()> {
        let i = self.ns.find(path).ok_or_else(|| unbound(path))?;
        if !matches!(self.ns.entries[i].object, Object::LocalMutex) {
            return Err(Error::Type);
        }
        match (self.held, timeout) {
            (None, Some(0xffff)) => self.held = Some(i),
            (Some(owner), None) if owner == i => self.held = None,
            _ => return Err(Error::Type),
        }
        Ok(())
    }
}

impl Namespace<'_> {
    fn hook(&self, vars: &mut State, name: Name, io: &mut impl Bindings) -> Result<()> {
        let Some(i) = self.find(&name) else {
            return Ok(());
        };
        let result = Engine {
            ns: self,
            vars,
            io,
            fuel: 4096,
        }
        .method(i, &[3], 0)?;
        match (&name, result) {
            (b"_PTS", Value::Void) | (b"_WAK", Value::Pair([0, 0 | 3])) => Ok(()),
            (b"_WAK", Value::Pair(_)) => Err(Error::SleepStatus),
            _ => Err(Error::Type),
        }
    }

    fn timed_hook(&self, vars: &mut State, name: Name, delay: impl FnMut(u8)) -> Result<()> {
        let mut io = Hook {
            ns: self,
            held: None,
            remaining_us: 1000,
            delay,
        };
        self.hook(vars, name, &mut io)?;
        if io.held.is_some() {
            return Err(Error::Type);
        }
        Ok(())
    }

    /// Probe both paths in a private copy. With no region bindings, clock,
    /// or asynchronous input, the same state gives the same wake behavior.
    pub fn check_s3(&self) -> Result<()> {
        for name in [b"_TTS", b"_SST", b"_GTS", b"_BFS"] {
            if self.find(name).is_some() {
                return Err(unbound(name));
            }
        }
        let mut probe = self.state;
        self.timed_hook(&mut probe, *b"_PTS", |_| {})?;
        self.timed_hook(&mut probe, *b"_WAK", |_| {})
    }

    /// Commit method stores only after a real firmware return. Recheck
    /// before every transition because named integers persist across cycles.
    pub fn suspend(
        &mut self,
        enter: impl FnOnce() -> bool,
        mut delay: impl FnMut(u8),
    ) -> Result<bool> {
        self.check_s3()?;
        let mut next = self.state;
        self.timed_hook(&mut next, *b"_PTS", &mut delay)?;
        if !enter() {
            return Ok(false);
        }
        self.timed_hook(&mut next, *b"_WAK", delay)?;
        self.state = next;
        Ok(true)
    }
}

pub(super) fn lid(body: &[u8], sample: bool) -> Result<bool> {
    struct Input(Option<bool>);
    impl Bindings for Input {
        fn read(&mut self, path: &[u8]) -> Result<u64> {
            if path != b"_SB_PCI0LPCBEC0_CLID" {
                return Err(unbound(path));
            }
            self.0.take().map(u64::from).ok_or(Error::Type)
        }
    }
    let mut ns = Namespace::empty(2);
    let i = ns.insert(b"_LID", Object::Method(0, body))?;
    let mut state = ns.state;
    let mut io = Input(Some(sample));
    let value = Engine {
        ns: &ns,
        vars: &mut state,
        io: &mut io,
        fuel: 64,
    }
    .method(i, &[], 0)?
    .number()?;
    if io.0.is_some() || value > 1 {
        return Err(Error::Type);
    }
    Ok(value == 1)
}

#[cfg(test)]
mod tests;
