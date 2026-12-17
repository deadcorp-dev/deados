//! Short-lived worker. The foreground agent never maps the development DLL.
use super::*;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentDirectoryW(capacity: u32, buffer: *mut u16) -> u32;
    fn LoadLibraryExW(name: *const u16, file: H, flags: u32) -> H;
    fn GetProcAddress(module: H, name: *const u8) -> usize;
    fn FreeLibrary(module: H) -> i32;
}

type Visible = unsafe extern "system" fn(u32, u32, *const [u16; 8]) -> u32;

const FRAME: usize = size_of::<deados_abi::LabFaces>();
pub(super) const TURN_INPUT: usize = 8 + 128 * FRAME;
const TURN_LINE: usize = 10 + 128 * 4 * 5;

fn decode(bytes: &[u8]) -> deados_abi::LabFaces {
    let mut faces = deados_abi::LabFaces::default();
    for (word, pair) in faces.iter_mut().flatten().zip(bytes.chunks_exact(2)) {
        *word = u16::from_le_bytes([pair[0], pair[1]]);
    }
    faces
}

fn write_mask(
    visible: Visible,
    tile: u32,
    count: u32,
    faces: &deados_abi::LabFaces,
    digits: &mut [u8],
) -> Result<()> {
    // The aligned array remains live throughout this synchronous V1 call.
    let mut mask = unsafe { visible(tile, count, faces.as_ptr()) };
    if mask >> count != 0 {
        return Err(13);
    }
    for digit in digits.iter_mut().rev() {
        *digit = b"0123456789abcdef"[(mask & 15) as usize];
        mask >>= 4;
    }
    Ok(())
}

fn plan(visible: Visible, bytes: &[u8], line: &mut [u8; TURN_LINE]) -> Result<usize> {
    if bytes.len() != TURN_INPUT {
        line[..10].copy_from_slice(b"gen6 mask=");
        let count = ((bytes.len() - 1) / 16) as u32;
        write_mask(
            visible,
            bytes[0].into(),
            count,
            &decode(&bytes[1..]),
            &mut line[10..18],
        )?;
        return Ok(18);
    }
    if &bytes[..8] != b"GEN6TRN1" {
        return Err(INVALID);
    }
    line[..10].copy_from_slice(b"gen6 turn=");
    for (frame, row) in bytes[8..]
        .chunks_exact(FRAME)
        .zip(line[10..].chunks_exact_mut(20))
    {
        let faces = decode(frame);
        for (tile, digits) in row.chunks_exact_mut(5).enumerate() {
            write_mask(visible, tile as u32, faces.len() as u32, &faces, digits)?;
        }
    }
    Ok(line.len())
}

pub(crate) fn gen6_worker() -> Result<()> {
    let mut dir = [0; 64];
    let n = unsafe { GetCurrentDirectoryW(dir.len() as u32, dir.as_mut_ptr()) };
    let mut path = [0; 64];
    for (c, &b) in path.iter_mut().zip(br"D:\DLAB\out\gen6.dll") {
        *c = u16::from(b);
    }
    if n != 7 || !(68..=75).contains(&dir[0]) || dir[1..7] != path[1..7] {
        return Err(3);
    }
    path[0] = dir[0];
    let storage = Buffer::new(TURN_INPUT)?;
    // SAFETY: this worker owns the allocation up to and including DLL unload.
    let bytes = unsafe { core::slice::from_raw_parts_mut(storage.0, TURN_INPUT) };
    let len = files::tile(dir[0], bytes)?;
    let mut line = [0; TURN_LINE];
    let module = unsafe { LoadLibraryExW(path.as_ptr(), 0, 0x800) };
    if module == 0 {
        return Err(unsafe { GetLastError() });
    }
    let address = unsafe { GetProcAddress(module, c"Gen6VisibleV1".as_ptr().cast()) };
    let result = if address == 0 {
        Err(127)
    } else {
        // SAFETY: this trusted development build exports the synchronous V1
        // interface. The worker retains the complete aligned input until return.
        let visible = unsafe { core::mem::transmute::<usize, Visible>(address) };
        plan(visible, &bytes[..len], &mut line)
    };
    if unsafe { FreeLibrary(module) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    show(&line[..result?]);
    Ok(())
}
