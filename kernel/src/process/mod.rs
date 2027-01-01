//! Process identity, primary security, handle book, and image lifetime.
mod console_input;
pub use console_input::ConsoleInput;
pub mod exceptions;
mod image;
pub mod modules;
mod priority;
pub use priority::PriorityClass;
pub mod shared_data;
pub mod stack;
pub mod startup;
use crate::{
    objects::{HandleTable, Secured},
    security::{Descriptor, GenericMapping, Token, check_access},
};
use core::sync::atomic::{AtomicU32, Ordering};
pub use image::{NATIVE_MACHINE, PagedImage, ProcessImage, ReadyImage, Segment, StackLayout, UnboundImage, UnboundPages, image_segments, image_view_segments, include_image_view_demand, include_image_demand};

static NEXT_PID: AtomicU32 = AtomicU32::new(8); // zero/idle and System's PID 4 stay reserved
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessId(u32);
impl ProcessId {
    pub fn raw(self) -> u32 {
        self.0
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Created,
    Active,
    Exiting(i32),
    Exited(i32),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Image(deados_pe::Error),
    UnsupportedImage,
    Address,
    WritableCode,
    Identity,
    State,
    Busy,
    Security(crate::security::Error),
}

/// Accounting is retained with the process object, including after exit.
#[derive(Debug, Default, Clone, Copy)]
pub struct Accounting {
    pub created: u64,
    pub exited: u64,
    pub kernel_ticks: u64,
    pub user_ticks: u64,
    pub faults: u32,
    pub resident_pages: usize,
    pub peak_resident_pages: usize,
    pub private_pages: usize,
    pub peak_private_pages: usize,
}
impl Accounting {
    pub fn mapped(&mut self, resident: usize, private: usize) {
        self.resident_pages = resident;
        self.private_pages = private;
        self.peak_resident_pages = self.peak_resident_pages.max(resident);
        self.peak_private_pages = self.peak_private_pages.max(private);
    }
}
#[derive(Debug)]
pub struct Process<'f, const H: usize = 64> {
    id: ProcessId,
    state: State,
    image: ProcessImage,
    token: Token,
    /// Mandatory label from the token at creation. Lowering the token later
    /// does not open the process to other processes of the lower level.
    level: u32,
    handles: HandleTable<H>,
    dacl: Option<&'f [u8]>,
    token_default:[u8;1024],
    parent: Option<ProcessId>,
    error_mode: u32,
    affinity: u64,
    priority_class: PriorityClass,
    pub accounting: Accounting,
}
const MAPPING: GenericMapping = GenericMapping {
    read: 0x20410,
    write: 0x20bea,
    execute: 0x121001,
    all: 0x1fffff,
};
impl<'f, const H: usize> Process<'f, H> {
    pub fn new(
        image: ReadyImage<'_, '_>,
        token: Token,
        dacl: Option<&'f [u8]>,
    ) -> Result<Self, Error> {
        Self::from_image(image.process_identity()?, token, dacl)
    }
    /// Only a successfully bound executable can produce this identity.
    pub fn from_image(
        image: ProcessImage,
        token: Token,
        dacl: Option<&'f [u8]>,
    ) -> Result<Self, Error> {
        check_access(
            &token,
            Descriptor {
                owner: token.user(),
                dacl,
            },
            0,
            MAPPING,
            MAPPING.all,
        )
        .map_err(Error::Security)?;
        let mut current = NEXT_PID.load(Ordering::Relaxed);
        let id = loop {
            let next = current.checked_add(4).ok_or(Error::Identity)?;
            match NEXT_PID.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break ProcessId(current),
                Err(actual) => current = actual,
            }
        };
        Ok(Self {
            id,
            state: State::Created,
            image,
            level: token.integrity(),
            token,
            handles: HandleTable::new(),
            dacl,
            token_default:[0;1024],
            parent: None,
            error_mode: 0,
            affinity: 1,
            priority_class: PriorityClass::Normal,
            accounting: Accounting::default(),
        })
    }
    pub fn id(&self) -> ProcessId {
        self.id
    }
    pub fn parent(&self) -> Option<ProcessId> {
        self.parent
    }
    pub fn set_parent(&mut self, parent: ProcessId) -> Result<(), Error> {
        if self.state != State::Created || self.parent.is_some() || parent == self.id {
            return Err(Error::State);
        }
        self.parent = Some(parent);
        Ok(())
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn priority_class(&self) -> PriorityClass {
        self.priority_class
    }
    pub fn set_priority_class(&mut self, class: PriorityClass) {
        self.priority_class = class;
    }
    pub fn affinity(&self) -> u64 {
        self.affinity
    }
    pub fn replace_affinity(&mut self, mask: u64) {
        assert_ne!(mask, 0);
        self.affinity = mask;
    }
    pub fn error_mode(&self) -> u32 {
        self.error_mode
    }
    pub fn replace_error_mode(&mut self, mode: u32) -> u32 {
        core::mem::replace(&mut self.error_mode, mode)
    }
    pub fn token_default_dacl(&self)->&[u8;1024]{&self.token_default}
    pub fn set_token_default(&mut self,bytes:[u8;1024]) -> Result<(),Error>{
        let n=u16::from_le_bytes([bytes[2],bytes[3]]) as usize;
        if n!=0 {
            let acl=bytes.get(..n).ok_or(Error::Identity)?;
            crate::security::validate_dacl(acl).map_err(Error::Security)?;
        }
        self.token_default=bytes;
        Ok(())
    }
    pub fn token(&self) -> &Token {
        &self.token
    }
    pub fn level(&self) -> u32 {
        self.level
    }
    pub fn lower_integrity(&mut self, level: u32) -> Result<(), crate::security::Error> {
        self.token.lower_integrity(level)
    }
    pub fn adjust_privilege(
        &mut self,
        privilege: crate::security::Privilege,
        enabled: bool,
    ) -> Result<bool, crate::security::Error> {
        self.token.adjust_privilege(privilege, enabled)
    }
    pub fn image(&self) -> &ProcessImage {
        &self.image
    }
    pub fn handles(&self) -> &HandleTable<H> {
        &self.handles
    }
    pub fn handles_mut(&mut self) -> &mut HandleTable<H> {
        &mut self.handles
    }
    pub(crate) fn activate(&mut self) -> Result<(), Error> {
        match self.state {
            State::Created | State::Active => {
                self.state = State::Active;
                Ok(())
            }
            _ => Err(Error::State),
        }
    }
    pub fn begin_exit(&mut self, status: i32) -> Result<(), Error> {
        match self.state {
            State::Created | State::Active => {
                self.state = State::Exiting(status);
                Ok(())
            }
            State::Exiting(old) if old == status => Ok(()),
            _ => Err(Error::State),
        }
    }
    pub(crate) fn finish_exit(&mut self) -> Result<(), Error> {
        if !self.handles.is_empty() {
            return Err(Error::Busy);
        }
        let State::Exiting(status) = self.state else {
            return Err(Error::State);
        };
        self.state = State::Exited(status);
        Ok(())
    }
}
impl<const H: usize> Secured for Process<'_, H> {
    fn write_level(&self) -> u32 {
        self.level
    }
    fn no_read_up(&self) -> bool {
        true
    }
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: self.token.user(),
            dacl: self.dacl.or_else(||{
                let n=u16::from_le_bytes([self.token_default[2],self.token_default[3]]) as usize;
                (n!=0).then(||&self.token_default[..n])
            }),
        }
    }
    fn mapping(&self) -> GenericMapping {
        MAPPING
    }
    fn valid_access(&self) -> u32 {
        MAPPING.all
    }
}
#[cfg(test)]
pub(crate) mod fixtures;
