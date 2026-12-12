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
}
#[derive(Clone, Copy, Debug)]
struct Group {
    sid: Sid,
    attributes: GroupAttributes,
}

/// Ordinary primary-token state. Restricted/AppContainer policy is not implied
/// by this representation; those require their own explicit subject boundary.
#[derive(Clone, Debug)]
pub struct Token<const G: usize = 16> {
    user: Sid,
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
            groups: [None; G],
            privileges: 0,
            available_privileges: 0,
            session,
            authentication_id,
        }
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
    pub fn is_member(&self, sid: Sid) -> bool {
        self.matches(sid, false)
    }
    pub(crate) fn matches(&self, sid: Sid, deny: bool) -> bool {
        self.user == sid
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
        self.user == sid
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
