//! Open-file descriptions retain sharing, granted access and cursor state.
//! A transfer plan belongs to one exact description and position; native
//! publication cannot advance another open or reuse a stale transfer.
use super::{Kind, Node, Volume};
use crate::{
    objects::Secured,
    security::{Descriptor, GenericMapping, Sid, Token, check_access},
};
use core::sync::atomic::{AtomicU64, Ordering};
static NEXT_DESCRIPTION: AtomicU64 = AtomicU64::new(1);
const READ_ONLY: u32 = 0x1200a9;
const FILE_DESCRIPTOR: Descriptor<'static> = Descriptor {
    owner: Sid::LOCAL_SYSTEM,
    dacl: Some(&deados_abi::FILE_DEFAULT_DACL),
};
const MAPPING: GenericMapping = GenericMapping {
    read: 0x120089,
    write: 0x120116,
    execute: 0x1200a0,
    all: 0x1f01ff,
};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileError {
    Parameter,
    Access,
    Directory,
    NotDirectory,
    Capacity,
    Full,
    Stale,
    Sharing,
    Unsupported,
    Io,
}
impl FileError {
    pub fn status(self) -> u32 {
        match self {
            Self::Parameter | Self::Stale => 0xc000000d,
            Self::Access => 0xc0000022,
            Self::Directory => 0xc00000ba,
            Self::NotDirectory => 0xc0000103,
            Self::Capacity => 0xc000009a,
            Self::Full => 0xc000007f,
            Self::Sharing => 0xc0000043,
            Self::Unsupported => 0xc00000bb,
            Self::Io => 0xc0000185,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Completion {
    pub status: u32,
    pub bytes: usize,
}
#[derive(Debug)]
pub struct FileDescription<'a> {
    id: u64,
    node: Node<'a>,
    access: u32,
    allowed: u32,
    share: u8,
    // FileBasicInformation time suppression follows the open description,
    // including duplicates, and never becomes part of the on-disk record.
    suppressed_times: [bool; 4],
    options: u32,
    position: u64,
    scan: Option<super::directory::Scan>,
    // For a multi-link immutable file, retain the selected link name
    // separately from the shared node. Writable names remain live.
    link_name: [u16; 512],
    link_units: usize,
}
#[derive(Debug)]
pub struct ReadPlan<'a> {
    description: u64,
    node: Node<'a>,
    revision: u64,
    position: u64,
    offset: u64,
    count: usize,
    status: u32,
}
#[derive(Debug)]
pub struct WritePlan<'a> {
    description: u64,
    node: Node<'a>,
    revision: u64,
    position: u64,
    offset: u64,
    count: usize,
}
impl WritePlan<'_> {
    pub fn offset(&self) -> u64 {
        self.offset
    }
    pub fn bytes(&self) -> usize {
        self.count
    }
}
#[derive(Debug)]
pub struct DirectoryPlan {
    description: u64,
    before: Option<super::directory::Scan>,
    after: super::directory::Scan,
    completed: Completion,
}
impl DirectoryPlan {
    pub fn completion(&self) -> Completion {
        self.completed
    }
}
impl ReadPlan<'_> {
    pub fn bytes(&self) -> usize {
        self.count
    }
    pub fn offset(&self) -> u64 {
        self.offset
    }
    pub fn copy_window<const N: usize>(
        &self,
        volume: &Volume<'_, N>,
        offset: usize,
        output: &mut [u8],
    ) -> Result<usize, FileError> {
        if volume
            .info(self.node)
            .map_err(|_| FileError::Stale)?
            .revision
            != self.revision
        {
            return Err(FileError::Stale);
        }
        let count = output.len().min(self.count.saturating_sub(offset));
        if count == 0 {
            return Ok(0);
        }
        let actual = volume
            .read_at(self.node, self.offset + offset as u64, &mut output[..count])
            .map_err(|_| FileError::Directory)?;
        if actual != count {
            return Err(FileError::Stale);
        }
        Ok(count)
    }
}
impl Secured for FileDescription<'_> {
    fn descriptor(&self) -> Descriptor<'_> {
        FILE_DESCRIPTOR
    }
    fn mapping(&self) -> GenericMapping {
        MAPPING
    }
    fn valid_access(&self) -> u32 {
        self.allowed
    }
}
impl<'a> FileDescription<'a> {
    /// Access a new open may hold. Immutable media allow only reading. The
    /// read-only attribute withholds writing and appending file data, as in
    /// Windows; deletion, renaming and attribute changes stay possible.
    pub fn grantable(kind: Kind, writable: bool, read_only: bool) -> u32 {
        if !writable {
            READ_ONLY
        } else if read_only && kind == Kind::File {
            MAPPING.all & !6
        } else {
            MAPPING.all
        }
    }
    /// File and socket descriptions share a completion namespace.
    /// The upper half is reserved for channel endpoints.
    pub fn next_io_id() -> Result<u64, FileError> {
        NEXT_DESCRIPTION
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 1 << 63).then(|| n + 1)
            })
            .map_err(|_| FileError::Capacity)
    }

    /// Startup DLLs are already retained and mapped before the first
    /// thread runs. Recheck the file grant without opening another reader.
    /// All volume files currently share one descriptor and allow at least
    /// read/execute at the media level.
    pub fn permits_image<const G: usize>(token: &Token<G>) -> bool {
        Self::admit(Kind::File, READ_ONLY, token, 0x21, 5, 0x40).is_ok()
    }
    pub fn admit<const G: usize>(
        kind: Kind,
        allowed: u32,
        token: &Token<G>,
        desired: u32,
        share: u32,
        options: u32,
    ) -> Result<u32, FileError> {
        if share & !7 != 0 || options & 0x41 == 0x41 || options & 0x30 == 0x30 {
            return Err(FileError::Parameter);
        }
        if options & !0x5071 != 0 || options & 0x1000 != 0 && kind != Kind::File {
            return Err(FileError::Unsupported);
        }
        let access = check_access(token, FILE_DESCRIPTOR, desired, MAPPING, allowed)
            .map_err(|_| FileError::Access)?
            .mask();
        if options & 0x1000 != 0 && access & 0x10000 == 0 {
            return Err(FileError::Parameter);
        }
        if options & 0x30 != 0 && access & 0x100000 == 0 {
            return Err(FileError::Parameter);
        }
        if kind == Kind::Directory && options & 0x40 != 0 {
            return Err(FileError::Directory);
        }
        if kind == Kind::File && options & 1 != 0 {
            return Err(FileError::NotDirectory);
        }
        Ok(access)
    }
    pub fn new<const G: usize, const N: usize>(
        volume: &Volume<'a, N>,
        node: Node<'a>,
        token: &Token<G>,
        desired: u32,
        share: u32,
        options: u32,
    ) -> Result<Self, FileError> {
        Self::for_open(volume, node, token, desired, share, options, false)
    }
    /// Only the creating description may request data writes before the
    /// new file's read-only attribute takes effect. Media rights still apply.
    pub fn for_open<const G: usize, const N: usize>(
        volume: &Volume<'a, N>,
        node: Node<'a>,
        token: &Token<G>,
        desired: u32,
        share: u32,
        options: u32,
        created: bool,
    ) -> Result<Self, FileError> {
        let info = volume.info(node).map_err(|_| FileError::Stale)?;
        if info.deleted {
            return Err(FileError::Stale);
        }
        let allowed = Self::grantable(node.kind(), info.writable, info.read_only && !created);
        let access = Self::admit(node.kind(), allowed, token, desired, share, options)?;
        if info.images != 0 && access & 6 != 0 {
            return Err(FileError::Sharing);
        }
        let id = Self::next_io_id()?;
        Ok(Self {
            id,
            node,
            access,
            allowed,
            share: share as u8,
            suppressed_times: [false; 4],
            // Validate delete access above but defer cleanup until publication.
            options: options & !0x1000,
            position: 0,
            scan: None,
            link_name: [0; 512],
            link_units: 0,
        })
    }
    pub fn with_link_name(mut self, name: &[u16]) -> Result<Self, FileError> {
        if name.is_empty()
            || name.len() > self.link_name.len()
            || name.first() != Some(&92)
            || name.contains(&0)
        {
            return Err(FileError::Parameter);
        }
        self.link_name[..name.len()].copy_from_slice(name);
        self.link_units = name.len();
        Ok(self)
    }
    pub fn link_name(&self) -> Option<&[u16]> {
        (self.link_units != 0).then_some(&self.link_name[..self.link_units])
    }
    /// Duplicated handles refer to the same open description.
    pub fn description_id(&self) -> u64 {
        self.id
    }
    pub fn node(&self) -> Node<'a> {
        self.node
    }
    pub fn prepare_directory<const N: usize>(
        &self,
        volume: &super::Volume<'a, N>,
        class: super::directory::Class,
        flags: u32,
        pattern: Option<&[u16]>,
        output: &mut [u8],
    ) -> Result<DirectoryPlan, FileError> {
        self.prepare_directory_with(class, flags, pattern, output, |cursor| {
            super::directory::Item::namespace_with_short(volume, self.node, cursor, |_| Ok([0; 12]))
        })
    }
    pub fn prepare_directory_with(
        &self,
        class: super::directory::Class,
        flags: u32,
        pattern: Option<&[u16]>,
        output: &mut [u8],
        next: impl FnMut(usize) -> Result<Option<super::directory::Item>, FileError>,
    ) -> Result<DirectoryPlan, FileError> {
        if self.node.kind() != Kind::Directory {
            return Err(FileError::NotDirectory);
        }
        if self.access & 1 == 0 {
            return Err(FileError::Access);
        }
        let mut scan = match self.scan {
            Some(scan) => scan,
            None => super::directory::Scan::new(pattern)?,
        };
        let completed = scan.query(class, flags, output, next)?;
        Ok(DirectoryPlan {
            description: self.id,
            before: self.scan,
            after: scan,
            completed,
        })
    }
    pub fn complete_directory(&mut self, plan: DirectoryPlan) -> Result<Completion, FileError> {
        if plan.description != self.id || plan.before != self.scan {
            return Err(FileError::Stale);
        }
        self.scan = Some(plan.after);
        Ok(plan.completed)
    }
    pub fn access(&self) -> u32 {
        self.access
    }
    pub fn set_time_updates(&mut self, times: [i64; 4]) {
        for (suppressed, value) in self.suppressed_times.iter_mut().zip(times) {
            match value {
                -1 => *suppressed = true,
                -2 => *suppressed = false,
                _ => {}
            }
        }
    }
    pub fn written_basic(&self, mut basic: super::Basic, now: i64) -> super::Basic {
        for index in [2, 3] {
            if !self.suppressed_times[index] {
                basic.times[index] = now;
            }
        }
        basic.mark_archived();
        basic
    }
    /// Arm deletion only after the open and any initial overwrite succeed.
    pub fn arm_delete_on_close(&mut self) {
        self.options |= 0x1000;
    }
    pub fn options(&self) -> u32 {
        self.options
    }
    /// NT share accounting covers only opens with read, write or delete
    /// access: any other open neither needs nor grants sharing.
    pub fn compatible(&self, other: &Self) -> bool {
        const DATA: u32 = 0x21 | 6 | 0x10000;
        if !self.node.same_file(other.node) || self.access & DATA == 0 || other.access & DATA == 0 {
            return true;
        }
        (self.access & 0x21 == 0 || other.share & 1 != 0)
            && (other.access & 0x21 == 0 || self.share & 1 != 0)
            && (self.access & 6 == 0 || other.share & 2 != 0)
            && (other.access & 6 == 0 || self.share & 2 != 0)
            && (self.access & 0x10000 == 0 || other.share & 4 != 0)
            && (other.access & 0x10000 == 0 || self.share & 4 != 0)
    }
    pub fn position(&self) -> Result<u64, FileError> {
        if self.node.kind() != Kind::File {
            return Err(FileError::Directory);
        }
        if self.options & 0x30 == 0 {
            return Err(FileError::Parameter);
        }
        Ok(self.position)
    }
    pub fn set_position(&mut self, position: u64) -> Result<(), FileError> {
        self.position()?;
        if position > i64::MAX as u64 {
            return Err(FileError::Parameter);
        }
        self.position = position;
        Ok(())
    }
    pub fn prepare_read<const N: usize>(
        &self,
        volume: &Volume<'a, N>,
        offset: Option<u64>,
        requested: usize,
    ) -> Result<ReadPlan<'a>, FileError> {
        if self.node.kind() != Kind::File {
            return Err(FileError::Directory);
        }
        if self.access & 1 == 0 {
            return Err(FileError::Access);
        }
        let offset = match offset {
            Some(offset) => offset,
            None => self.position()?,
        };
        let info = volume.info(self.node).map_err(|_| FileError::Stale)?;
        let length = info.length.ok_or(FileError::Directory)?;
        let count = length.saturating_sub(offset).min(requested as u64) as usize;
        if offset
            .checked_add(count as u64)
            .is_none_or(|end| end > i64::MAX as u64)
        {
            return Err(FileError::Parameter);
        }
        Ok(ReadPlan {
            description: self.id,
            node: self.node,
            revision: info.revision,
            position: self.position,
            offset,
            count,
            status: if count == 0 && requested != 0 {
                0xc0000011
            } else {
                0
            },
        })
    }
    pub fn complete_read<const N: usize>(
        &mut self,
        volume: &Volume<'a, N>,
        plan: ReadPlan<'_>,
    ) -> Result<Completion, FileError> {
        if plan.description != self.id
            || plan.position != self.position
            || !plan.node.same_file(self.node)
            || volume
                .info(self.node)
                .map_err(|_| FileError::Stale)?
                .revision
                != plan.revision
        {
            return Err(FileError::Stale);
        }
        if plan.count != 0 && self.options & 0x30 != 0 {
            self.position = plan.offset + plan.count as u64;
        }
        Ok(Completion {
            status: plan.status,
            bytes: plan.count,
        })
    }
    pub fn prepare_write<const N: usize>(
        &self,
        volume: &Volume<'a, N>,
        granted: u32,
        offset: Option<u64>,
        append: bool,
        count: usize,
    ) -> Result<WritePlan<'a>, FileError> {
        if self.node.kind() != Kind::File {
            return Err(FileError::Directory);
        }
        if granted & !self.access != 0 || granted & 6 == 0 {
            return Err(FileError::Access);
        }
        let info = volume.info(self.node).map_err(|_| FileError::Stale)?;
        if !info.writable {
            return Err(FileError::Access);
        }
        if count != 0 && info.images != 0 {
            return Err(FileError::Sharing);
        }
        let offset = if append || granted & 2 == 0 {
            info.length.unwrap()
        } else {
            match offset {
                Some(at) => at,
                None => self.position()?,
            }
        };
        let end = offset
            .checked_add(count as u64)
            .filter(|end| *end <= i64::MAX as u64)
            .ok_or(FileError::Parameter)?;
        if count != 0 && end > volume.capacity(self.node).map_err(|_| FileError::Access)? as u64 {
            return Err(FileError::Full);
        }
        if count != 0 {
            info.revision.checked_add(1).ok_or(FileError::Capacity)?;
        }
        Ok(WritePlan {
            description: self.id,
            node: self.node,
            revision: info.revision,
            position: self.position,
            offset,
            count,
        })
    }
    pub fn complete_write<const N: usize>(
        &mut self,
        volume: &Volume<'a, N>,
        plan: WritePlan<'a>,
    ) -> Result<Completion, FileError> {
        let expected = plan.revision + u64::from(plan.count != 0);
        if plan.description != self.id
            || plan.position != self.position
            || !plan.node.same_file(self.node)
            || volume
                .info(self.node)
                .map_err(|_| FileError::Stale)?
                .revision
                != expected
        {
            return Err(FileError::Stale);
        }
        if plan.count != 0 && self.options & 0x30 != 0 {
            self.position = plan.offset + plan.count as u64;
        }
        Ok(Completion {
            status: 0,
            bytes: plan.count,
        })
    }
    pub fn standard_information<const N: usize>(
        &self,
        volume: &Volume<'a, N>,
    ) -> Result<[u8; 24], FileError> {
        let mut output = [0; 24];
        let info = volume.info(self.node).map_err(|_| FileError::Stale)?;
        let length = info.length.unwrap_or(0);
        let allocation = volume
            .capacity(self.node)
            .map(|n| n as u64)
            .unwrap_or(length);
        output[..8].copy_from_slice(&allocation.to_le_bytes());
        output[8..16].copy_from_slice(&length.to_le_bytes());
        output[16..20].copy_from_slice(&info.links.to_le_bytes());
        output[20] = u8::from(info.deleted);
        output[21] = u8::from(self.node.kind() == Kind::Directory);
        Ok(output)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        io::{Basic, Volume},
        objects::{HandleFlags, HandleTable, ObjectStore},
    };
    const ROOT: [u16; 2] = [92, 86];
    #[test]
    fn file_acl_and_media_both_limit_the_grant() {
        let system = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let other = Token::<0>::new(Sid::single(5, 19), 0, 1);
        let open = |token, allowed, desired| {
            FileDescription::admit(Kind::File, allowed, token, desired, 7, 0)
        };
        assert_eq!(open(&system, MAPPING.all, MAPPING.all), Ok(MAPPING.all));
        assert_eq!(open(&other, MAPPING.all, 1), Err(FileError::Access));
        assert_eq!(open(&system, READ_ONLY, 2), Err(FileError::Access));
        assert_eq!(open(&system, READ_ONLY, 0x02000000), Ok(READ_ONLY));
    }
    #[test]
    fn startup_images_require_both_token_grants() {
        let creator = Token::<1>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let limited = creator
            .restrict(&[], &[Sid::LOCAL_SYSTEM], u64::MAX)
            .unwrap();
        let other = creator.restrict(&[], &[Sid::WORLD], 0).unwrap();
        let denied = creator.restrict(&[Sid::LOCAL_SYSTEM], &[], 0).unwrap();
        assert!(FileDescription::permits_image(&creator));
        assert!(FileDescription::permits_image(&limited));
        assert!(!FileDescription::permits_image(&other));
        assert!(!FileDescription::permits_image(&denied));
    }
    const PATH: [u16; 4] = [92, 86, 92, 65];
    #[test]
    fn image_views_exclude_writers_and_deletion_without_holding_reader_sharing() {
        use crate::io::{Buffers, Error};
        let mut name = [0; 32];
        let mut data = [0; 16];
        let mut volume = Volume::<2>::new(&ROOT).unwrap();
        volume
            .donate(Buffers {
                name: &mut name,
                data: &mut data,
            })
            .unwrap();
        let node = volume
            .install_owned(
                &PATH,
                Kind::File,
                Basic {
                    times: [0; 4],
                    attributes: 0,
                },
                &[1, 2, 3],
                None,
            )
            .unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let image = FileDescription::new(&volume, node, &token, 0x21, 5, 0x40).unwrap();
        let reader = FileDescription::new(&volume, node, &token, 0x80000000, 0, 0x40).unwrap();
        let shared = FileDescription::new(&volume, node, &token, 0x80000000, 7, 0x40).unwrap();
        let writer = FileDescription::new(&volume, node, &token, 0x40000000, 7, 0x40).unwrap();
        assert!(!image.compatible(&reader));
        assert!(!image.compatible(&writer));
        assert!(image.compatible(&shared));
        volume.retain_image(node).unwrap();
        volume.retain_image(node).unwrap();
        assert_eq!(
            writer
                .prepare_write(&volume, 2, Some(0), false, 1)
                .unwrap_err(),
            FileError::Sharing
        );
        assert_eq!(volume.info(node).unwrap().images, 2);
        assert!(FileDescription::new(&volume, node, &token, 0x80000000, 0, 0x40).is_ok());
        assert_eq!(
            FileDescription::new(&volume, node, &token, 0x40000000, 7, 0x40).unwrap_err(),
            FileError::Sharing
        );
        assert_eq!(volume.write_at(node, 0, &[9], 1), Err(Error::Busy));
        assert_eq!(volume.set_len(node, 0, 1), Err(Error::Busy));
        assert_eq!(volume.delete(node), Err(Error::Image));
        assert_eq!(volume.data(node).unwrap(), &[1, 2, 3]);
        volume.release_image(node).unwrap();
        assert_eq!(volume.delete(node), Err(Error::Image));
        volume.release_image(node).unwrap();
        let lease = volume.retain_section(node, true).unwrap();
        let plan = writer.prepare_write(&volume, 2, Some(0), false, 1).unwrap();
        assert_eq!(plan.offset(), 0);
        // The raw volume update remains forbidden: mapped writes must go
        // through a cache-aware owner after normal handle admission.
        assert_eq!(volume.write_at(node, 0, &[9], 1), Err(Error::Busy));
        volume.release_section(lease).unwrap();
        assert!(FileDescription::new(&volume, node, &token, 0x40000000, 0, 0x40).is_ok());
        volume.write_at(node, 0, &[9], 1).unwrap();
        volume.delete(node).unwrap();
        assert_eq!(volume.info(node).unwrap_err(), Error::Foreign);
    }
    #[test]
    fn duplicates_share_one_cursor_independent_opens_and_stale_plans_do_not() {
        let mut volume = Volume::<2>::new(&ROOT).unwrap();
        volume
            .add_file(
                &PATH,
                &[1, 2, 3, 4],
                Basic {
                    times: [0; 4],
                    attributes: 0x21,
                },
            )
            .unwrap();
        let node = volume.lookup(None, &PATH, true).unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let file = FileDescription::new(&volume, node, &token, 0x120089, 7, 0x60).unwrap();
        let other = FileDescription::new(&volume, node, &token, 0x120089, 7, 0x60).unwrap();
        let mut objects = ObjectStore::<_, 2>::new().unwrap();
        let owner = objects.create(file).unwrap();
        let mut first = HandleTable::<2>::new();
        let mut second = HandleTable::<2>::new();
        let handle = first
            .open(
                &mut objects,
                &owner,
                &token,
                0x120089,
                HandleFlags::default(),
            )
            .unwrap();
        let duplicate = first
            .duplicate_into(
                &mut second,
                &mut objects,
                handle,
                0x120089,
                HandleFlags::default(),
            )
            .unwrap();
        objects.release(owner).unwrap();
        let reference = first.reference(handle, 1).unwrap();
        let plan = objects
            .inspect(reference)
            .unwrap()
            .prepare_read(&volume, None, 2)
            .unwrap();
        let mut bytes = [0xa5; 4];
        assert_eq!(plan.copy_window(&volume, 0, &mut bytes), Ok(2));
        assert_eq!(bytes, [1, 2, 0xa5, 0xa5]);
        assert_eq!(
            objects
                .inspect_mut(reference)
                .unwrap()
                .complete_read(&volume, plan),
            Ok(Completion {
                status: 0,
                bytes: 2
            })
        );
        assert_eq!(
            objects
                .inspect(second.reference(duplicate, 1).unwrap())
                .unwrap()
                .position(),
            Ok(2)
        );
        assert_eq!(other.position(), Ok(0));
        let stale = objects
            .inspect(reference)
            .unwrap()
            .prepare_read(&volume, None, 1)
            .unwrap();
        objects
            .inspect_mut(reference)
            .unwrap()
            .set_position(3)
            .unwrap();
        assert_eq!(
            objects
                .inspect_mut(reference)
                .unwrap()
                .complete_read(&volume, stale),
            Err(FileError::Stale)
        );
        first.close(&mut objects, handle).unwrap();
        assert!(second.close(&mut objects, duplicate).unwrap().is_some());
        assert_eq!(objects.statistics().references, 0);
    }
    #[test]
    fn opens_without_data_or_delete_access_stay_outside_sharing() {
        let mut name = [0; 32];
        let mut data = [0; 16];
        let mut volume = Volume::<2>::new(&ROOT).unwrap();
        volume
            .donate(crate::io::Buffers {
                name: &mut name,
                data: &mut data,
            })
            .unwrap();
        let node = volume
            .install_owned(
                &PATH,
                Kind::File,
                Basic {
                    times: [0; 4],
                    attributes: 0x20,
                },
                &[1],
                None,
            )
            .unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let observer = FileDescription::new(&volume, node, &token, 0x100080, 0, 0x60).unwrap();
        let deleter = FileDescription::new(&volume, node, &token, 0x110000, 0, 0x60).unwrap();
        let writer = FileDescription::new(&volume, node, &token, 0x40000000, 0, 0x60).unwrap();
        let reader = FileDescription::new(&volume, node, &token, 0x80000000, 3, 0x60).unwrap();
        for open in [&deleter, &writer, &reader] {
            assert!(observer.compatible(open));
            assert!(open.compatible(&observer));
        }
        assert!(!deleter.compatible(&reader));
        assert!(!reader.compatible(&deleter));
        assert!(!writer.compatible(&reader));
    }
    #[test]
    fn read_only_attribute_limits_later_opens_and_delete_without_revoking_a_writer() {
        let mut name = [0; 32];
        let mut data = [0; 16];
        let mut volume = Volume::<2>::new(&ROOT).unwrap();
        volume
            .donate(crate::io::Buffers {
                name: &mut name,
                data: &mut data,
            })
            .unwrap();
        let mut basic = Basic {
            times: [0; 4],
            attributes: 0x21,
        };
        let node = volume
            .install_owned(&PATH, Kind::File, basic, &[], None)
            .unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let creator =
            FileDescription::for_open(&volume, node, &token, 0x40000000, 7, 0x60, true).unwrap();
        for access in [2, 4, 0x40000000] {
            assert_eq!(
                FileDescription::new(&volume, node, &token, access | 0x100000, 7, 0x60)
                    .unwrap_err(),
                FileError::Access
            );
        }
        assert!(creator.prepare_write(&volume, 2, None, false, 1).is_ok());
        assert!(FileDescription::new(&volume, node, &token, 0x110100, 7, 0x60).is_ok());
        assert_eq!(volume.delete(node), Err(crate::io::Error::CannotDelete));
        basic.attributes = 0x80;
        volume.set_basic(node, basic).unwrap();
        let writer = FileDescription::new(&volume, node, &token, 0x40000000, 7, 0x60).unwrap();
        basic.attributes = 1;
        volume.set_basic(node, basic).unwrap();
        assert!(writer.prepare_write(&volume, 2, None, false, 1).is_ok());
    }
    #[test]
    fn sharing_zero_reads_eof_and_readonly_grants_preserve_actual_state() {
        let mut volume = Volume::<2>::new(&ROOT).unwrap();
        volume
            .add_file(
                &PATH,
                &[1, 2],
                Basic {
                    times: [0; 4],
                    attributes: 0x21,
                },
            )
            .unwrap();
        let node = volume.lookup(None, &PATH, true).unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        assert_eq!(
            FileDescription::new(&volume, node, &token, 0x40000000, 7, 0x60).unwrap_err(),
            FileError::Access
        );
        let mut file = FileDescription::new(&volume, node, &token, 0x120089, 0, 0x60).unwrap();
        let other = FileDescription::new(&volume, node, &token, 0x120089, 7, 0x60).unwrap();
        assert!(!file.compatible(&other));
        let zero = file.prepare_read(&volume, Some(1), 0).unwrap();
        assert_eq!(
            file.complete_read(&volume, zero),
            Ok(Completion {
                status: 0,
                bytes: 0
            })
        );
        assert_eq!(file.position(), Ok(0));
        file.set_position(2).unwrap();
        let eof = file.prepare_read(&volume, None, 10).unwrap();
        assert_eq!(
            file.complete_read(&volume, eof),
            Ok(Completion {
                status: 0xc0000011,
                bytes: 0
            })
        );
        assert_eq!(file.position(), Ok(2));
    }
    #[test]
    fn changed_data_rejects_staged_reads_and_queries_observe_current_size() {
        let mut name = [0; 16];
        let mut data = [0; 16];
        let mut volume = Volume::<2>::new(&ROOT).unwrap();
        volume
            .donate(crate::io::Buffers {
                name: &mut name,
                data: &mut data,
            })
            .unwrap();
        let node = volume
            .install_owned(
                &PATH,
                Kind::File,
                Basic {
                    times: [0; 4],
                    attributes: 0,
                },
                &[1, 2],
                None,
            )
            .unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let mut file = FileDescription::new(&volume, node, &token, 0x120089, 7, 0x60).unwrap();
        let plan = file.prepare_read(&volume, None, 2).unwrap();
        volume.write_at(node, 2, &[3], 1).unwrap();
        let mut output = [0xa5; 2];
        assert_eq!(
            plan.copy_window(&volume, 0, &mut output),
            Err(FileError::Stale)
        );
        assert_eq!(output, [0xa5; 2]);
        assert_eq!(file.complete_read(&volume, plan), Err(FileError::Stale));
        assert_eq!(file.position(), Ok(0));
        let info = file.standard_information(&volume).unwrap();
        assert_eq!(u64::from_le_bytes(info[8..16].try_into().unwrap()), 3);
        let plan = file.prepare_read(&volume, None, 3).unwrap();
        assert_eq!(plan.copy_window(&volume, 0, &mut output), Ok(2));
        assert_eq!(output, [1, 2]);
        assert_eq!(file.complete_read(&volume, plan).unwrap().bytes, 3);
    }
    #[test]
    fn write_admission_uses_the_actual_handle_grant_and_append_only_offsets() {
        let mut name = [0; 16];
        let mut bytes = [0; 16];
        let mut volume = Volume::<2>::new(&ROOT).unwrap();
        volume
            .donate(crate::io::Buffers {
                name: &mut name,
                data: &mut bytes,
            })
            .unwrap();
        let node = volume
            .install_owned(
                &PATH,
                Kind::File,
                Basic {
                    times: [0; 4],
                    attributes: 0,
                },
                &[1, 2],
                None,
            )
            .unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let mut file = FileDescription::new(&volume, node, &token, 0xc0000000, 7, 0x60).unwrap();
        assert_eq!(
            file.prepare_write(&volume, 1, Some(0), false, 1)
                .unwrap_err(),
            FileError::Access
        );
        let plan = file.prepare_write(&volume, 4, Some(0), false, 1).unwrap();
        assert_eq!(plan.offset(), 2);
        volume.write_at(node, plan.offset(), &[3], 1).unwrap();
        file.complete_write(&volume, plan).unwrap();
        assert_eq!(file.position(), Ok(3));
        assert_eq!(volume.data(node).unwrap(), &[1, 2, 3]);
        assert_eq!(
            file.prepare_write(&volume, 2, Some(16), false, 1)
                .unwrap_err(),
            FileError::Full
        );
        let stale = file.prepare_write(&volume, 2, Some(0), false, 1).unwrap();
        file.set_position(0).unwrap();
        volume.write_at(node, 0, &[8], 2).unwrap();
        assert_eq!(file.complete_write(&volume, stale), Err(FileError::Stale));
    }
}
