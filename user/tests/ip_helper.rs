//! Run unchanged on Windows and DeadOS. Verify documented GetAdaptersInfo
//! size/error paths and the linked record layout against the actual adapters.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec;
use core::{mem::size_of, ptr::null_mut};
use win32::{
    ExitProcess,
    iphlpapi::{GetAdaptersInfo, IpAdapterInfo},
};
fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        require(GetAdaptersInfo(null_mut(), null_mut()) == 87, 10);
        let mut size = 0;
        let result = GetAdaptersInfo(null_mut(), &mut size);
        if result == 232 {
            ExitProcess(0);
        }
        require(
            result == 111 && size >= size_of::<IpAdapterInfo>() as u32 && size <= 1024 * 1024,
            11,
        );
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        let mut too_small = 1;
        require(
            GetAdaptersInfo(buffer.as_mut_ptr().cast(), &mut too_small) == 111 && too_small == size,
            12,
        );
        require(
            GetAdaptersInfo(buffer.as_mut_ptr().cast(), &mut size) == 0,
            13,
        );
        let start = buffer.as_ptr() as usize;
        let end = start + buffer.len() * 8;
        let mut cursor: *const IpAdapterInfo = buffer.as_ptr().cast();
        let mut count = 0;
        while !cursor.is_null() {
            let base = cursor as usize;
            require(
                base >= start
                    && base
                        .checked_add(size_of::<IpAdapterInfo>())
                        .is_some_and(|p| p <= end)
                    && cursor.is_aligned(),
                14,
            );
            let entry = &*cursor;
            require(
                entry.name[0] != 0
                    && entry.name.contains(&0)
                    && entry.address_length <= 8
                    && entry.ip_address_list.address.contains(&0),
                15,
            );
            cursor = entry.next;
            count += 1;
            require(count <= buffer.len() * 8 / size_of::<IpAdapterInfo>(), 16);
        }
        require(count > 0, 17);
        ExitProcess(0)
    }
}
