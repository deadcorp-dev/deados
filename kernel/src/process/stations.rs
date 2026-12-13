//! Session-scoped noninteractive station and desktop names. An open desktop
//! retains its parent, and every grant belongs to one process slot. The BSP
//! serializes lookup, access checks, switching and last-reference removal.
use super::*;
use abi::{DEFAULT_DESKTOP, INTERACTIVE_STATION, UserObjectInfo};
use deados_kernel::security::check_access;

const DENIED: u32 = 5;
const BAD: u32 = 6;
const FULL: u32 = 8;
const INVALID: u32 = 87;
const STATION: GenericMapping = GenericMapping {
    read: 0x20103,
    write: 0x2000c,
    execute: 0x20060,
    all: 0xf016f,
};
const DESKTOP: GenericMapping = GenericMapping {
    read: 0x20041,
    write: 0x200be,
    execute: 0x20100,
    all: 0xf01ff,
};

struct Object {
    parent: Option<usize>,
    owner: Sid,
    name: [u16; 128],
    dacl: [u8; 512],
    label: Option<[u32; 2]>,
}
#[derive(Clone, Copy)]
pub(super) struct Open {
    owner: usize,
    object: usize,
    handle: u32,
    access: u32,
}
pub(super) struct Namespace {
    objects: [Option<Object>; 16],
    handles: [Option<Open>; 64],
    current: [u32; SLOTS],
    bound: [u32; SLOTS],
    pending: [Option<[u16; 256]>; SLOTS],
    next: u32,
}
pub(super) unsafe fn boot() -> &'static mut Namespace {
    static mut TABLE: Namespace = Namespace {
        objects: [const { None }; 16],
        handles: [None; 64],
        current: [INTERACTIVE_STATION; SLOTS],
        bound: [DEFAULT_DESKTOP; SLOTS],
        pending: [None; SLOTS],
        next: DEFAULT_DESKTOP + 1,
    };
    // SAFETY: single desktop boot on the BSP.
    unsafe { &mut *(&raw mut TABLE) }
}

fn acl(bytes: &[u8; 512]) -> Result<Option<&[u8]>, u32> {
    let n = u16::from_le_bytes([bytes[2], bytes[3]]) as usize;
    if bytes == &[0; 512] {
        return Ok(None);
    }
    if n < 8 || n > bytes.len() || n % 4 != 0 {
        return Err(1336);
    }
    Ok(Some(&bytes[..n]))
}

fn automatic_name(id: u64, name: &mut [u16; 128]) {
    let mut at = 0;
    for c in b"Service-0x" {
        name[at] = *c as u16;
        at += 1;
    }
    for part in [(id >> 32) as u32, id as u32] {
        let start = at;
        for shift in (0..8).rev() {
            let n = (part >> (shift * 4)) & 15;
            if n != 0 || shift == 0 || at != start {
                name[at] = u16::from(b"0123456789abcdef"[n as usize]);
                at += 1;
            }
        }
        name[at] = 45;
        at += 1;
    }
    name[at - 1] = 36;
}

