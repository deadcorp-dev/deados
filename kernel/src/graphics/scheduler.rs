//! Serial software engine. Contexts own FIFO rings. A fence wait parks
//! only its ring, and submission, periodic service or teardown progresses
//! the engine without polling a completion word.
use super::{
    device::{Error, Graphics, Handle, Object, Owner, Result},
    memory::{Access, Pool},
    render::{Blit, RasterOp},
    surface::{Layout, Rect, Surface},
};

const CONTEXTS: usize = deados_abi::graphics::CONTEXT_SLOTS;
const DEPTH: usize = 8;
const PRESENT_DEPTH: usize = 2;

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Fill {
        dst: Handle,
        area: Rect,
        color: u32,
    },
    Blit {
        src: Handle,
        dst: Handle,
        blit: Blit,
    },
    Present {
        src: Handle,
        window: u32,
        blit: Blit,
    },
    Wait {
        fence: Handle,
        value: u64,
    },
    Signal {
        fence: Handle,
        value: u64,
    },
}

impl Command {
    fn references(self, id: Handle) -> bool {
        match self {
            Self::Fill { dst, .. } => dst == id,
            Self::Blit { src, dst, .. } => src == id || dst == id,
            Self::Present { src, .. } => src == id,
            Self::Wait { fence, .. } | Self::Signal { fence, .. } => fence == id,
        }
    }
}

/// A presentation destination is resolved again at execution. It may have
/// resized or disappeared since submission. No window loan enters a queue.
pub trait Presenter {
    fn present(
        &mut self,
        owner: Owner,
        window: u32,
        bytes: &[u8],
        layout: Layout,
        blit: Blit,
    ) -> Result<()>;
}

#[derive(Clone, Copy)]
struct Packet {
    command: Command,
    pins: [Option<usize>; 2],
    sequence: u64,
}

struct Context {
    owner: Owner,
    ring: [Option<Packet>; DEPTH],
    first: usize,
    len: usize,
    presents: usize,
    submitted: u64,
    completed: u64,
    blocked: Option<u64>,
    fault: Option<Error>,
}

impl Context {
    fn pop(&mut self) -> Option<Packet> {
        let p = self.ring[self.first].take()?;
        self.first = (self.first + 1) % DEPTH;
        self.len -= 1;
        self.blocked = None;
        if matches!(p.command, Command::Present { .. }) {
            self.presents -= 1;
        }
        Some(p)
    }
}

pub(super) struct Scheduler {
    slots: [Option<Context>; CONTEXTS],
    cursor: usize,
    queued: usize,
}

