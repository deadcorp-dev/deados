//! Captured access policy for local pipe instances. The server creating a
//! name receives its handle directly. Adding instances and connecting clients
//! require grants against that name's original descriptor.
use super::*;
const UNSUPPORTED: u32 = 0xc00000bb;
const FILE_RIGHTS: GenericMapping = GenericMapping {
    read: 0x120089,
    write: 0x120116,
    execute: 0x1200a0,
    all: 0x1f01ff,
};
#[derive(Clone, Copy)]
pub(super) struct PipeAcl {
    bytes: [u8; 512],
    len: usize,
}
impl PipeAcl {
    /// The list of a pipe whose creator gives none. Without a descriptor
    /// everyone may also read.
    fn default(owner: Sid, readable: bool) -> Self {
        let mut bytes = [0; 512];
        let entries = [
            (Sid::LOCAL_SYSTEM, GENERIC_ALL),
            (Sid::ADMINISTRATORS, GENERIC_ALL),
            (owner, GENERIC_ALL),
            (Sid::WORLD, GENERIC_READ),
            (Sid::single(5, 7), GENERIC_READ), // ANONYMOUS LOGON
        ];
        let len = deados_kernel::security::write_allow_list(
            &mut bytes,
            if readable { &entries } else { &entries[..3] },
        );
        Self { bytes, len }
    }
    pub(super) fn check(
        policy: Option<&Self>,
        level: u32,
        world: &World,
        slot: usize,
        owner: Sid,
        access: u32,
    ) -> Result<(), u32> {
        let descriptor = Descriptor {
            owner,
            dacl: policy.map(|acl| &acl.bytes[..acl.len]),
        };
        deados_kernel::security::check_labeled_access(
            world.effective_token(slot),
            descriptor,
            access,
            FILE_RIGHTS,
            FILE_RIGHTS.all,
            level,
        )
        .map(|_| ())
        .map_err(|_| DENIED)
    }
    pub(super) fn capture(
        world: &World,
        slot: usize,
        address: u64,
        owner: Sid,
    ) -> Result<(Option<Self>, u32), u32> {
        let mut level = world.creator_level(slot);
        if address == 0 {
            return Ok((Some(Self::default(owner, true)), level));
        }
        let sd: [u32; 5] = world.read(slot, address).map_err(|_| FAULT)?;
        // Revision 1, self-relative, optional DACL and SACL. Default ownership.
        if sd[0] & !0x00140000 != 0x80000001 || sd[1] != 0 || sd[2] != 0 {
            return Err(UNSUPPORTED);
        }
        let part = |offset: u32| {
            if offset < 20 || offset % 4 != 0 {
                return Err(INVALID);
            }
            address.checked_add(u64::from(offset)).ok_or(FAULT)
        };
        if sd[0] & 0x100000 != 0 && sd[3] != 0 {
            // Support a single untrusted label with no mandatory policy bits.
            // It restricts no token. Any other policy needs integrity enforcement.
            let acl: [u32; 7] = world.read(slot, part(sd[3])?).map_err(|_| FAULT)?;
            if acl != [0x1c0002, 1, 0x140011, 0, 0x101, 0x10000000, 0] {
                return Err(UNSUPPORTED);
            }
            level = 0;
        }
        if sd[0] & 0x40000 == 0 {
            return Ok((Some(Self::default(owner, false)), level));
        }
        if sd[4] == 0 {
            return Ok((None, level));
        }
        let acl = part(sd[4])?;
        let header: [u16; 4] = world.read(slot, acl).map_err(|_| FAULT)?;
        let len = usize::from(header[1]);
        let mut value = Self {
            bytes: [0; 512],
            len,
        };
        if len < 8 || len % 4 != 0 || len > value.bytes.len() {
            return Err(UNSUPPORTED);
        }
        world
            .capture_user(slot, acl, &mut value.bytes[..len])
            .map_err(|_| FAULT)?;
        Self::check(Some(&value), level, world, slot, owner, 0)?;
        Ok((Some(value), level))
    }
}
