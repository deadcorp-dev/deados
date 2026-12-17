//! Private lab services. Desktop access requires local opt-in.
use super::*;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const u8) -> H;
    fn GetProcAddress(module: H, name: *const u8) -> usize;
}

type ReadLab = unsafe extern "system" fn(u32, u64, *mut u8, u32) -> u64;
fn reader() -> Result<ReadLab> {
    unsafe {
        let dll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        if dll == 0 {
            return Err(126);
        }
        let proc = GetProcAddress(dll, c"DeadosLabRead".as_ptr().cast());
        if proc == 0 {
            return Err(127);
        }
        // This is the private NTDLL contract on development images.
        Ok(core::mem::transmute::<usize, ReadLab>(proc))
    }
}

pub(super) fn log_available() -> Result<()> {
    let mut buf = [0; 9];
    match unsafe { reader()?(1, 0, buf.as_mut_ptr(), 9) } {
        8 | 9 => Ok(()),
        _ => Err(50),
    }
}

pub(super) fn render_scene(link: &mut Link, arg: &[u8]) -> Result<()> {
    let &[scene @ 0..=2] = arg else {
        return Err(INVALID);
    };
    render(link, u64::from(scene), &[])
}

pub(super) fn render_tile(link: &mut Link, arg: &[u8]) -> Result<()> {
    let &[tile @ 0..=3, ref faces @ ..] = arg else {
        return Err(INVALID);
    };
    // Only the tile and packed face records cross the wire. The local
    // kernel snapshots and checks all geometry before any GPU submission.
    const FACE: usize = size_of::<[u16; 8]>();
    if faces.is_empty() || faces.len() > size_of::<deados_abi::LabFaces>() || faces.len() % FACE != 0 {
        return Err(INVALID);
    }
    let cursor = deados_abi::LAB_BATCH_TAG | (u64::from(tile) << 8) | (faces.len() / FACE) as u64;
    render(link, cursor, faces)
}

fn render(link: &mut Link, cursor: u64, faces: &[u8]) -> Result<()> {
    let mut frame = [0; size_of::<deados_abi::LabRenderScene>()];
    let start = core::mem::offset_of!(deados_abi::LabRenderScene, rgb);
    frame[start..start + faces.len()].copy_from_slice(faces);
    let n = unsafe {
        reader()?(deados_abi::LAB_RENDER_SCENE as u32, cursor,
                  frame.as_mut_ptr(), frame.len() as u32)
    };
    if n != frame.len() as u64 {
        return Err(50);
    }
    link.send(b'K', &frame)
}

pub(super) fn display_copy(link: &mut Link, arg: &[u8]) -> Result<()> {
    let &[choice @ 0..=3] = arg else {
        return Err(INVALID);
    };
    let mut sample = [0; size_of::<deados_abi::LabDisplayCopy>()];
    let n = unsafe {
        reader()?(deados_abi::LAB_DISPLAY_COPY as u32, choice as u64,
                  sample.as_mut_ptr(), sample.len() as u32)
    };
    if n != sample.len() as u64 {
        return Err(50);
    }
    link.send(b'K', &sample)
}

pub(super) fn log(link: &mut Link, arg: &[u8]) -> Result<()> {
    let cursor = u64::from_le_bytes(arg.try_into().map_err(|_| INVALID)?);
    let mut buf = [0; MAX];
    let n = unsafe { reader()?(1, cursor, buf.as_mut_ptr(), MAX as u32) } as usize;
    if !(8..=MAX).contains(&n) {
        return Err(50);
    }
    link.send(b'K', &buf[..n])
}

pub(super) fn screen(link: &mut Link) -> Result<()> {
    let read = reader()?;
    let dims = unsafe { read(2, 0, ptr::null_mut(), 0) };
    let width = dims as u32 as usize;
    let height = (dims >> 32) as usize;
    if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) || width * height > LIMIT / 4 {
        return Err(50);
    }
    let bytes = width * height * 4;
    let frame = Buffer::new(bytes)?;
    if unsafe { read(2, 0, frame.0, bytes as u32) } != dims {
        return Err(1237);
    }
    // The syscall filled a single snapshot. Never read a live frame across
    // network waits. Encode runs as count, B, G, R and hash the wire image.
    let pixels = unsafe { core::slice::from_raw_parts(frame.0.cast::<u32>(), bytes / 4) };
    let mut digest = Digest::new(SHA256);
    digest.update(&dims.to_le_bytes());
    link.send(b'R', &dims.to_le_bytes())?;
    let mut data = [0; 4092];
    let mut i = 0;
    while i < pixels.len() {
        let mut n = 0;
        while n < data.len() && i < pixels.len() {
            let color = pixels[i];
            let mut end = i + 1;
            while end < pixels.len() && end - i < 255 && pixels[end] == color {
                end += 1;
            }
            data[n] = (end - i) as u8;
            data[n + 1..n + 4].copy_from_slice(&color.to_le_bytes()[..3]);
            n += 4;
            i = end;
        }
        digest.update(&data[..n]);
        link.send(b'D', &data[..n])?;
    }
    link.send(b'K', &digest.finish())
}
