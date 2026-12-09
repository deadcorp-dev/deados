//! Captured persistent PE snapshots. The stopped loader owns this table;
//! boot modules already have permanent immutable backing and bypass it.
use crate::{
    arch::snapshot::{Snapshot, SnapshotArena, WritableSnapshot},
    drivers::serial::Serial,
};
use core::fmt::Write;
use deados_kernel::{
    io::Node,
    memory::{PhysicalMemory, SpaceError},
};

// One live retained backing per checked file identity, including tentative
// metadata until the stopped loader publishes or rolls back its catalogue.
const CAPACITY: usize = super::SLOTS * super::loader::MODULES;
const _: () = assert!(CAPACITY <= 512);
struct Entry {
    node: Node<'static>,
    snapshot: Snapshot,
    file: deados_pe::File<'static>,
}
pub(super) struct ImageSources {
    entries: [Option<Entry>; CAPACITY],
    arena: SnapshotArena,
}
impl ImageSources {
    pub(super) const fn new() -> Self {
        Self {
            entries: [const { None }; CAPACITY],
            arena: SnapshotArena::new(),
        }
    }
    pub(super) fn has_slot(&self) -> bool {
        self.entries.iter().any(Option::is_none)
    }
    pub(super) fn required_pages(&self, length: usize) -> Option<usize> {
        self.arena.required_pages(length)
    }
    pub(super) fn allocate(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        length: usize,
    ) -> Result<WritableSnapshot, SpaceError> {
        let slot = self
            .entries
            .iter()
            .position(Option::is_none)
            .ok_or(SpaceError::Capacity)?;
        self.arena.allocate(memory, slot, length)
    }
    pub(super) fn discard(&mut self, memory: &mut PhysicalMemory<'_>, snapshot: WritableSnapshot) {
        self.arena.discard(memory, snapshot);
    }
    /// SAFETY: only stopped loader operations and catalogue copies covered
    /// by the image-file lease may hold this borrowed file. Every retired
    /// catalogue and transaction must end before pruning the source.
    pub(super) unsafe fn lookup(&self, node: Node<'static>) -> Option<deados_pe::File<'static>> {
        let entry = self
            .entries
            .iter()
            .flatten()
            .find(|e| e.node.same_file(node))?;
        let _ = writeln!(
            Serial::emergency(),
            "deados: image source reused file={:#x} pages={} metadata={}",
            node.identifier(),
            entry.snapshot.pages(),
            entry.file.full_bytes().is_none()
        );
        Some(entry.file)
    }
    /// SAFETY: same lifetime contract as lookup. The writable loan ended
    /// before sealing. Parse only the retained backing and retire on error.
    pub(super) unsafe fn insert(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        node: Node<'static>,
        writable: WritableSnapshot,
        raw_length: usize,
        selected: Option<usize>,
    ) -> Result<deados_pe::File<'static>, u32> {
        let snapshot = self.arena.seal(writable);
        let slot = snapshot.slot();
        assert!(self.entries[slot].is_none());
        let bytes = snapshot.bytes();
        let bytes = unsafe { core::slice::from_raw_parts(bytes.as_ptr(), bytes.len()) };
        let parsed = if selected.is_some() {
            deados_pe::File::parse_compact(bytes, raw_length)
        } else {
            deados_pe::File::parse(bytes)
        };
        let Ok(file) = parsed else {
            self.arena.retire(memory, snapshot);
            return Err(193);
        };
        if let Some(read_pages) = selected {
            let _ = writeln!(
                Serial::emergency(),
                "deados: image source streamed file={:#x} raw_pages={} read_pages={read_pages} retained_pages={}",
                node.identifier(),
                raw_length.div_ceil(4096),
                snapshot.pages()
            );
        } else {
            let _ = writeln!(
                Serial::emergency(),
                "deados: image source captured file={:#x} bytes={raw_length} pages={} physical_runs={}",
                node.identifier(),
                snapshot.pages(),
                snapshot.physical_runs()
            );
        }
        self.entries[slot] = Some(Entry {
            node,
            snapshot,
            file,
        });
        Ok(file)
    }
    fn retire_entry(&mut self, memory: &mut PhysicalMemory<'_>, entry: Entry) {
        let _ = writeln!(
            Serial::emergency(),
            "deados: image source retired file={:#x} pages={} metadata={}",
            entry.node.identifier(),
            entry.snapshot.pages(),
            entry.file.full_bytes().is_none()
        );
        self.arena.retire(memory, entry.snapshot);
    }
    /// SAFETY: no live parsed source survives if retained(node) is false,
    /// including transaction-local catalogues and pending fault sources.
    pub(super) unsafe fn prune(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        mut retained: impl FnMut(Node<'static>) -> bool,
    ) {
        for index in 0..CAPACITY {
            if self.entries[index]
                .as_ref()
                .is_some_and(|e| !retained(e.node))
            {
                let entry = self.entries[index].take().unwrap();
                self.retire_entry(memory, entry);
            }
        }
    }
    pub(super) fn empty(&self) -> bool {
        self.entries.iter().all(Option::is_none) && self.arena.empty()
    }
}