impl Scheduler {
    pub fn new() -> Self {
        Self {
            slots: [const { None }; CONTEXTS],
            cursor: 0,
            queued: 0,
        }
    }
    pub fn references(&self, id: Handle) -> bool {
        self.slots
            .iter()
            .flatten()
            .any(|q| q.ring.iter().flatten().any(|p| p.command.references(id)))
    }
    fn queue(&mut self, i: usize) -> &mut Context {
        self.slots[i].as_mut().expect("live context")
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> Graphics<B> {
    pub fn create_context(&mut self, owner: Owner, device: Handle) -> Result<Handle> {
        self.handles.device(owner, device)?;
        if self
            .scheduler
            .slots
            .iter()
            .flatten()
            .filter(|q| q.owner == owner)
            .count()
            >= CONTEXTS / 2
        {
            return Err(Error::NoMemory);
        }
        let index = self
            .scheduler
            .slots
            .iter()
            .position(Option::is_none)
            .ok_or(Error::NoMemory)?;
        let id = self.handles.insert(owner, device, Object::Context(index))?;
        self.scheduler.slots[index] = Some(Context {
            owner,
            ring: [None; DEPTH],
            first: 0,
            len: 0,
            presents: 0,
            submitted: 0,
            completed: 0,
            blocked: None,
            fault: None,
        });
        Ok(id)
    }

    fn context(&self, owner: Owner, id: Handle) -> Result<(usize, Handle)> {
        let entry = self.handles.get(owner, id)?;
        match entry.object {
            Object::Context(i) => Ok((i, entry.device)),
            _ => Err(Error::InvalidHandle),
        }
    }

    pub fn context_index(&self, owner: Owner, context: Handle) -> Result<usize> {
        Ok(self.context(owner, context)?.0)
    }

    pub fn queue_length(&self, owner: Owner, context: Handle) -> Result<usize> {
        let i = self.context_index(owner, context)?;
        Ok(self.scheduler.slots[i].as_ref().unwrap().len)
    }

    pub fn context_device(&self, owner: Owner, context: Handle) -> Result<Handle> {
        Ok(self.context(owner, context)?.1)
    }

    pub fn destroy_context(&mut self, owner: Owner, context: Handle) -> Result<()> {
        let (i, _) = self.context(owner, context)?;
        self.cancel(i);
        self.scheduler.slots[i] = None;
        self.handles.remove(context);
        Ok(())
    }

    pub fn create_fence(&mut self, owner: Owner, device: Handle, initial: u64) -> Result<Handle> {
        self.handles.device(owner, device)?;
        self.handles.insert(owner, device, Object::Fence(initial))
    }

    pub fn fence(&self, owner: Owner, id: Handle) -> Result<u64> {
        match self.handles.get(owner, id)?.object {
            Object::Fence(n) => Ok(n),
            _ => Err(Error::InvalidHandle),
        }
    }

    pub fn destroy_fence(&mut self, owner: Owner, id: Handle) -> Result<()> {
        self.fence(owner, id)?;
        if self.scheduler.references(id) {
            return Err(Error::Busy);
        }
        self.handles.remove(id);
        Ok(())
    }

    pub fn submit(&mut self, owner: Owner, context: Handle, command: Command) -> Result<u64> {
        let (i, device) = self.context(owner, context)?;
        let q = self.scheduler.queue(i);
        if let Some(error) = q.fault {
            return Err(error);
        }
        let present = matches!(command, Command::Present { .. });
        if q.len == DEPTH || (present && q.presents == PRESENT_DEPTH) {
            return Err(Error::Busy);
        }
        let sequence = q.submitted.checked_add(1).ok_or(Error::Lost)?;
        let pins = match command {
            Command::Fill { dst, area, .. } => {
                if area.left >= area.right || area.top >= area.bottom {
                    return Err(Error::InvalidParameter);
                }
                [
                    Some(self.available(owner, device, dst, Access::ReadWrite)?),
                    None,
                ]
            }
            Command::Blit { src, dst, blit } => {
                let s = self.available(owner, device, src, Access::Read)?;
                let d = self.available(owner, device, dst, Access::ReadWrite)?;
                blit.validate(self.memory.get(s).layout, self.memory.get(d).layout)
                    .map_err(|_| Error::InvalidParameter)?;
                [Some(s), Some(d)]
            }
            Command::Present { src, window, blit } => {
                let s = self.available(owner, device, src, Access::Read)?;
                let layout = self.memory.get(s).layout;
                if window == 0 || blit.op != RasterOp::Copy {
                    return Err(Error::InvalidParameter);
                }
                blit.validate(layout, layout)
                    .map_err(|_| Error::InvalidParameter)?;
                [Some(s), None]
            }
            Command::Wait { fence, .. } | Command::Signal { fence, .. } => {
                if self.handles.get(owner, fence)?.device != device {
                    return Err(Error::InvalidHandle);
                }
                self.fence(owner, fence)?;
                [None, None]
            }
        };
        // Nothing may fail after taking the first pin.
        for index in pins.into_iter().flatten() {
            self.memory.get_mut(index).pins += 1;
        }
        let q = self.scheduler.queue(i);
        q.ring[(q.first + q.len) % DEPTH] = Some(Packet {
            command,
            pins,
            sequence,
        });
        q.submitted = sequence;
        q.len += 1;
        q.presents += usize::from(present);
        self.scheduler.queued += 1;
        Ok(sequence)
    }

    pub fn completed(&self, owner: Owner, context: Handle, sequence: u64) -> Result<bool> {
        let (i, _) = self.context(owner, context)?;
        let q = self.scheduler.slots[i].as_ref().unwrap();
        if sequence > q.submitted {
            return Err(Error::InvalidParameter);
        }
        if sequence <= q.completed {
            return Ok(true);
        }
        if let Some(error) = q.fault {
            return Err(error);
        }
        Ok(false)
    }

    pub fn pending(&self) -> usize {
        self.scheduler.queued
    }

    fn retire(&mut self, packet: Packet) {
        for index in packet.pins.into_iter().flatten() {
            self.memory.get_mut(index).pins -= 1;
        }
        self.scheduler.queued -= 1;
    }

    fn cancel(&mut self, i: usize) {
        while let Some(p) = self.scheduler.queue(i).pop() {
            self.retire(p);
        }
    }

    /// Stop at one full pass with no runnable packets. A finite budget
    /// preserves responsiveness when clients keep filling multiple rings.
    pub fn service(
        &mut self,
        ram: &mut impl Pool<B>,
        target: &mut impl Presenter,
        now_ms: u64,
        budget: usize,
    ) -> usize {
        let mut ran = 0;
        let mut skipped = 0;
        while self.pending() > 0 && ran < budget && skipped < CONTEXTS {
            let i = self.scheduler.cursor;
            self.scheduler.cursor = (i + 1) % CONTEXTS;
            skipped += 1;
            let Some(q) = &self.scheduler.slots[i] else {
                continue;
            };
            let Some(packet) = q.ring[q.first] else {
                continue;
            };
            let owner = q.owner;
            let mut stalled = false;
            if let Command::Wait { fence, value } = packet.command {
                if self.fence(owner, fence).expect("retained fence") < value {
                    let start = *self.scheduler.queue(i).blocked.get_or_insert(now_ms);
                    if now_ms.saturating_sub(start) < self.memory.limits.stall_ms {
                        continue;
                    }
                    stalled = true;
                }
            }
            let result = if stalled {
                Err(Error::Timeout)
            } else {
                self.execute(ram, target, owner, packet)
            };
            self.scheduler.queue(i).pop();
            self.retire(packet);
            match result {
                Ok(()) => self.scheduler.queue(i).completed = packet.sequence,
                Err(error) => {
                    self.scheduler.queue(i).fault = Some(error);
                    self.cancel(i);
                }
            }
            skipped = 0;
            ran += 1;
        }
        ran
    }

    fn execute(
        &mut self,
        ram: &mut impl Pool<B>,
        target: &mut impl Presenter,
        owner: Owner,
        packet: Packet,
    ) -> Result<()> {
        let [first, second] = packet.pins;
        match packet.command {
            Command::Wait { .. } => (),
            Command::Signal { fence, value } => {
                let n = self.handles.fence_mut(owner, fence)?;
                *n = value;
            }
            Command::Fill { area, color, .. } => {
                let a = self.memory.get_mut(first.unwrap());
                Surface::bind(a.backing.as_mut(), a.layout)
                    .map_err(|_| Error::Lost)?
                    .fill(area, color);
                a.damage(area);
            }
            Command::Present { window, blit, .. } => {
                let a = self.memory.get_mut(first.unwrap());
                target.present(owner, window, a.backing.as_ref(), a.layout, blit)?;
                if blit.source == super::memory::full(a.layout) {
                    a.dirty = None;
                }
            }
            Command::Blit { blit, .. } => {
                let (s, d) = (first.unwrap(), second.unwrap());
                if s == d {
                    let layout = self.memory.get(d).layout;
                    let mut temp = if blit.scaled() {
                        let source = blit.source;
                        let w = source.right.abs_diff(source.left);
                        let h = source.bottom.abs_diff(source.top);
                        let packed = Layout::new(w, h, w as usize * 4, layout.format())
                            .map_err(|_| Error::Lost)?;
                        Some(self.memory.reserve(ram, owner, packed)?)
                    } else {
                        None
                    };
                    let a = self.memory.get_mut(d);
                    let result = Surface::bind(a.backing.as_mut(), layout).and_then(|mut dst| {
                        dst.blit_within(blit, temp.as_mut().map_or(&mut [][..], AsMut::as_mut))
                    });
                    if let Some(block) = temp {
                        ram.release(block)
                    }
                    result.map_err(|_| Error::Lost)?;
                } else {
                    let [src, dst] = self
                        .memory
                        .slots
                        .get_disjoint_mut([s, d])
                        .map_err(|_| Error::Lost)?;
                    let (src, dst) = (src.as_ref().unwrap(), dst.as_mut().unwrap());
                    Surface::bind(dst.backing.as_mut(), dst.layout)
                        .and_then(|mut out| out.blit(src.backing.as_ref(), src.layout, blit))
                        .map_err(|_| Error::Lost)?;
                }
                self.memory.get_mut(d).damage(blit.target);
            }
        }
        Ok(())
    }
}
