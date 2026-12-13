use super::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sid {
    bytes: [u8; 68],
    length: u8,
}
impl Sid {
    pub const WORLD: Self = Self::single(1, 0);
    pub const LOCAL_SYSTEM: Self = Self::single(5, 18);
    /// S-1-5-32-544 (SECURITY_BUILTIN_DOMAIN_RID, DOMAIN_ALIAS_RID_ADMINS).
    pub const ADMINISTRATORS: Self = {
        let mut sid = Self::single(5, 32);
        sid.bytes[1] = 2;
        sid.bytes[12] = 0x20;
        sid.bytes[13] = 2;
        sid.length = 16;
        sid
    };
    pub const AUTHENTICATED_USERS: Self = Self::single(5, 11);
    pub(crate) const OWNER_RIGHTS: Self = Self::single(3, 4);
    pub const fn single(authority: u8, rid: u32) -> Self {
        let mut bytes = [0; 68];
        bytes[0] = 1;
        bytes[1] = 1;
        bytes[7] = authority;
        let rid = rid.to_le_bytes();
        bytes[8] = rid[0];
        bytes[9] = rid[1];
        bytes[10] = rid[2];
        bytes[11] = rid[3];
        Self { bytes, length: 12 }
    }
    /// S-1-5-5-X-Y identifies one logon, shared by its derived tokens.
    pub fn logon(authentication_id:u64) -> Self {
        let mut sid = Self::single(5,5);
        sid.bytes[1]=3;
        sid.bytes[12..16].copy_from_slice(&((authentication_id>>32) as u32).to_le_bytes());
        sid.bytes[16..20].copy_from_slice(&(authentication_id as u32).to_le_bytes());
        sid.length=20;
        sid
    }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() < 8
            || bytes[0] != 1
            || bytes[1] > 15
            || bytes.len() != 8 + usize::from(bytes[1]) * 4
        {
            return Err(Error::InvalidSid);
        }
        let mut result = Self {
            bytes: [0; 68],
            length: bytes.len() as u8,
        };
        result.bytes[..bytes.len()].copy_from_slice(bytes);
        Ok(result)
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.length)]
    }
}
