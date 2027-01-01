//! Ordered ordinary allow/deny DACL evaluation, adapted from the existing
//! security owner. Unsupported ACE policies refuse before any grant is issued.
use super::{Error, Privilege, Sid, Token};
#[derive(Clone, Copy, Debug)]
pub struct GenericMapping {
    pub read: u32,
    pub write: u32,
    pub execute: u32,
    pub all: u32,
}
impl GenericMapping {
    pub fn map(self, mask: u32) -> u32 {
        let mut result = mask & 0x0fff_ffff;
        for (generic, specific) in [
            (0x80000000, self.read),
            (0x40000000, self.write),
            (0x20000000, self.execute),
            (0x10000000, self.all),
        ] {
            if mask & generic != 0 {
                result |= specific;
            }
        }
        result
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Descriptor<'a> {
    pub owner: Sid,
    pub dacl: Option<&'a [u8]>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Grant(u32);
impl Grant {
    pub fn mask(self) -> u32 {
        self.0
    }
}
struct Ace {
    sid: Sid,
    mask: u32,
    deny: bool,
    inherit_only: bool,
    next: usize,
}
fn ace(bytes: &[u8], at: usize) -> Result<Ace, Error> {
    let header = bytes.get(at..at + 8).ok_or(Error::InvalidAcl)?;
    let size = u16::from_le_bytes([header[2], header[3]]) as usize;
    if size < 16 || size & 3 != 0 {
        return Err(Error::InvalidAcl);
    }
    if header[0] > 1 {
        return Err(Error::UnsupportedPolicy);
    }
    let end = at.checked_add(size).ok_or(Error::InvalidAcl)?;
    let sid = Sid::from_bytes(bytes.get(at + 8..end).ok_or(Error::InvalidAcl)?)?;
    if sid == Sid::OWNER_RIGHTS && header[1] != 0 {
        return Err(Error::UnsupportedPolicy);
    }
    Ok(Ace {
        sid,
        mask: u32::from_le_bytes(header[4..8].try_into().map_err(|_| Error::InvalidAcl)?),
        deny: header[0] == 1,
        inherit_only: header[1] & 8 != 0,
        next: end,
    })
}
/// Write an access list of allow entries without inheritance flags and
/// return its length.
pub fn write_allow_list(out: &mut [u8], entries: &[(Sid, u32)]) -> usize {
    out[..8].copy_from_slice(&[2, 0, 0, 0, entries.len() as u8, 0, 0, 0]);
    let mut at = 8;
    for (sid, mask) in entries {
        let bytes = 8 + sid.bytes().len();
        out[at..at + 4].copy_from_slice(&[0, 0, bytes as u8, 0]);
        out[at + 4..at + 8].copy_from_slice(&mask.to_le_bytes());
        out[at + 8..at + bytes].copy_from_slice(sid.bytes());
        at += bytes;
    }
    out[2..4].copy_from_slice(&(at as u16).to_le_bytes());
    at
}
/// Validate the entire ordinary ACL before storing it or issuing a grant.
pub fn validate_dacl(acl: &[u8]) -> Result<u16, Error> {
    inspect_dacl(acl).map(|(count, _)| count)
}

// An applicable OWNER RIGHTS ACE replaces the owner's implicit grant,
// including when the ACE occurs after other trustees in the list.
fn inspect_dacl(acl: &[u8]) -> Result<(u16, bool), Error> {
    if acl.len() < 8
        || acl.len() % 4 != 0
        || !matches!(acl[0], 2 | 4)
        || u16::from_le_bytes([acl[2], acl[3]]) as usize != acl.len()
    {
        return Err(Error::InvalidAcl);
    }
    let count = u16::from_le_bytes([acl[4], acl[5]]);
    let mut at = 8;
    let mut owner_rights = false;
    for _ in 0..count {
        let entry = ace(acl, at)?;
        owner_rights |= entry.sid == Sid::OWNER_RIGHTS;
        at = entry.next;
    }
    Ok((count, owner_rights))
}

/// Extract the no-write-up threshold from a captured SACL containing
/// exactly one non-inheriting SYSTEM_MANDATORY_LABEL_ACE. Reject other
/// policy instead of treating an unrecognized SACL as unrestricted.
pub fn mandatory_write_level(acl: &[u8]) -> Result<u32, Error> {
    const LABEL_ACE: u8 = 0x11;
    const NO_WRITE_UP: u32 = 1;
    if acl.len() != 28
        || !matches!(acl[0], 2 | 4)
        || acl[1..8] != [0, 28, 0, 1, 0, 0, 0]
        || acl[8..12] != [LABEL_ACE, 0, 20, 0]
    {
        return Err(Error::UnsupportedPolicy);
    }
    let mask = u32::from_le_bytes(acl[12..16].try_into().unwrap());
    let sid = Sid::from_bytes(&acl[16..])?;
    let level = u32::from_le_bytes(acl[24..28].try_into().unwrap());
    if sid != Sid::single(16, level) || !matches!(level, 0 | 0x1000 | 0x2000 | 0x3000 | 0x4000) {
        return Err(Error::UnsupportedPolicy);
    }
    if mask != NO_WRITE_UP {
        return Err(Error::UnsupportedPolicy);
    }
    Ok(level)
}

pub fn check_access<const G: usize>(
    token: &Token<G>,
    descriptor: Descriptor<'_>,
    desired: u32,
    mapping: GenericMapping,
    valid: u32,
) -> Result<Grant, Error> {
    check_labeled_access(token, descriptor, desired, mapping, valid, 0x2000)
}

/// Mandatory label of an object. Every label denies writing from below its
/// level. Processes and threads also deny reading from below.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Label {
    pub level: u32,
    pub no_read_up: bool,
}
impl From<u32> for Label {
    fn from(level: u32) -> Self {
        Self {
            level,
            no_read_up: false,
        }
    }
}

/// Apply no-write-up before evaluating an object's ordinary ACL. A
/// threshold of zero imposes no mandatory restriction.
pub fn check_labeled_access<const G: usize>(
    token: &Token<G>,
    descriptor: Descriptor<'_>,
    desired: u32,
    mapping: GenericMapping,
    valid: u32,
    label: impl Into<Label>,
) -> Result<Grant, Error> {
    let label = label.into();
    let valid = if token.integrity() < label.level {
        let permitted = if label.no_read_up {
            mapping.execute & !(0x000f0000 | 0x01000000)
        } else {
            (mapping.read | mapping.execute) & !(0x000d0000 | 0x01000000)
        };
        if mapping.map(desired) & !(permitted | 0x02000000) != 0 {
            return Err(Error::AccessDenied);
        }
        valid & permitted
    } else {
        valid
    };
    let ordinary = evaluate(token, descriptor, desired, mapping, valid, false)?;
    if token.restrictions().next().is_none() {
        return Ok(ordinary);
    }
    let restricted = evaluate(token, descriptor, desired, mapping, valid, true)?;
    let granted = ordinary.0 & restricted.0;
    if granted == 0 && desired != 0 {
        return Err(Error::AccessDenied);
    }
    Ok(Grant(granted))
}

fn evaluate<const G: usize>(
    token: &Token<G>,
    descriptor: Descriptor<'_>,
    desired: u32,
    mapping: GenericMapping,
    valid: u32,
    restricted: bool,
) -> Result<Grant, Error> {
    let desired = mapping.map(desired);
    if desired & !(valid | 0x03000000) != 0 {
        return Err(Error::AccessDenied);
    }
    if desired & 0x01000000 != 0 && !token.privilege_enabled(Privilege::Security) {
        return Err(Error::PrivilegeNotHeld);
    }
    let required = desired & !0x02000000;
    let (count, owner_rights) = match descriptor.dacl {
        Some(acl) => inspect_dacl(acl)?,
        None => (0, false),
    };
    let owner = !restricted && token.owns(descriptor.owner);
    let mut granted = if owner && !owner_rights {
        0x60000 & valid
    } else {
        0
    };
    if !restricted && token.privilege_enabled(Privilege::TakeOwnership) {
        granted |= 0x80000 & valid;
    }
    granted |= required & 0x01000000;
    if let Some(acl) = descriptor.dacl {
        let mut denied = 0;
        let mut at = 8;
        for _ in 0..count {
            let entry = ace(acl, at)?;
            at = entry.next;
            let matches = if entry.sid == Sid::OWNER_RIGHTS {
                owner
            } else if restricted {
                token.restrictions().any(|sid| sid == entry.sid)
            } else {
                token.matches(entry.sid, entry.deny)
            };
            if entry.inherit_only || !matches {
                continue;
            }
            let mask = mapping.map(entry.mask) & valid;
            if entry.deny {
                denied |= mask & !granted;
            } else {
                granted |= mask & !denied;
            }
        }
    } else {
        granted |= valid;
    }
    if required & !granted != 0 || (desired & 0x02000000 != 0 && granted == 0) {
        return Err(Error::AccessDenied);
    }
    Ok(Grant(if desired & 0x02000000 != 0 {
        granted & (valid | (required & 0x01000000))
    } else {
        required
    }))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::security::GroupAttributes;
    use std::{vec, vec::Vec};
    #[test]
    fn allow_list_matches_the_ordinary_layout_and_grants_each_trustee() {
        let logon = Sid::logon(0x3e7);
        let mut bytes = [0xcc; 128];
        let used = write_allow_list(
            &mut bytes,
            &[(Sid::LOCAL_SYSTEM, 0x1000_0000), (logon, 0x8000_0000)],
        );
        assert_eq!(
            bytes[..used],
            acl(&[(0, Sid::LOCAL_SYSTEM, 0x1000_0000), (0, logon, 0x8000_0000)])
        );
        assert_eq!(validate_dacl(&bytes[..used]), Ok(2));
        assert!(bytes[used..].iter().all(|b| *b == 0xcc));
        let descriptor = Descriptor {
            owner: Sid::AUTHENTICATED_USERS,
            dacl: Some(&bytes[..used]),
        };
        let system = Token::<2>::new(Sid::LOCAL_SYSTEM, 0, 1);
        assert!(check_access(&system, descriptor, 7, MAP, 7).is_ok());
        // Neither the disabled user nor the null restriction is listed.
        let locked = system
            .restrict(&[Sid::LOCAL_SYSTEM], &[Sid::single(0, 0)], u64::MAX)
            .unwrap();
        for bit in [1, 2, 4] {
            assert_eq!(
                check_access(&locked, descriptor, bit, MAP, 7),
                Err(Error::AccessDenied)
            );
        }
    }
    fn acl(entries: &[(u8, Sid, u32)]) -> Vec<u8> {
        let mut bytes = vec![2, 0, 0, 0, entries.len() as u8, 0, 0, 0];
        for &(kind, sid, mask) in entries {
            bytes.extend([kind, 0]);
            bytes.extend(((8 + sid.bytes().len()) as u16).to_le_bytes());
            bytes.extend(mask.to_le_bytes());
            bytes.extend(sid.bytes());
        }
        let len = bytes.len() as u16;
        bytes[2..4].copy_from_slice(&len.to_le_bytes());
        bytes
    }
    const MAP: GenericMapping = GenericMapping {
        read: 1,
        write: 2,
        execute: 4,
        all: 7,
    };
    #[test]
    fn label_requires_a_complete_supported_sacl() {
        let low = [
            2, 0, 28, 0, 1, 0, 0, 0, // ACL
            0x11, 0, 20, 0, 1, 0, 0, 0, // No-write-up label
            1, 1, 0, 0, 0, 0, 0, 16, 0, 16, 0, 0, // S-1-16-4096
        ];
        assert_eq!(mandatory_write_level(&low), Ok(0x1000));
        for n in 0..low.len() {
            assert!(mandatory_write_level(&low[..n]).is_err());
        }
        for (at, value) in [
            (0, 1),
            (2, 24),
            (4, 2),
            (8, 2),
            (9, 8),
            (10, 16),
            (12, 0),
            (12, 3),
            (12, 5),
            (17, 2),
            (23, 5),
            (25, 255),
        ] {
            let mut invalid = low;
            invalid[at] = value;
            assert!(mandatory_write_level(&invalid).is_err());
        }
        let mut untrusted = low;
        untrusted[25] = 0;
        assert_eq!(mandatory_write_level(&untrusted), Ok(0));
    }

    #[test]
    fn integrity_precedes_ordinary_grants() {
        let original = Token::<2>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let mut token = original.restrict(&[], &[], 0).unwrap();
        token.lower_integrity(0x1000).unwrap();
        assert_eq!(token.lower_integrity(0x2000), Err(Error::AccessDenied));
        let sd = Descriptor {
            owner: Sid::LOCAL_SYSTEM,
            dacl: None,
        };
        assert_eq!(
            check_access(&token, sd, 2, MAP, 7),
            Err(Error::AccessDenied)
        );
        assert_eq!(
            check_access(&token, sd, 0x02000000, MAP, 7).unwrap().mask(),
            5
        );
        assert!(check_access(&original, sd, 2, MAP, 7).is_ok());
        assert!(check_labeled_access(&token, sd, 2, MAP, 7, 0x1000).is_ok());
        assert_eq!(
            check_labeled_access(&token, sd, 2, MAP, 7, 0x3000),
            Err(Error::AccessDenied)
        );
        // Process rights: a low token keeps only terminate, limited query
        // and synchronize on a medium process.
        let process = GenericMapping {
            read: 0x20410,
            write: 0x20bea,
            execute: 0x121001,
            all: 0x1fffff,
        };
        let label = Label {
            level: 0x2000,
            no_read_up: true,
        };
        for bit in (0..21).map(|bit| 1 << bit) {
            assert_eq!(
                check_labeled_access(&token, sd, bit, process, 0x1fffff, label).is_ok(),
                bit & 0x101001 != 0,
                "{bit:#x}"
            );
        }
    }
    #[test]
    fn restrictions_intersect_grants_and_cannot_restore_privileges() {
        let mut original = Token::<2>::new(Sid::LOCAL_SYSTEM, 0, 1);
        original.set_privilege(Privilege::Shutdown, true);
        let mut restricted = original.restrict(&[], &[Sid::WORLD], u64::MAX).unwrap();
        assert_eq!(
            restricted.adjust_privilege(Privilege::Shutdown, true),
            Err(Error::PrivilegeNotHeld)
        );
        assert!(original.privilege_enabled(Privilege::Shutdown));
        let list = acl(&[(0, Sid::LOCAL_SYSTEM, 3), (0, Sid::WORLD, 5)]);
        let sd = Descriptor {
            owner: Sid::AUTHENTICATED_USERS,
            dacl: Some(&list),
        };
        assert_eq!(
            check_access(&restricted, sd, 0x02000000, MAP, 7)
                .unwrap()
                .mask(),
            1
        );
        assert!(check_access(&restricted, sd, 1, MAP, 7).is_ok());
        for bit in [2, 4] {
            assert_eq!(
                check_access(&restricted, sd, bit, MAP, 7),
                Err(Error::AccessDenied)
            );
        }
        assert!(restricted.restrict(&[], &[Sid::ADMINISTRATORS], 0).is_err());
        let denied = restricted.restrict(&[Sid::LOCAL_SYSTEM], &[], 0).unwrap();
        assert!(!denied.is_member(Sid::LOCAL_SYSTEM));
        assert_eq!(
            check_access(&denied, sd, 1, MAP, 7),
            Err(Error::AccessDenied)
        );
    }

    #[test]
    fn deny_only_groups_cannot_grant_and_ordered_denies_are_retained() {
        let mut token = Token::<2>::new(Sid::LOCAL_SYSTEM, 0, 1);
        token
            .add_group(Sid::WORLD, GroupAttributes::DENY_ONLY)
            .unwrap();
        let deny = acl(&[(1, Sid::WORLD, 2), (0, Sid::LOCAL_SYSTEM, 7)]);
        let sd = Descriptor {
            owner: Sid::AUTHENTICATED_USERS,
            dacl: Some(&deny),
        };
        assert_eq!(
            check_access(&token, sd, 2, MAP, 7),
            Err(Error::AccessDenied)
        );
        assert_eq!(
            check_access(&token, sd, 0x02000000, MAP, 7).unwrap().mask(),
            5
        );
        let allow = acl(&[(0, Sid::WORLD, 7)]);
        assert_eq!(
            check_access(
                &token,
                Descriptor {
                    dacl: Some(&allow),
                    ..sd
                },
                1,
                MAP,
                7
            ),
            Err(Error::AccessDenied)
        );
    }
    #[test]
    fn owner_rights_replace_implicit_access_only_for_the_owner() {
        let subject = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let list = acl(&[(0, Sid::LOCAL_SYSTEM, 1), (0, Sid::OWNER_RIGHTS, 2)]);
        let mut sd = Descriptor {
            owner: Sid::LOCAL_SYSTEM,
            dacl: Some(&list),
        };
        let maximum = |token, descriptor| {
            check_access(token, descriptor, 0x02000000, MAP, 0x60007).map(Grant::mask)
        };
        assert_eq!(maximum(&subject, sd), Ok(3));
        sd.owner = Sid::AUTHENTICATED_USERS;
        assert_eq!(maximum(&subject, sd), Ok(1));
        sd.owner = Sid::LOCAL_SYSTEM;
        let deny = acl(&[(1, Sid::OWNER_RIGHTS, 2), (0, Sid::LOCAL_SYSTEM, 7)]);
        sd.dacl = Some(&deny);
        assert_eq!(maximum(&subject, sd), Ok(5));
        sd.dacl = Some(&list);
        let restricted = subject.restrict(&[], &[Sid::WORLD], 0).unwrap();
        assert_eq!(maximum(&restricted, sd), Err(Error::AccessDenied));
        let ordinary = acl(&[(0, Sid::LOCAL_SYSTEM, 1)]);
        sd.dacl = Some(&ordinary);
        assert_eq!(maximum(&subject, sd), Ok(0x60001));
        let mut inherited = acl(&[(0, Sid::OWNER_RIGHTS, 7)]);
        inherited[9] = 8;
        assert_eq!(validate_dacl(&inherited), Err(Error::UnsupportedPolicy));
    }

    #[test]
    fn null_and_empty_dacls_and_privileged_rights_remain_distinct() {
        let mut token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let sd = Descriptor {
            owner: Sid::WORLD,
            dacl: None,
        };
        assert_eq!(
            check_access(&token, sd, 0x80000000, MAP, 7).unwrap().mask(),
            1
        );
        let empty = acl(&[]);
        assert_eq!(
            check_access(
                &token,
                Descriptor {
                    dacl: Some(&empty),
                    ..sd
                },
                1,
                MAP,
                7
            ),
            Err(Error::AccessDenied)
        );
        assert_eq!(
            check_access(&token, sd, 0x01000000, MAP, 7),
            Err(Error::PrivilegeNotHeld)
        );
        token.set_privilege(Privilege::Security, true);
        assert_eq!(
            check_access(&token, sd, 0x01000000, MAP, 7).unwrap().mask(),
            0x01000000
        );
    }
}
