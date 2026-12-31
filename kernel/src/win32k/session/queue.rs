//! Filter and observe the GUI queue without delivering keyboard state until removal.
use super::*;
use deados_abi::{ASYNC_SHOW, MessageFilter};

const KEYBOARD: u32 = 1;
pub(super) const POSTED: u32 = 0x008 | 0x100;
pub(super) fn category(message: u32) -> u32 {
    match message {
        0x100..=0x109 => KEYBOARD,
        0x200 | 0xa0 => 2,
        0x201..=0x20e | 0xa1..=0xad => 4,
        0x113 => 0x10,
        15 => 0x20,
        0x312 => 0x80,
        0xff => 0x400,
        _ => POSTED,
    }
}

impl Session<'_> {
    pub(super) fn input_peer(&self, owner: u32) -> Option<u32> {
        self.input_pairs.iter().find_map(|&(a, b)| match owner {
            0 => None,
            id if id == a => Some(b),
            id if id == b => Some(a),
            _ => None,
        })
    }

    /// The desktop admits disjoint pairs of primary GUI queues. Handles,
    /// posted messages and dispatch always stay with their original owner.
    pub fn link_input(&mut self, a: u32, b: u32, attach: bool) -> Result<(), Error> {
        if a == b || a == 0 || b == 0 {
            return Err(Error::Handle);
        }
        let pair = (a.min(b), a.max(b));
        if attach {
            for id in [a, b] {
                if !self.windows.iter().flatten().any(|w| w.owner == id) {
                    return Err(Error::Handle);
                }
                if self.input_peer(id).is_some() {
                    return Err(Error::Capacity);
                }
            }
            *self
                .input_pairs
                .iter_mut()
                .find(|p| **p == (0, 0))
                .ok_or(Error::Capacity)? = pair;
        } else {
            *self
                .input_pairs
                .iter_mut()
                .find(|p| **p == pair)
                .ok_or(Error::Handle)? = (0, 0);
        }
        for (id, keys) in &mut self.delivered_keys {
            if *id == a || *id == b {
                *keys = KeySnapshot::default();
            }
        }
        Ok(())
    }

    pub fn shares_input(&self, owner: u32, other: u32) -> bool {
        owner == other || self.input_peer(owner) == Some(other)
    }

    fn matches_filter(&self, item: Queued, filter: MessageFilter) -> bool {
        let m = item.message;
        if m.padding == ASYNC_SHOW {
            return true;
        }
        let mask = filter.flags >> 16;
        if mask != 0 && item.category & mask == 0 {
            return false;
        }
        if m.message != 0x12
            && (filter.first != 0 || filter.last != 0)
            && !(filter.first..=filter.last).contains(&m.message)
        {
            return false;
        }
        match filter.window {
            0 => true,
            u32::MAX => m.window == 0,
            parent => self
                .windows
                .iter()
                .flatten()
                .any(|w| u64::from(w.id) == m.window && self.belongs_to(*w, parent)),
        }
    }

    pub(super) fn posted_available(&self, owner: u32, thread: u32, filter: MessageFilter) -> bool {
        self.queue[..self.queued].iter().flatten().any(|q| {
            q.owner == owner
                && q.thread == thread
                && q.category == POSTED
                && self.matches_filter(*q, filter)
        })
    }

    pub fn read_message(
        &mut self,
        owner: u32,
        filter: MessageFilter,
        remove: bool,
    ) -> Option<Message> {
        self.read_thread_message(owner, 0, filter, remove)
    }

    pub fn read_thread_message(
        &mut self, owner: u32, thread: u32, filter: MessageFilter, remove: bool,
    ) -> Option<Message> {
        // TranslateMessage may post a character after more keyboard
        // input has arrived. Prefer the first matching post over pending
        // keys, without advancing their snapshots or reordering pointer
        // motion that an interactive move/size loop has already peeked.
        let mut first = None;
        for (index, item) in self.queue[..self.queued].iter().enumerate() {
            let Some(q) = item else { continue };
            if q.owner != owner || q.thread != thread || !self.matches_filter(*q, filter) {
                continue;
            }
            if q.category == POSTED || (first.is_none() && q.category != KEYBOARD) {
                first = Some(index);
                break;
            }
            first.get_or_insert(index);
        }
        let index = first?;
        let item = self.queue[index].as_mut().unwrap();
        if remove || item.message.padding == ASYNC_SHOW {
            self.remove_message(index)
        } else {
            item.seen = item.category;
            Some(item.message)
        }
    }

    pub fn last_input_time(&self) -> u32 {
        self.last_input
    }

    pub fn queue_status(&mut self, owner: u32, mask: u32) -> u32 {
        self.thread_status(owner, 0, mask)
    }

    pub fn thread_status(&mut self, owner: u32, thread: u32, mask: u32) -> u32 {
        let mut status = 0;
        for item in self.queue[..self.queued].iter_mut().flatten() {
            if item.owner == owner && item.thread == thread {
                let present = item.category & mask;
                status |= (present << 16) | (present & !item.seen);
                item.seen |= present;
            }
        }
        status
    }

    pub fn input_available(&self, owner: u32, mask: u32, include_seen: bool) -> bool {
        self.thread_input_available(owner, 0, mask, include_seen)
    }

    pub fn thread_input_available(&self, owner: u32, thread: u32, mask: u32, include_seen: bool) -> bool {
        self.queue[..self.queued]
            .iter()
            .flatten()
            .any(|q| q.owner == owner && q.thread == thread && q.category & mask != 0 && (include_seen || q.category & mask & !q.seen != 0))
    }

    pub fn observe_input(&mut self, owner: u32, mask: u32) {
        self.observe_thread_input(owner, 0, mask)
    }
    pub fn observe_thread_input(&mut self, owner: u32, thread: u32, mask: u32) {
        for item in self.queue[..self.queued].iter_mut().flatten() {
            if item.owner == owner && item.thread == thread && item.category & mask != 0 {
                item.seen |= item.category & mask;
            }
        }
    }
}
