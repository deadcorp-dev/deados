//! Process tokens retain their identity after process rundown. Mutable
//! defaults and privilege removals belong to independent derived tokens.
use super::*;
const QUERY: u32 = 8;
const TOKEN_ALL_ACCESS: u32 = 0xf01ff;
const MAXIMUM_ALLOWED: u32 = 0x02000000;
const READ_CONTROL: u32 = 0x20000;
const DENIED: u32 = 5;
const BAD: u32 = 6;
// Process identities are never reused in a boot. Keep derived objects
// and modification IDs in a separate range from these live identities.
pub(super) fn next_luid() -> Result<u64, u32> {
    use core::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(3 << 32);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
        .map_err(|_| 8u32)
}
pub(super) struct Primary {
    id: u64,
    modified: u64,
    pid: Option<u32>,
    /// A live process's token keeps its creation label when it is lowered.
    level: Option<u32>,
    origin: u32,
    default_dacl: [u8; 1024],
    impersonation: Option<u32>,
    token: deados_kernel::security::Token,
}
impl Secured for Primary {
    fn write_level(&self) -> u32 {
        self.level.unwrap_or(self.token.integrity())
    }
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: self.token.user(),
            // The live primary uses the descriptor captured at creation.
            // A derivative's mutable default regulates new objects only.
            dacl: self.pid.and_then(|_| {
                let n = u16::from_le_bytes([self.default_dacl[2], self.default_dacl[3]]) as usize;
                (n != 0).then(|| &self.default_dacl[..n])
            }),
        }
    }
    fn mapping(&self) -> GenericMapping {
        GenericMapping {
            read: READ_CONTROL | 0x1a,
            write: READ_CONTROL | 0x1e0,
            execute: READ_CONTROL | 5,
            all: TOKEN_ALL_ACCESS,
        }
    }
    fn valid_access(&self) -> u32 {
        TOKEN_ALL_ACCESS
    }
}

impl World {
    fn thread_subject(&self, slot: usize) -> Option<&Primary> {
        self.subject_for_thread(slot, self.scheduler.current()?)
    }

    fn subject_for_thread(&self, slot: usize, tid: ThreadId) -> Option<&Primary> {
        let live = self
            .live_threads
            .iter()
            .flatten()
            .find(|t| t.slot == slot && t.tid == tid)?;
        Some(
            self.primary_tokens
                .inspect(live.impersonation.as_ref()?)
                .expect("live thread token"),
        )
    }

    pub(crate) fn effective_token(&self, slot: usize) -> &Token {
        self.token_for_thread(slot, self.scheduler.current())
    }

    fn token_for_thread(&self, slot: usize, tid: Option<ThreadId>) -> &Token {
        tid.and_then(|id| self.subject_for_thread(slot, id))
            .map(|p| &p.token)
            .unwrap_or_else(|| {
                self.processes
                    .inspect(self.process_refs[slot].as_ref().unwrap())
                    .unwrap()
                    .token()
            })
    }

    /// The creator has captured the image graph. Before any user code runs,
    /// the initial thread must also be allowed to load the dependencies.
    /// A failed initialization leaves the creator's handles valid for waits
    /// and exit status queries, even if the child has already been retired.
    pub(super) fn check_startup_imports(&mut self, slot: usize) {
        let token = self.token_for_thread(slot, self.threads[slot]);
        if !deados_kernel::io::FileDescription::permits_image(token) {
            self.exit(slot, 0xc0000022u32 as i32);
        }
    }

    // Impersonation tokens in this profile permit queries by their
    // originating user. Access must also survive the restricting SID pass.
    fn check_thread_query(subject: &Token, target: &Primary) -> Result<(), u32> {
        let user = target.token.user();
        if !subject.is_member(user)
            || subject.restrictions().next().is_some()
                && !subject.restrictions().any(|sid| sid == user)
        {
            return Err(DENIED);
        }
        Ok(())
    }

