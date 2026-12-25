//! The hardware drivers that the RISC-V kernel uses so far, all of them
//! shared with AMD64.
pub(crate) mod hal;
pub(crate) mod pci;
pub(crate) mod virtblk;
pub(crate) use crate::arch::serial;
