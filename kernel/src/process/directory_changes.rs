//! FILE_NOTIFY_INFORMATION records are buffered between calls on the
//! open directory, including across handle duplication. One active waiter
//! per watch. Overflow asks the caller to rescan by completing with zero.
use super::*;
use deados_kernel::io::{Kind, Node};
const MAX: usize = 65536;
pub(super) struct Watch {
    id: u64,
    directory: Option<Node<'static>>,
    tree: bool,
    filter: u32,
    limit: usize,
    used: usize,
    previous: usize,
    overflow: bool,
    buffer: [u8; MAX],
}
impl Watch {
    pub(super) const fn new() -> Self {
        Self {
            id: 0,
            directory: None,
            tree: false,
            filter: 0,
            limit: 0,
            used: 0,
            previous: 0,
            overflow: false,
            buffer: [0; MAX],
        }
    }
    fn push(&mut self, root: &[u16], path: &[u16], action: u32) {
        let n = root.len();
        if path.len() <= n
            || !path[..n].iter().zip(root).all(|(&x, &y)| {
                x == y || x < 128 && y < 128 && (x as u8).eq_ignore_ascii_case(&(y as u8))
            })
        {
            return;
        }
        let mut name = &path[n..];
        if root.last() != Some(&92) {
            let Some(rest) = name.strip_prefix(&[92]) else {
                return;
            };
            name = rest;
        }
        if name.is_empty() || !self.tree && name.contains(&92) {
            return;
        }
        let size = (12 + 2 * name.len() + 3) & !3;
        let at = self.used;
        if self.overflow || at + size > self.limit {
            self.overflow = true;
            return;
        }
        if at != 0 {
            self.buffer[self.previous..self.previous + 4]
                .copy_from_slice(&((at - self.previous) as u32).to_le_bytes())
        }
        self.previous = at;
        self.used += size;
        let row = &mut self.buffer[at..at + size];
        row.fill(0);
        row[4..8].copy_from_slice(&action.to_le_bytes());
        row[8..12].copy_from_slice(&((name.len() * 2) as u32).to_le_bytes());
        for (unit, out) in name.iter().zip(row[12..].chunks_exact_mut(2)) {
            out.copy_from_slice(&unit.to_le_bytes())
        }
    }
}
impl World {
    pub(super) fn retire_watch(&mut self, id: u64) {
        if let Some(w) = self.completions.watches.iter_mut().find(|w| w.id == id) {
            w.directory = None;
            w.id = 0
        }
    }
    pub(super) fn watch_directory(
        &mut self,
        slot: usize,
        h: u64,
        ov: u64,
        parameters: u64,
    ) -> Result<u32, u32> {
        let [address, len, tree, filter, sync] =
            self.read::<[u64; 5]>(slot, parameters).map_err(|_| FAULT)?;
        if len == 0 || len > MAX as u64 || filter == 0 || filter & !0x7f != 0 {
            return Err(INVALID);
        }
        if address & 3 != 0 {
            return Err(FAULT);
        }
        self.prepare_user_write(slot, address, len)
            .map_err(|_| FAULT)?;
        let r = self.io_reference(slot, h, 1)?;
        let f = self.file_objects.inspect(r).map_err(|_| BAD)?;
        let id = f.description_id();
        let node = f.node();
        if node.kind() != Kind::Directory {
            return Err(0xc0000103);
        }
        if self
            .completions
            .pending
            .iter()
            .flatten()
            .any(|op| op.id == id && op.watch.is_some())
        {
            return Err(0xc00000bb);
        }
        let existing = self
            .completions
            .watches
            .iter()
            .position(|w| w.directory.is_some() && w.id == id);
        let at = existing
            .or_else(|| {
                self.completions
                    .watches
                    .iter()
                    .position(|w| w.directory.is_none())
            })
            .ok_or(FULL)?;
        let attach = sync != 0 && self.completions.binding(id).is_err();
        if attach {
            self.io_attach(id)?
        }
        let index = match self.io_begin(slot, id, ov, false, 0) {
            Ok(index) => index,
            Err(e) => {
                if attach {
                    self.io_retire(id)
                }
                return Err(e);
            }
        };
        let w = &mut self.completions.watches[at];
        if existing.is_none() {
            w.directory = Some(node);
            w.id = id;
            w.tree = tree != 0;
            w.filter = filter as u32;
            w.limit = len as usize;
            w.used = 0;
            w.overflow = false;
        }
        self.completions.pending[index].as_mut().unwrap().watch = Some((address, len as usize));
        self.deliver_watch(at, true);
        Ok(0)
    }
    fn deliver_watch(&mut self, at: usize, immediate: bool) {
        let w = &self.completions.watches[at];
        if !w.overflow && w.used == 0 {
            return;
        }
        let Some((index, slot, (address, len))) = self
            .completions
            .pending
            .iter()
            .enumerate()
            .find_map(|(i, op)| {
                let op = op.as_ref()?;
                if op.id != w.id {
                    return None;
                }
                Some((i, op.slot, op.watch?))
            })
        else {
            return;
        };
        let n = if w.overflow || w.used > len {
            0
        } else {
            w.used
        };
        let mut block = [0u8; 512];
        let mut status = 0;
        for start in (0..n).step_by(block.len()) {
            let size = (n - start).min(block.len());
            block[..size]
                .copy_from_slice(&self.completions.watches[at].buffer[start..start + size]);
            if self
                .copy_to_user(slot, address + start as u64, &block[..size])
                .is_err()
            {
                status = FAULT;
                break;
            }
        }
        if status == 0 {
            let w = &mut self.completions.watches[at];
            w.used = 0;
            w.overflow = false;
        }
        let bytes = if status == 0 { n as u32 } else { 0 };
        if immediate {
            self.io_immediate(index, status, bytes)
        } else {
            self.io_finish(index, status, bytes)
        }
    }
    pub(crate) fn file_changed(&mut self, node: Node<'static>, action: u32, mask: u32) {
        let mask = if action != 3 {
            if node.kind() == Kind::Directory { 2 } else { 1 }
        } else {
            mask
        };
        for at in 0..self.completions.watches.len() {
            let w = &mut self.completions.watches[at];
            let Some(directory) = w.directory else {
                continue;
            };
            if w.filter & mask == 0 {
                continue;
            }
            if let (Ok(root), Ok(path)) = (self.files.name(directory), self.files.name(node)) {
                w.push(root, path, action)
            }
            // Publish both rename records together, including moves into or
            // out of the watched subtree, after namespace publication.
            if action != 4 {
                self.deliver_watch(at, false)
            }
        }
    }
}