    fn token_thread(&self, slot: usize, h: u64, access: u32) -> Result<usize, u32> {
        let id = if h == u64::MAX - 1 {
            self.scheduler.current().ok_or(BAD)?
        } else {
            let book = self
                .processes
                .inspect(self.process_refs[slot].as_ref().unwrap())
                .unwrap()
                .handles();
            let handle = Handle::from_raw(u32::try_from(h).map_err(|_| BAD)?);
            let r = book.reference(handle, 0).map_err(|_| BAD)?;
            let id = self.thread_objects.inspect(r).map_err(|_| BAD)?.id;
            if book.granted_access(handle).map_err(|_| BAD)? & access == 0 {
                return Err(DENIED);
            }
            id
        };
        self.live_threads
            .iter()
            .position(|live| live.as_ref().is_some_and(|t| t.tid == id))
            .ok_or(BAD)
    }

    pub(super) fn set_thread_token(
        &mut self,
        caller: usize,
        h: u64,
        value: u64,
    ) -> Result<u32, u32> {
        let index = self.token_thread(caller, h, 0x80)?;
        let live = self.live_threads[index].as_ref().unwrap();
        let process = self
            .processes
            .inspect(self.process_refs[caller].as_ref().unwrap())
            .unwrap();
        let target = self
            .processes
            .inspect(self.process_refs[live.slot].as_ref().unwrap())
            .unwrap();
        // Limit cross-process assignment to a creator's own suspended
        // initial thread. The thread handle must grant SET_THREAD_TOKEN.
        if caller != live.slot
            && (target.parent() != Some(process.id())
                || !self.scheduler.context(live.tid).map_err(|_| BAD)?.primary
                || !self.scheduler.suspended(live.tid).map_err(|_| BAD)?)
        {
            return Err(DENIED);
        }
        let next = if value == 0 {
            None
        } else {
            let (token, _) = self.primary_with_access(caller, value, 4)?;
            match token.impersonation {
                None => return Err(1349),
                Some(2) => (),
                _ => return Err(50),
            }
            if token.origin != process.id().raw()
                || token.token.user() != target.token().user()
                || token.token.authentication_id != target.token().authentication_id
                || token.token.session != target.token().session
                || token.token.integrity() > process.token().integrity()
                || token.token.privilege_masks()[1] & !process.token().privilege_masks()[1] != 0
            {
                return Err(DENIED);
            }
            let r = process
                .handles()
                .reference(Handle::from_raw(value as u32), 4)
                .map_err(|_| BAD)?;
            Some(self.primary_tokens.retain(r).map_err(|_| 8u32)?)
        };
        let old = core::mem::replace(
            &mut self.live_threads[index].as_mut().unwrap().impersonation,
            next,
        );
        if let Some(old) = old {
            self.primary_tokens.release(old).expect("assigned token");
        }
        Ok(0)
    }
    pub(super) fn open_thread_token(
        &mut self,
        caller: usize,
        h: u64,
        desired: u32,
        as_self: bool,
        flags: HandleFlags,
    ) -> Result<u32, u32> {
        let index = self.token_thread(caller, h, 0x840)?;
        let live = self.live_threads[index].as_ref().unwrap();
        let owner = self
            .processes
            .inspect(self.process_refs[caller].as_ref().unwrap())
            .unwrap();
        if live.slot != caller {
            let target = self
                .processes
                .inspect(self.process_refs[live.slot].as_ref().unwrap())
                .unwrap();
            if target.parent() != Some(owner.id()) {
                return Err(DENIED);
            }
        }
        let r = live.impersonation.as_ref().ok_or(1008u32)?;
        let subject = if as_self {
            self.processes
                .inspect(self.process_refs[caller].as_ref().unwrap())
                .unwrap()
                .token()
        } else {
            if let Some(target) = self.thread_subject(caller) {
                Self::check_thread_query(&target.token, target)?;
            }
            self.effective_token(caller)
        };
        Self::check_thread_query(subject, self.primary_tokens.inspect(r).unwrap())?;
        let mut access = desired;
        if access & !(QUERY | READ_CONTROL | 0x80000000 | MAXIMUM_ALLOWED) != 0 {
            return Err(DENIED);
        }
        if access & MAXIMUM_ALLOWED != 0 {
            access = QUERY | READ_CONTROL;
        }
        let r = self.primary_tokens.retain(r).map_err(|_| 8u32)?;
        self.publish_as(caller, r, access, as_self, flags)
    }

