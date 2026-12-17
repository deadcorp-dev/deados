//! Private AMD64, synchronous, one-shot discovery. The worker owns all
//! storage. The DLL cannot retain the callback or the report after return.
pub const VERSION: u32 = 1;
pub const GHZ2: u8 = 1;
pub const GHZ5: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Name {
    pub bytes: [u8; 32],
    pub len: u8,
    pub bands: u8,
}

#[repr(C)]
#[derive(Default)]
pub struct Batch {
    pub pairs: u32,
    pub channels: u8,
    pub count: u8,
    pub truncated: u8,
    pub band: u8,
    pub names: [Name; 12],
}

#[repr(C)]
#[derive(Default)]
pub struct Survey {
    pub size: u32,
    pub version: u32,
    pub current: Batch,
    pub names: [Name; 24],
    pub count: u8,
    pub completed: u8,
    pub truncated: u8,
    pub reserved: u8,
}

pub type Listen = unsafe extern "system" fn(u8, *mut Batch) -> u32;
pub type Discover = unsafe extern "system" fn(*mut Survey, Listen) -> u32;

const _: () = {
    assert!(size_of::<Name>() == 34 && align_of::<Name>() == 1);
    assert!(size_of::<Batch>() == 416 && core::mem::offset_of!(Batch, names) == 8);
    assert!(size_of::<Survey>() == 1244 && align_of::<Survey>() == 4);
    assert!(core::mem::offset_of!(Survey, current) == 8);
    assert!(core::mem::offset_of!(Survey, names) == 424);
    assert!(core::mem::offset_of!(Survey, count) == 1240);
    assert!(size_of::<Listen>() == 8 && size_of::<Discover>() == 8);
};
