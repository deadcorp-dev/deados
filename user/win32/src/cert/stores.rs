//! Memory stores, process-local logical system stores, and ordered
//! collections. A sibling stays live independently of its open handles.
use super::*;
struct Member {
    id: usize,
    priority: u32,
    writable: bool,
}
struct Watch {
    event: usize,
    copy: usize,
}
impl Drop for Watch {
    fn drop(&mut self) {
        if self.copy != self.event {
            unsafe { crate::CloseHandle(self.copy) };
        }
    }
}
pub(super) struct Record {
    pub id: usize,
    pub handles: u32,
    name: Vec<u16>,
    collection: bool,
    members: Vec<Member>,
    watchers: Vec<Watch>,
}
impl State {
    pub(super) fn open(&mut self, collection: bool, name: Vec<u16>) -> Result<Store, u32> {
        if self.stores.len() >= 256 {
            return Err(8);
        }
        self.stores.try_reserve(1).map_err(|_| 8u32)?;
        let id = self.next;
        self.next = id.checked_add(1).ok_or(8u32)?;
        self.stores.push(Record {
            id,
            handles: 1,
            name,
            collection,
            members: Vec::new(),
            watchers: Vec::new(),
        });
        Ok(id as Store)
    }
    pub(super) unsafe fn system(&mut self, name: *const u16) -> Result<Store, u32> {
        if name.is_null() {
            return Err(87);
        }
        let text = unsafe { crate::process::units(name, 128) }.ok_or(87u32)?;
        if text.is_empty() || text.iter().any(|&v| v > 127 || v == 92) {
            return Err(87);
        }
        let key: Vec<u16> = text
            .iter()
            .map(|&v| (v as u8).to_ascii_uppercase() as u16)
            .collect();
        if let Some(record) = self.stores.iter_mut().find(|r| r.name == key) {
            record.handles = record.handles.checked_add(1).ok_or(8u32)?;
            return Ok(record.id as Store);
        }
        self.open(false, key)
    }
    fn find(&self, h: Store) -> Option<&Record> {
        self.stores.iter().find(|r| r.id == h as usize)
    }
    fn retire(&mut self, id: usize, force: bool) {
        if self
            .stores
            .iter()
            .any(|r| r.members.iter().any(|m| m.id == id))
        {
            return;
        }
        if let Some(i) = self
            .stores
            .iter()
            .position(|v| v.id == id && v.handles == 0 && v.name.is_empty())
        {
            let record = self.stores.swap_remove(i);
            self.entries
                .retain(|e| e.context.store as usize != id || (!force && e.refs != 0));
            for member in record.members {
                self.retire(member.id, false)
            }
        }
    }
    pub(super) fn close(&mut self, store: Store, flags: u32) -> Result<(), u32> {
        self.check(store)?;
        let r = self
            .stores
            .iter_mut()
            .find(|v| v.id == store as usize)
            .unwrap();
        r.handles -= 1;
        if r.handles == 0 {
            r.watchers.clear()
        }
        self.retire(store as usize, flags & 1 != 0);
        if flags & 2 != 0
            && self
                .entries
                .iter()
                .any(|e| e.context.store == store && e.refs != 0)
        {
            return Err(0x8009200f);
        }
        Ok(())
    }
    pub(super) fn destination(&self, h: Store) -> Result<Store, u32> {
        self.check(h)?;
        let r = self.find(h).unwrap();
        if !r.collection {
            return Ok(h);
        }
        r.members
            .iter()
            .find(|m| m.writable)
            .map(|m| m.id as Store)
            .ok_or(5)
    }
    pub(super) fn sources(&self, h: Store) -> usize {
        self.find(h)
            .map_or(0, |r| if r.collection { r.members.len() } else { 1 })
    }
    pub(super) fn source(&self, h: Store, i: usize) -> Store {
        let r = self.find(h).unwrap();
        if r.collection {
            r.members[i].id as Store
        } else {
            h
        }
    }
    pub(super) fn position(&self, h: Store, source: Store) -> Option<usize> {
        (0..self.sources(h)).find(|&i| self.source(h, i) == source)
    }
    pub(super) fn notify(&self, h: Store) {
        for r in &self.stores {
            if r.id == h as usize || r.members.iter().any(|m| m.id == h as usize) {
                for w in &r.watchers {
                    unsafe { crate::SetEvent(w.copy) };
                }
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertOpenSystemStoreW(provider: usize, name: *const u16) -> Store {
    if provider != 0 {
        unsafe { SetLastError(87) };
        return ptr::null_mut();
    }
    access(ptr::null_mut(), |s| unsafe { s.system(name) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertAddStoreToCollection(
    collection: Store,
    sibling: Store,
    update: u32,
    priority: u32,
) -> i32 {
    access(0, |s| {
        s.check(collection)?;
        s.check(sibling)?;
        if update & !1 != 0
            || !s.find(collection).unwrap().collection
            || s.find(sibling).unwrap().collection
        {
            return Err(87);
        }
        let r = s
            .stores
            .iter_mut()
            .find(|v| v.id == collection as usize)
            .unwrap();
        if r.members.iter().any(|m| m.id == sibling as usize) {
            return Err(0x80092005);
        }
        r.members.try_reserve(1).map_err(|_| 8u32)?;
        let i = r.members.partition_point(|m| m.priority >= priority);
        r.members.insert(
            i,
            Member {
                id: sibling as usize,
                priority,
                writable: update != 0,
            },
        );
        s.notify(collection);
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertAddCertificateContextToStore(
    h: Store,
    ctx: Context,
    disposition: u32,
    out: *mut Context,
) -> i32 {
    let Some(c) = (unsafe { ctx.as_ref() }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    unsafe { CertAddEncodedCertificateToStore(h, c.encoding, c.encoded, c.len, disposition, out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertControlStore(
    h: Store,
    flags: u32,
    op: u32,
    param: *const usize,
) -> i32 {
    access(0, |s| unsafe {
        s.check(h)?;
        let record = s.stores.iter_mut().find(|r| r.id == h as usize).unwrap();
        if record.name.is_empty() {
            return Err(120);
        }
        if !matches!(op, 1 | 2 | 5) || flags & !1 != 0 || op != 2 && flags != 0 {
            return Err(50);
        }
        if op == 1 {
            // The local store is live. A resync acknowledges its change
            // signal without copying over newer sibling data.
            if !param.is_null() && crate::ResetEvent(param.read()) == 0 {
                return Err(6);
            }
            return Ok(1);
        }
        if param.is_null() {
            return Err(87);
        }
        let event = param.read();
        if op == 5 {
            let i = record
                .watchers
                .iter()
                .position(|w| w.event == event)
                .ok_or(MISSING)?;
            record.watchers.swap_remove(i);
            return Ok(1);
        }
        if event == 0 || record.watchers.iter().any(|w| w.event == event) {
            return Err(87);
        }
        record.watchers.try_reserve(1).map_err(|_| 8u32)?;
        let mut copy = event;
        if flags == 0
            && crate::DuplicateHandle(usize::MAX, event, usize::MAX, &mut copy, 0, 0, 2) == 0
        {
            return Err(6);
        }
        record.watchers.push(Watch { event, copy });
        Ok(1)
    })
}