impl Namespace {
    fn lookup(&self, slot: usize, h: u32) -> Result<Open, u32> {
        self.handles
            .iter()
            .flatten()
            .find(|g| g.owner == slot && g.handle == h)
            .copied()
            .ok_or(BAD)
    }
    fn collect(&mut self) {
        for desktop in [true, false] {
            for i in 0..self.objects.len() {
                if self.objects[i]
                    .as_ref()
                    .is_some_and(|o| o.parent.is_some() == desktop)
                    && !self.handles.iter().flatten().any(|g| g.object == i)
                    && !self.objects.iter().flatten().any(|o| o.parent == Some(i))
                {
                    self.objects[i] = None;
                }
            }
        }
    }
    pub(super) fn exit(&mut self, slot: usize) {
        self.current[slot] = INTERACTIVE_STATION;
        self.bound[slot] = DEFAULT_DESKTOP;
        self.pending[slot] = None;
        for h in &mut self.handles {
            if h.is_some_and(|g| g.owner == slot) {
                *h = None;
            }
        }
        self.collect();
    }
    // A named startup desktop is resolved at the first USER/GDI
    // connection. Until both grants succeed the process is isolated.
    pub(super) fn set_startup(&mut self, slot: usize, desktop: &[u16]) {
        let mut name = [0; 256];
        name[..desktop.len()].copy_from_slice(desktop);
        self.pending[slot] = Some(name);
    }
    /// Preflight both handles before publishing either.
    pub(super) fn prepare_binding(
        &self,
        owner: usize,
        name: &[u16],
        token: &Token,
    ) -> Result<[Open; 2], u32> {
        let Some(separator) = name.iter().position(|v| *v == 92) else {
            return Err(50);
        };
        let station = &name[..separator];
        let desktop = &name[separator + 1..];
        if station.is_empty() || desktop.is_empty() || name.iter().any(|c| *c == 0 || *c > 127) {
            return Err(87);
        }
        if self.handles.iter().filter(|h| h.is_none()).count() < 2 || self.next >= 0x5ffffffe {
            return Err(FULL);
        }
        let resolve = |part: &[u16],
                       parent: Option<usize>,
                       handle: u32,
                       map: GenericMapping|
         -> Result<Open, u32> {
            let (index, obj) = self
                .objects
                .iter()
                .enumerate()
                .find_map(|(i, obj)| {
                    let obj = obj.as_ref()?;
                    (obj.parent == parent
                        && obj.name.iter().position(|c| *c == 0) == Some(part.len())
                        && obj
                            .name
                            .iter()
                            .zip(part)
                            .all(|(&x, &y)| (x as u8).eq_ignore_ascii_case(&(y as u8))))
                    .then_some((i, obj))
                })
                .ok_or(2u32)?;
            let threshold = match obj.label {
                None => 0x2000,
                Some([0, _]) => 0,
                Some([_, n]) => n,
            };
            let desc = Descriptor {
                owner: obj.owner,
                dacl: acl(&obj.dacl)?,
            };
            let access = deados_kernel::security::check_labeled_access(
                token, desc, 0x02000000, map, map.all, threshold,
            )
            .map_err(|_| DENIED)?
            .mask();
            Ok(Open {
                owner,
                object: index,
                handle,
                access,
            })
        };
        let first = resolve(station, None, self.next, STATION)?;
        let second = resolve(desktop, Some(first.object), self.next + 1, DESKTOP)?;
        Ok([first, second])
    }
    pub(super) fn bind(&mut self, handles: [Open; 2]) {
        let slot = handles[0].owner;
        self.current[slot] = handles[0].handle;
        self.bound[slot] = handles[1].handle;
        for handle in handles {
            *self
                .handles
                .iter_mut()
                .find(|h| h.is_none())
                .expect("preflighted desktop") = Some(handle);
        }
        self.next += 2;
    }
    fn create(
        &mut self,
        slot: usize,
        token: &Token,
        desktop: bool,
        mut info: UserObjectInfo,
    ) -> Result<u32, u32> {
        let parent = if desktop {
            if self.current[slot] == INTERACTIVE_STATION {
                return Err(50);
            }
            let station = self.lookup(slot, self.current[slot])?;
            if station.access & 8 == 0 {
                return Err(DENIED);
            }
            if info.flags != 0 {
                return Err(50);
            }
            if info.dacl == [0; 512] {
                info.dacl = self.objects[station.object].as_ref().unwrap().dacl;
            }
            Some(station.object)
        } else {
            if info.flags & !1 != 0 {
                return Err(INVALID);
            }
            if info.name[0] == 0 {
                info.name.fill(0);
                automatic_name(token.authentication_id, &mut info.name);
            } else if token.user() != Sid::LOCAL_SYSTEM {
                return Err(DENIED);
            }
            None
        };
        let n = info.name.iter().position(|&x| x == 0).ok_or(INVALID)?;
        if n == 0 || info.name[..n].iter().any(|&x| x > 127 || x == 92) {
            return Err(123);
        }
        info.name[n..].fill(0);
        let same = |other: &[u16; 128]| {
            other
                .iter()
                .zip(info.name.iter())
                .all(|(&a, &b)| (a as u8).eq_ignore_ascii_case(&(b as u8)))
        };
        if !desktop && same(&interactive_name()) {
            return Err(50);
        }
        let map = if desktop { DESKTOP } else { STATION };
        let wanted = map.map(info.access);
        let valid = if desktop { DESKTOP.all } else { 0xf037f };
        if wanted & !(valid | 0x02000000) != 0 {
            return Err(DENIED);
        }
        let found = self.objects.iter().position(|v| {
            v.as_ref()
                .is_some_and(|o| o.parent == parent && same(&o.name))
        });
        let index = match found {
            Some(_) if info.flags == 1 => return Err(183),
            Some(i) => i,
            None => self.objects.iter().position(Option::is_none).ok_or(FULL)?,
        };
        let grant = if let Some(obj) = &self.objects[index] {
            let desc = Descriptor {
                owner: obj.owner,
                dacl: acl(&obj.dacl)?,
            };
            let threshold = match obj.label {
                None => 0x2000,
                Some([0, _]) => 0,
                Some([_, rid]) => rid,
            };
            deados_kernel::security::check_labeled_access(
                token, desc, wanted, map, valid, threshold,
            )
            .map_err(|_| DENIED)?
            .mask()
        } else {
            let desc = Descriptor {
                owner: token.user(),
                dacl: acl(&info.dacl)?,
            };
            check_access(token, desc, 0, map, map.all).map_err(|_| 1336u32)?;
            if wanted & 0x02000000 != 0 {
                map.all
            } else {
                wanted
            }
        };
        if desktop && grant & 2 == 0 {
            return Err(DENIED);
        }
        let p = self.handles.iter_mut().find(|v| v.is_none()).ok_or(FULL)?;
        let handle = self.next;
        self.next = self
            .next
            .checked_add(1)
            .filter(|n| *n < 0x60000000)
            .ok_or(FULL)?;
        if found.is_none() {
            self.objects[index] = Some(Object {
                parent,
                owner: token.user(),
                name: info.name,
                dacl: info.dacl,
                label: None,
            });
        }
        *p = Some(Open {
            owner: slot,
            handle,
            access: grant,
            object: index,
        });
        Ok(handle)
    }
}

