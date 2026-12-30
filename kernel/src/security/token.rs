use super::{Error, Sid};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GroupAttributes {
    pub enabled: bool,
    pub deny_only: bool,
    pub owner: bool,
}
impl GroupAttributes {
    pub const ENABLED: Self = Self {
        enabled: true,
        deny_only: false,
        owner: false,
    };
    pub const DENY_ONLY: Self = Self {
        enabled: false,
        deny_only: true,
        owner: false,
    };
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Privilege {
    Security = 8,
    TakeOwnership = 9,
    Shutdown = 19,
    ChangeNotify = 23,
}
#[derive(Clone, Copy, Debug)]
struct Group {
    sid: Sid,
    attributes: GroupAttributes,
}

/// Primary-token state. A restricting SID list is an additional condition
/// on discretionary access, never a source of extra group membership.
#[derive(Clone, Debug)]
pub struct Token<const G: usize = 16> {
    user: Sid,
    deny_user: bool,
    integrity: u32,
    filtered: bool,
    child_processes_blocked: bool,
    restricting: [Option<Sid>; 8],
    groups: [Option<Group>; G],
    privileges: u64,
    available_privileges: u64,
    pub session: u32,
    pub authentication_id: u64,
}
impl<const G: usize> Token<G> {
    pub fn new(user: Sid, session: u32, authentication_id: u64) -> Self {
        Self {
            user,
            deny_user: false,
            integrity: if user == Sid::LOCAL_SYSTEM {
                0x4000
            } else {
                0x2000
            },
            filtered: false,
            child_processes_blocked: false,
            restricting: [None; 8],
            groups: [None; G],
            privileges: 0,
            available_privileges: 0,
            session,
            authentication_id,
        }
    }
    /// The restriction survives duplication and further filtering. A
    /// process creation request can add it, never remove it.
    pub fn block_child_processes(&mut self) {
        self.child_processes_blocked = true;
    }
    pub fn child_processes_blocked(&self) -> bool {
        self.child_processes_blocked
    }
    pub fn integrity(&self) -> u32 {
        self.integrity
    }

    /// Lowering a derived token must never raise the subject's integrity.
    pub fn lower_integrity(&mut self, level: u32) -> Result<(), Error> {
        if level > self.integrity {
            return Err(Error::AccessDenied);
        }
        self.integrity = level;
        Ok(())
    }

    pub fn user(&self) -> Sid {
        self.user
    }
    pub fn add_group(&mut self, sid: Sid, attributes: GroupAttributes) -> Result<(), Error> {
        if self.groups.iter().flatten().any(|g| g.sid == sid) {
            return Err(Error::Duplicate);
        }
        let target = self
            .groups
            .iter_mut()
            .find(|v| v.is_none())
            .ok_or(Error::Capacity)?;
        *target = Some(Group { sid, attributes });
        Ok(())
    }
    pub fn set_privilege(&mut self, privilege: Privilege, enabled: bool) {
        let bit = 1u64 << (privilege as u32);
        self.available_privileges |= bit;
        if enabled {
            self.privileges |= bit;
        } else {
            self.privileges &= !bit;
        }
    }
    /// Privileges assigned to this subject and the enabled subset.
    pub fn privilege_masks(&self) -> [u64; 2] {
        [self.available_privileges, self.privileges]
    }

    /// Removal is permanent for this subject, unlike temporary disabling.
    pub fn remove_privileges(&mut self, mask: u64) -> bool {
        let all_present = mask & !self.available_privileges == 0;
        self.available_privileges &= !mask;
        self.privileges &= !mask;
        all_present
    }
    pub fn privilege_enabled(&self, privilege: Privilege) -> bool {
        self.privileges & (1u64 << (privilege as u32)) != 0
    }
    /// An adjustment changes enabled state only for privileges already assigned
    /// by the security owner; callers cannot manufacture new token authority.
    pub fn adjust_privilege(&mut self, privilege: Privilege, enabled: bool) -> Result<bool, Error> {
        if self.available_privileges & (1u64 << (privilege as u32)) == 0 {
            return Err(Error::PrivilegeNotHeld);
        }
        let previous = self.privilege_enabled(privilege);
        self.set_privilege(privilege, enabled);
        Ok(previous)
    }
    pub fn filtered(&self) -> bool {
        self.filtered
    }

    pub fn user_deny_only(&self) -> bool {
        self.deny_user
    }

    pub fn groups(&self) -> impl Iterator<Item = (Sid, GroupAttributes)> + '_ {
        self.groups.iter().flatten().map(|g| (g.sid, g.attributes))
    }

    pub fn restrictions(&self) -> impl Iterator<Item = Sid> + '_ {
        self.restricting.iter().flatten().copied()
    }

    /// Build a separate, monotonically less privileged subject. Reject a
    /// disjoint intersection since an empty list would remove the second check.
    pub fn restrict(
        &self,
        disable: &[Sid],
        restricting: &[Sid],
        remove_privileges: u64,
    ) -> Result<Self, Error> {
        let mut token = self.clone();
        token.filtered = true;
        token.deny_user |= disable.contains(&self.user);
        for group in token.groups.iter_mut().flatten() {
            if disable.contains(&group.sid) {
                group.attributes = GroupAttributes::DENY_ONLY;
            }
        }
        token.remove_privileges(remove_privileges);
        if !restricting.is_empty() {
            token.restricting.fill(None);
            let mut used = 0;
            for &sid in restricting {
                if self.restricting[0].is_some() && !self.restricting.contains(&Some(sid)) {
                    continue;
                }
                *token.restricting.get_mut(used).ok_or(Error::Capacity)? = Some(sid);
                used += 1;
            }
            if used == 0 {
                return Err(Error::UnsupportedPolicy);
            }
        }
        Ok(token)
    }

    pub fn is_member(&self, sid: Sid) -> bool {
        self.matches(sid, false)
    }
    pub(crate) fn matches(&self, sid: Sid, deny: bool) -> bool {
        (self.user == sid && (deny || !self.deny_user))
            || self.groups.iter().flatten().any(|g| {
                g.sid == sid
                    && if g.attributes.deny_only {
                        deny
                    } else {
                        g.attributes.enabled
                    }
            })
    }
    pub(crate) fn owns(&self, sid: Sid) -> bool {
        (self.user == sid && !self.deny_user)
            || self.groups.iter().flatten().any(|g| {
                g.sid == sid
                    && g.attributes.owner
                    && g.attributes.enabled
                    && !g.attributes.deny_only
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn child_restriction_follows_the_derived_token_only() {
        let creator = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let mut child = creator.clone();
        child.block_child_processes();
        let filtered = child.restrict(&[], &[Sid::WORLD], 0).unwrap();
        assert!(child.child_processes_blocked());
        assert!(filtered.child_processes_blocked());
        assert!(!creator.child_processes_blocked());
    }

    #[test]
    fn membership_requires_an_enabled_group() {
        let sid = Sid::ADMINISTRATORS;
        assert_eq!(
            sid.bytes(),
            &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 32, 2, 0, 0]
        );
        for (attributes, expected) in [
            (GroupAttributes::ENABLED, true),
            (GroupAttributes::DENY_ONLY, false),
            (
                GroupAttributes {
                    enabled: false,
                    ..GroupAttributes::ENABLED
                },
                false,
            ),
        ] {
            let mut token = Token::<1>::new(Sid::LOCAL_SYSTEM, 0, 1);
            assert!(!token.is_member(sid));
            token.add_group(sid, attributes).unwrap();
            assert_eq!(token.is_member(sid), expected);
        }
    }
}
