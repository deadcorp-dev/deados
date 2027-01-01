//! Owned identities and discretionary access policy; syscall capture is separate.
mod access;
mod sid;
mod token;
pub use access::{
    Descriptor, GenericMapping, Grant, Label, check_access, check_labeled_access,
    mandatory_write_level, validate_dacl, write_allow_list,
};
pub use sid::Sid;
pub use token::{GroupAttributes, Privilege, Token};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidSid,
    InvalidAcl,
    Capacity,
    Duplicate,
    UnsupportedPolicy,
    AccessDenied,
    PrivilegeNotHeld,
}