    pub(super) fn open_primary(
        &mut self,
        caller: usize,
        process: u64,
        desired: u32,
        flags: HandleFlags,
    ) -> Result<u32, u32> {
        let target = self
            .process_reference(caller, process, 0x1400)
            .map_err(|status| if status == 0xc0000022 { DENIED } else { BAD })?;
        let target = self.processes.inspect(target).map_err(|_| BAD)?;
        let pid = target.id().raw();
        let own = self.process_refs[caller].as_ref().unwrap();
        let subject = self.processes.inspect(own).unwrap().token().clone();
        if subject.user() != target.token().user() {
            return Err(DENIED);
        }
        let mut access = desired;
        // Opening a handle to the caller's own token records the requested
        // rights. Each operation still checks its required grant. The
        // immutable token has no adjustment or impersonation operations.
        if self.pids[caller] == pid {
            if access & !(TOKEN_ALL_ACCESS | 0xf0000000 | MAXIMUM_ALLOWED) != 0 {
                return Err(DENIED);
            }
        } else {
            // Keep same-user, cross-process handles restricted to queries,
            // including when the caller asks for the maximum available grant.
            if access & !(QUERY | READ_CONTROL | 0x80000000 | MAXIMUM_ALLOWED) != 0 {
                return Err(DENIED);
            }
            if access & MAXIMUM_ALLOWED != 0 {
                access = READ_CONTROL | QUERY;
            }
        }
        let reference = match self
            .primary_tokens
            .retain_where(|p| p.pid == Some(pid))
            .map_err(|_| 8u32)?
        {
            Some(v) => v,
            None => self
                .primary_tokens
                .create(Primary {
                    id: (1 << 32) | u64::from(pid),
                    modified: self
                        .pids
                        .iter()
                        .position(|v| *v == pid)
                        .and_then(|i| self.primary_changes[i])
                        .unwrap_or((2 << 32) | u64::from(pid)),
                    pid: Some(pid),
                    level: Some(target.level()),
                    origin: pid,
                    default_dacl: *target.token_default_dacl(),
                    impersonation: None,
                    token: target.token().clone(),
                })
                .map_err(|_| 8u32)?,
        };
        self.publish_as(caller, reference, access, false, flags)
    }

    fn publish_primary(
        &mut self,
        caller: usize,
        reference: Reference,
        access: u32,
    ) -> Result<u32, u32> {
        self.publish_as(caller, reference, access, false, HandleFlags::default())
    }
    fn publish_as(
        &mut self,
        caller: usize,
        reference: Reference,
        access: u32,
        as_self: bool,
        flags: HandleFlags,
    ) -> Result<u32, u32> {
        let own = self.process_refs[caller].as_ref().unwrap();
        let subject = if as_self {
            self.processes.inspect(own).unwrap().token()
        } else {
            self.effective_token(caller)
        }
        .clone();
        let result = self
            .processes
            .inspect_mut(own)
            .unwrap()
            .handles_mut()
            .open(self.primary_tokens, &reference, &subject, access, flags)
            .map(|h| h.raw())
            .map_err(|e| match e {
                deados_kernel::objects::Error::Capacity => 8u32,
                _ => DENIED,
            });
        self.primary_tokens
            .release(reference)
            .ok()
            .expect("primary token publication");
        result
    }
    fn query_primary(&self, caller: usize, handle: u64) -> Result<&Primary, u32> {
        self.primary_with_access(caller, handle, QUERY).map(|p| p.0)
    }

    fn primary_with_access(
        &self,
        caller: usize,
        handle: u64,
        required: u32,
    ) -> Result<(&Primary, u32), u32> {
        let book = self
            .processes
            .inspect(self.process_refs[caller].as_ref().unwrap())
            .unwrap()
            .handles();
        let h = Handle::from_raw(u32::try_from(handle).map_err(|_| BAD)?);
        let reference = book.reference(h, 0).map_err(|_| BAD)?;
        let primary = self.primary_tokens.inspect(reference).map_err(|_| BAD)?;
        let grant = book.granted_access(h).map_err(|_| BAD)?;
        if grant & required != required {
            return Err(DENIED);
        }
        Ok((primary, grant))
    }

