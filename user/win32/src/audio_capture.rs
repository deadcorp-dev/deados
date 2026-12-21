//! Shared-mode IAudioCaptureClient. One CPU-owned reservation per client.
use super::*;

pub(super) static CAPTURE: CaptureVtable = CaptureVtable {
    unknown: UNKNOWN,
    get,
    release: release_packet,
    next: padding,
};

unsafe extern "system" fn get(
    obj: Obj,
    data: *mut *mut u8,
    frames: *mut u32,
    flags: *mut u32,
    position: *mut u64,
    qpc: *mut u64,
) -> i32 {
    if data.is_null() || frames.is_null() || flags.is_null() {
        return POINTER;
    }
    unsafe {
        initialized(obj, |s| {
            if s.reserved != 0 {
                return ORDER;
            }
            if !s.retained {
                match transport(
                    abi::AUDIO_INPUT | abi::AUDIO_READ,
                    s.buffer,
                    size_of::<abi::CapturePacket>() as u32,
                ) {
                    Ok(0) => {
                        frames.write(0);
                        return 0x08890001; // AUDCLNT_S_BUFFER_EMPTY
                    }
                    Ok(n) if n == abi::CAPTURE_FRAMES as u32 => s.retained = true,
                    _ => return LOST,
                }
            }
            // Initialize allocated a complete CapturePacket. The kernel
            // copied every byte. DMA never addresses the returned storage.
            let packet = s.buffer.cast::<abi::CapturePacket>();
            s.reserved = abi::CAPTURE_FRAMES as u32;
            s.reader = crate::GetCurrentThreadId();
            data.write((&raw mut (*packet).samples).cast());
            frames.write(s.reserved);
            flags.write((*packet).flags);
            if !position.is_null() {
                position.write((*packet).position);
            }
            if !qpc.is_null() {
                qpc.write((*packet).qpc);
            }
            0
        })
    }
}

unsafe extern "system" fn release_packet(obj: Obj, frames: u32) -> i32 {
    unsafe {
        initialized(obj, |s| {
            if s.reserved == 0 || s.reader != crate::GetCurrentThreadId() {
                return ORDER;
            }
            if frames != 0 && frames != s.reserved {
                return AUDIO | 9; // AUDCLNT_E_INVALID_SIZE
            }
            s.reserved = 0;
            s.reader = 0;
            s.retained = frames == 0;
            0
        })
    }
}
