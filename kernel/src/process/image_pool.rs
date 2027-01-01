//! Counted, immutable image frames. The sole stopped loader lane owns this
//! bounded index; a matching key alone is never proof of shareable bytes.
use crate::arch::physical::{self, Physical};
use crate::drivers::serial::Serial;
use core::fmt::Write;
use deados_kernel::{
    io::Node,
    memory::{PageInitializer, PhysicalMemory, Protection, SharedFrame, SpaceError},
};

const CAPACITY: usize = 1024;
struct Entry {
    node: Node<'static>,
    rva: u64,
    protection: Protection,
    frame: SharedFrame,
}
static mut ENTRIES: [Option<Entry>; CAPACITY] = [const { None }; CAPACITY];

#[derive(Clone, Copy, Default)]
pub(super) struct Counts {
    created: u64,
    reused: u64,
    fallback: u64,
}
pub(super) struct ImagePool {
    entries: &'static mut [Option<Entry>; CAPACITY],
    used: usize,
    counts: Counts,
}
impl ImagePool {
    /// SAFETY: the one-time World construction takes the sole table loan.
    pub(super) unsafe fn new() -> Self {
        Self {
            entries: unsafe { &mut *(&raw mut ENTRIES) },
            used: 0,
            counts: Counts::default(),
        }
    }
    pub(super) fn counts(&self) -> Counts {
        self.counts
    }
    pub(super) fn report(&self, kind: &str, before: Counts) {
        if !crate::init::trace_vm() {
            return;
        }
        let c = self.counts;
        let _ = writeln!(
            Serial::emergency(),
            "deados: image sharing kind={kind} created={} reused={} fallback={} indexed={}",
            c.created - before.created, c.reused - before.reused,
            c.fallback - before.fallback, self.used
        );
    }
    pub(super) fn loan(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        node: Node<'static>,
        rva: u64,
        protection: Protection,
        bytes: &[u8],
    ) -> Result<Option<SharedFrame>, SpaceError> {
        assert!(matches!(protection, Protection::Read | Protection::ExecuteRead | Protection::WriteCopy));
        assert_eq!(bytes.len(), 4096);
        let mut expected = [0; 4096];
        for entry in self.entries[..self.used].iter().flatten() {
            if entry.node.same_file(node) && entry.rva == rva && entry.protection == protection {
                // Compare the entire initialized, relocated and bound page
                // (including zero padding). Different IAT/relocation bytes
                // are separate variants even for the same file and RVA.
                physical::read_shared(&entry.frame, 0, &mut expected);
                if expected == bytes {
                    let frame = memory.retain_shared(&entry.frame).map_err(SpaceError::Physical)?;
                    self.counts.reused += 1;
                    return Ok(Some(frame));
                }
            }
        }
        // The index and shared capability table are bounded. Exhausting
        // them must not prevent an ordinary private immutable mapping.
        if self.used == CAPACITY || memory.shared_available() == 0
            || (protection == Protection::WriteCopy && memory.commit_available() == 0) {
            // Private initializer commitments must remain independently
            // materializable. Do not borrow a committed PFN for this index.
            self.counts.fallback += 1;
            return Ok(None);
        }
        let frame = memory.allocate().map_err(SpaceError::Physical)?;
        if let Err(error) = Physical.initialize(frame.address(), bytes) {
            memory.release(frame).expect("unpublished image PFN");
            return Err(error);
        }
        let frame = match memory.share(frame) {
            Ok(frame) => frame,
            Err((error, frame)) => {
                memory.release(frame).expect("unpublished image PFN");
                return Err(SpaceError::Physical(error));
            }
        };
        let loan = match memory.retain_shared(&frame) {
            Ok(loan) => loan,
            Err(error) => {
                memory.release_shared(frame).expect("unpublished image owner");
                return Err(SpaceError::Physical(error));
            }
        };
        self.entries[self.used] = Some(Entry { node, rva, protection, frame });
        self.used += 1;
        self.counts.created += 1;
        Ok(Some(loan))
    }
    /// No inactive file lease or permanent cache-owned PFN survives the
    /// last mapping. Called after trim, mapping rollback, DLL unload and exit.
    pub(super) fn prune(&mut self, memory: &mut PhysicalMemory<'_>) {
        let before = self.used;
        let mut index = 0;
        while index < self.used {
            let entry = self.entries[index].as_ref().unwrap();
            if memory.shared_reference_count(&entry.frame).expect("indexed image owner") != 1 {
                index += 1;
                continue;
            }
            let entry = self.entries[index].take().unwrap();
            memory.release_shared(entry.frame).expect("last immutable frame");
            self.used -= 1;
            self.entries[index] = self.entries[self.used].take();
        }
        if before != self.used {
            let _ = writeln!(
                Serial::emergency(),
                "deados: image frames retired={} indexed={}", before - self.used, self.used
            );
        }
    }
    pub(super) fn empty(&self) -> bool { self.used == 0 }
}