    /// Only a less privileged derivative of this very process is
    /// assignable without the general assign-primary-token privilege.
    pub(super) fn spawn_subject(
        &self,
        parent: usize,
        handle: u32,
    ) -> Result<(Token, [u8; 1024]), u32> {
        let (p, _) = self.primary_with_access(parent, u64::from(handle), 1 | 2 | 8)?;
        if p.impersonation.is_some() {
            return Err(1349);
        }
        let source = self
            .processes
            .inspect(self.process_refs[parent].as_ref().unwrap())
            .unwrap()
            .token();
        if p.origin != self.pids[parent]
            || !p.token.filtered()
            || p.token.authentication_id != source.authentication_id
            || p.token.session != source.session
            || p.token.integrity() > source.integrity()
            || p.token.privilege_masks()[1] & !source.privilege_masks()[1] != 0
        {
            return Err(1314);
        }
        Ok((p.token.clone(), p.default_dacl))
    }

    pub(super) fn duplicate_token(
        &mut self,
        caller: usize,
        handle: u64,
        desired: u64,
        kind: u64,
    ) -> Result<u32, u32> {
        let (source, access) = self.primary_with_access(caller, handle, 2)?;
        let level = match kind {
            0 => None,
            1..=4 => Some(kind as u32 - 1),
            _ => return Err(87),
        };
        if let Some(old) = source.impersonation {
            if level.is_some_and(|new| new > old) || level.is_none() && old < 2 {
                return Err(1346);
            }
        }
        let desired = u32::try_from(desired).map_err(|_| 87u32)?;
        let rights = if desired == 0 { access } else { desired };
        if rights & !(TOKEN_ALL_ACCESS | 0xf0000000 | MAXIMUM_ALLOWED) != 0 {
            return Err(DENIED);
        }
        let token = Primary {
            id: next_luid()?,
            modified: next_luid()?,
            pid: None,
            level: None,
            origin: source.origin,
            token: source.token.clone(),
            default_dacl: source.default_dacl,
            impersonation: level,
        };
        let reference = self.primary_tokens.create(token).map_err(|_| 8u32)?;
        self.publish_primary(caller, reference, rights)
    }
    pub(crate) fn adjust_shutdown(&mut self, slot: usize, enabled: bool) -> Result<bool, ()> {
        let change = next_luid().map_err(|_| ())?;
        let process = self
            .processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        let previous = process
            .adjust_privilege(Privilege::Shutdown, enabled)
            .map_err(|_| ())?;
        if enabled != previous {
            self.primary_changes[slot] = Some(change);
            if let Some(p) = self
                .primary_tokens
                .bodies_mut()
                .find(|p| p.pid == Some(self.pids[slot]))
            {
                p.token = process.token().clone();
                p.modified = change;
            }
        }
        Ok(previous)
    }
    pub(super) fn token_statistics(
        &mut self,
        caller: usize,
        handle: u64,
        out: u64,
    ) -> Result<u32, u32> {
        let p = self.query_primary(caller, handle)?;
        let charged = p.default_dacl.len() as u32;
        let used = u16::from_le_bytes([p.default_dacl[2], p.default_dacl[3]]);
        let stats = abi::TokenStatistics {
            id: p.id,
            authentication: p.token.authentication_id,
            expiration: i64::MAX,
            kind: if p.impersonation.is_some() { 2 } else { 1 },
            level: p.impersonation.unwrap_or(0),
            charged,
            available: charged - u32::from(used),
            groups: p.token.groups().count() as u32 + 1,
            privileges: p.token.privilege_masks()[0].count_ones(),
            modified: p.modified,
        };
        self.write(caller, out, &stats).map_err(|_| 998u32)?;
        Ok(0)
    }
    pub(super) fn token_kind(&self, caller: usize, handle: u64) -> Result<u32, u32> {
        Ok(self
            .query_primary(caller, handle)?
            .impersonation
            .map_or(0, |l| l + 1))
    }

