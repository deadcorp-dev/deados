//! Private AMD64 synchronous driver interface. Every call borrows one
//! caller-owned record. No retained pointers, DMA or thread callbacks.
pub const VERSION: u32 = 1;
pub const START: u32 = 1;
pub const RECEIVE: u32 = 2;
pub const STOP: u32 = 3;

#[repr(C)]
pub struct Request {
    pub size: u32,
    pub version: u32,
    pub generation: u32,
    pub length: u32,
    pub packet: [u8; 4096],
    pub ssid: [u8; 32],
    pub used: u32,
}

const _: () = {
    assert!(size_of::<Request>() == 4148);
    assert!(align_of::<Request>() == 4);
    assert!(core::mem::offset_of!(Request, packet) == 16);
    assert!(core::mem::offset_of!(Request, used) == 4144);
};
pub type Dispatch = unsafe extern "system" fn(u32, *mut Request) -> u32;