fn interactive_name() -> [u16; 128] {
    let mut name = [0u16; 128];
    for (p, &c) in name.iter_mut().zip(b"WinSta0") {
        *p = u16::from(c);
    }
    name
}

impl World {
    pub(crate) fn private_desktop(&self, slot: usize) -> bool {
        self.stations.pending[slot].is_some() || self.stations.bound[slot] != DEFAULT_DESKTOP
    }
    pub(crate) fn interactive_station(&self, slot: usize) -> bool {
        self.stations.pending[slot].is_none() && self.stations.current[slot] == INTERACTIVE_STATION
    }
    pub(crate) fn connect_desktop(&mut self, slot: usize) -> Result<(), u32> {
        if let Some(name) = &self.stations.pending[slot] {
            let len = name.iter().position(|v| *v == 0).ok_or(87u32)?;
            let token = &self.effective_token(slot).clone();
            let handles = self.stations.prepare_binding(slot, &name[..len], token)?;
            self.stations.bind(handles);
            self.stations.pending[slot] = None;
        }
        Ok(())
    }
    pub(super) fn user_object(&mut self, slot: usize, op: u64, a: u64, b: u64) -> Result<u32, u32> {
        let h = u32::try_from(a).map_err(|_| BAD)?;
        self.connect_desktop(slot)?;
        if self.private_desktop(slot) && matches!(op, 26..=28) {
            return Err(DENIED);
        }
        if op == 27 && self.job_ui(slot) & 0x40 != 0 {
            return Err(DENIED);
        }
        match op {
            25 => Ok(self.stations.current[slot]),
            26 | 27 => {
                let info: UserObjectInfo = self.read(slot, b).map_err(|_| 998u32)?;
                let token = &self.effective_token(slot).clone();
                let result = self.stations.create(slot, token, op == 27, info);
                if crate::init::trace_loader() {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: user object pid={} op={op} access={:#x} flags={:#x} result={result:?}",
                        self.pids[slot],
                        info.access,
                        info.flags
                    );
                }
                result
            }
            28 => {
                if h != INTERACTIVE_STATION {
                    let g = self.stations.lookup(slot, h)?;
                    if self.stations.objects[g.object]
                        .as_ref()
                        .unwrap()
                        .parent
                        .is_some()
                    {
                        return Err(BAD);
                    }
                }
                self.stations.current[slot] = h;
                Ok(1)
            }
            29 | 30 => {
                if h == self.stations.current[slot]
                    || h == self.stations.bound[slot]
                    || h == DEFAULT_DESKTOP
                {
                    return Err(170);
                }
                let g = self.stations.lookup(slot, h)?;
                if self.stations.objects[g.object]
                    .as_ref()
                    .unwrap()
                    .parent
                    .is_some()
                    != (op == 30)
                {
                    return Err(BAD);
                }
                let p = self
                    .stations
                    .handles
                    .iter_mut()
                    .find(|v| v.is_some_and(|v| v.handle == h))
                    .unwrap();
                *p = None;
                self.stations.collect();
                Ok(1)
            }
            31 => {
                let g = self.stations.lookup(slot, h)?;
                let obj = self.stations.objects[g.object].as_ref().unwrap();
                let info = UserObjectInfo {
                    name: obj.name,
                    flags: obj.parent.is_some() as u32,
                    access: g.access,
                    dacl: if g.access & 0x20000 != 0 {
                        obj.dacl
                    } else {
                        [0; 512]
                    },
                };
                self.write(slot, b, &info).map_err(|_| 998u32)?;
                Ok(1)
            }
            32 if self
                .live_threads
                .iter()
                .flatten()
                .any(|t| t.slot == slot && t.tid.raw() == h) =>
            {
                Ok(self.stations.bound[slot])
            }
            32 => Err(BAD),
            43 | 44 => {
                if h == INTERACTIVE_STATION || h == DEFAULT_DESKTOP {
                    return Err(50);
                }
                let g = self.stations.lookup(slot, h)?;
                if op == 43 {
                    if g.access & 0x80000 == 0 {
                        return Err(DENIED);
                    }
                    let label: [u32; 2] = self.read(slot, b).map_err(|_| 998u32)?;
                    let token = &self.effective_token(slot).clone();
                    if label[0] > 1 {
                        return Err(50);
                    }
                    if label[1] > token.integrity() {
                        return Err(DENIED);
                    }
                    self.stations.objects[g.object].as_mut().unwrap().label = Some(label);
                    Ok(1)
                } else {
                    if g.access & 0x20000 == 0 {
                        return Err(DENIED);
                    }
                    let Some(label) = self.stations.objects[g.object].as_ref().unwrap().label
                    else {
                        return Ok(0);
                    };
                    self.write(slot, b, &label).map_err(|_| 998u32)?;
                    Ok(1)
                }
            }
            34 => {
                if h == INTERACTIVE_STATION || h == DEFAULT_DESKTOP {
                    return Err(50);
                }
                let g = self.stations.lookup(slot, h)?;
                if g.access & 0x40000 == 0 {
                    return Err(DENIED);
                }
                let bytes: [u8; 512] = self.read(slot, b).map_err(|_| 998u32)?;
                let token = &self.effective_token(slot).clone();
                let obj = self.stations.objects[g.object].as_mut().unwrap();
                // Validate all ACEs without requiring the replacement ACL to
                // grant any new access to the caller. Existing grants survive.
                let map = if obj.parent.is_some() {
                    DESKTOP
                } else {
                    STATION
                };
                let desc = Descriptor {
                    owner: obj.owner,
                    dacl: acl(&bytes)?,
                };
                check_access(token, desc, 0, map, map.all).map_err(|_| 1336u32)?;
                obj.dacl = bytes;
                Ok(1)
            }
            _ => Err(87),
        }
    }
}