    pub(super) fn lower_integrity(
        &mut self,
        caller: usize,
        handle: u64,
        level: u64,
    ) -> Result<u32, u32> {
        let level = u32::try_from(level).map_err(|_| 87u32)?;
        let p = self.mutable_token(caller, handle, 0x80)?;
        let modified = next_luid()?;
        p.token.lower_integrity(level).map_err(|_| 1314u32)?;
        p.modified = modified;
        // A process may lower its own live token. The handle grants the right.
        if let Some(pid) = p.pid
            && let Some(slot) = self.pids.iter().position(|v| *v == pid)
            && let Some(process) = &self.process_refs[slot]
        {
            self.processes
                .inspect_mut(process)
                .unwrap()
                .lower_integrity(level)
                .expect("live token copy");
            self.primary_changes[slot] = Some(modified);
        }
        Ok(0)
    }

    pub(super) fn token_default_dacl(
        &mut self,
        caller: usize,
        handle: u64,
        out: u64,
    ) -> Result<u32, u32> {
        let acl = self.query_primary(caller, handle)?.default_dacl;
        let length = u16::from_le_bytes([acl[2], acl[3]]);
        self.write(caller, out, &acl).map_err(|_| 998u32)?;
        Ok(u32::from(length))
    }

    pub(super) fn replace_default_dacl(
        &mut self,
        caller: usize,
        handle: u64,
        address: u64,
        size: u64,
    ) -> Result<u32, u32> {
        let mut acl = [0; 1024];
        if address != 0 {
            let bytes = acl.get_mut(..size as usize).ok_or(50u32)?;
            self.capture_user(caller, address, bytes)
                .map_err(|_| 998u32)?;
            use deados_kernel::security::{Error, validate_dacl};
            validate_dacl(bytes).map_err(|e| {
                if e == Error::UnsupportedPolicy {
                    50u32
                } else {
                    1336
                }
            })?;
        } else if size != 0 {
            return Err(87);
        }
        let p = self.mutable_derivative(caller, handle, 0x80)?;
        p.modified = next_luid()?;
        p.default_dacl = acl;
        Ok(0)
    }

    pub(super) fn remove_token_privileges(
        &mut self,
        caller: usize,
        handle: u64,
        mask: u64,
    ) -> Result<u32, u32> {
        let primary = self.mutable_derivative(caller, handle, 0x20)?;
        if primary.token.privilege_masks()[0] & mask != 0 {
            primary.modified = next_luid()?;
        }
        Ok(u32::from(primary.token.remove_privileges(mask)))
    }

    fn mutable_derivative(
        &mut self,
        caller: usize,
        handle: u64,
        required: u32,
    ) -> Result<&mut Primary, u32> {
        let primary = self.mutable_token(caller, handle, required)?;
        if primary.pid.is_some() {
            return Err(50);
        }
        Ok(primary)
    }

    fn mutable_token(
        &mut self,
        caller: usize,
        handle: u64,
        required: u32,
    ) -> Result<&mut Primary, u32> {
        let book = self
            .processes
            .inspect(self.process_refs[caller].as_ref().unwrap())
            .unwrap()
            .handles();
        let h = Handle::from_raw(u32::try_from(handle).map_err(|_| BAD)?);
        let reference = book.reference(h, 0).map_err(|_| BAD)?;
        let primary = self
            .primary_tokens
            .inspect_mut(reference)
            .map_err(|_| BAD)?;
        if book.granted_access(h).map_err(|_| BAD)? & required != required {
            return Err(DENIED);
        }
        Ok(primary)
    }

    pub(super) fn filter_primary(
        &mut self,
        caller: usize,
        handle: u64,
        input: u64,
    ) -> Result<u32, u32> {
        let (source, access) = self.primary_with_access(caller, handle, 2)?; // TOKEN_DUPLICATE
        let request: deados_abi::TokenFilter = self.read(caller, input).map_err(|_| 998u32)?;
        let mut disabled = [Sid::WORLD; 17];
        let mut restricting = [Sid::WORLD; 8];
        let disabled = disabled.get_mut(..request.disable as usize).ok_or(87u32)?;
        let restricting = restricting
            .get_mut(..request.restrict as usize)
            .ok_or(87u32)?;
        for (out, raw) in disabled
            .iter_mut()
            .zip(request.disabled.iter())
            .chain(restricting.iter_mut().zip(request.restricting.iter()))
        {
            let bytes = raw.get(..8 + 4 * raw[1] as usize).ok_or(1337u32)?;
            *out = Sid::from_bytes(bytes).map_err(|_| 1337u32)?;
        }
        let token = source
            .token
            .restrict(disabled, restricting, request.remove_privileges)
            .map_err(|_| 50u32)?;
        // Never cache a derived token under its originating process ID.
        let reference = self
            .primary_tokens
            .create(Primary {
                id: next_luid()?,
                modified: next_luid()?,
                pid: None,
                level: None,
                origin: source.origin,
                token,
                default_dacl: source.default_dacl,
                impersonation: source.impersonation,
            })
            .map_err(|_| 8u32)?;
        self.publish_primary(caller, reference, access)
    }

    pub(super) fn primary_groups(
        &mut self,
        caller: usize,
        handle: u64,
        out: u64,
        restricted: u64,
    ) -> Result<u32, u32> {
        let token = &self.query_primary(caller, handle)?.token;
        if restricted == 4 {
            return Ok(token.integrity());
        }
        if restricted == 0 && token.groups().count() >= 16 {
            return Err(50);
        }
        if restricted == 2 {
            let masks = token.privilege_masks();
            self.write(caller, out, &masks).map_err(|_| 998u32)?;
            return Ok(masks[0].count_ones());
        }
        let mut list = deados_abi::TokenGroupList {
            count: 0,
            flags: u32::from(token.filtered()) | (u32::from(token.user_deny_only()) << 1),
            attributes: [0; 16],
            sids: [[0; 68]; 16],
        };
        let mut push = |sid: Sid, attributes: u32| {
            let index = list.count as usize;
            list.sids[index][..sid.bytes().len()].copy_from_slice(sid.bytes());
            list.attributes[index] = attributes;
            list.count += 1;
        };
        if restricted == 1 {
            for sid in token.restrictions() {
                push(sid, 7);
            }
        } else {
            for (sid, g) in token.groups() {
                let logon = sid == Sid::logon(token.authentication_id);
                if restricted == 3 && !logon {
                    continue;
                }
                let attrs = if g.deny_only {
                    16
                } else {
                    u32::from(g.enabled) * 4 | u32::from(g.owner) * 8
                };
                let flags = if logon {
                    0xc0000000 | if g.deny_only { 0 } else { 3 }
                } else {
                    0
                };
                push(sid, attrs | flags);
            }
            if restricted == 0 {
                push(Sid::single(16, token.integrity()), 0x60);
            }
        }
        self.write(caller, out, &list).map_err(|_| 998u32)?;
        Ok(list.count)
    }

    pub(super) fn token_membership(
        &self,
        caller: usize,
        handle: u64,
        address: u64,
    ) -> Result<u32, u32> {
        let token = if handle != 0 {
            let primary = self.query_primary(caller, handle)?;
            if primary.impersonation.is_none() {
                return Err(1309);
            }
            &primary.token
        } else {
            if let Some(target) = self.thread_subject(caller) {
                Self::check_thread_query(&target.token, target)?;
            }
            self.effective_token(caller)
        };
        let header: [u8; 2] = self.read(caller, address).map_err(|_| 998u32)?;
        if header[0] != 1 || header[1] > 15 {
            return Err(1337);
        }
        let mut bytes = [0; 68];
        let data = &mut bytes[..8 + 4 * usize::from(header[1])];
        self.capture_user(caller, address, data)
            .map_err(|_| 998u32)?;
        let sid = Sid::from_bytes(data).map_err(|_| 1337u32)?;
        Ok(u32::from(
            token.is_member(sid)
                && (token.restrictions().next().is_none()
                    || token.restrictions().any(|r| r == sid)),
        ))
    }

    pub(super) fn primary_info(
        &mut self,
        caller: usize,
        handle: u64,
        out: u64,
    ) -> Result<u32, u32> {
        let primary = self.query_primary(caller, handle)?;
        let sid = primary.token.user();
        let mut info = deados_abi::PrimaryTokenInfo {
            session: primary.token.session,
            sid: [0; 68],
        };
        info.sid[..sid.bytes().len()].copy_from_slice(sid.bytes());
        self.write(caller, out, &info).map_err(|_| 998u32)?;
        Ok(sid.bytes().len() as u32)
    }
}
