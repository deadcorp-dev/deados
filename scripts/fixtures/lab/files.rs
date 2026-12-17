//! Single-writer workspace. No drive names, alternate streams, dot
//! components, FAT short-name aliases or absolute paths from the wire.
use super::*;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateDirectoryW(path: *const u16, security: usize) -> i32;
    fn DeleteFileW(path: *const u16) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn FlushFileBuffers(file: H) -> i32;
}

type Path = [u16; 240];
// A foreground process binds one local work drive before connecting.
// The network protocol cannot change this selection.
use core::sync::atomic::{AtomicU8, Ordering};
static DRIVE: AtomicU8 = AtomicU8::new(b'D');
pub(super) fn drive() -> u8 {
    DRIVE.load(Ordering::Relaxed)
}
const ROOT: &[u8] = br"D:\DLAB\";

pub(super) fn valid(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name.split(|&x| x == b'/').all(|c| {
            if c.is_empty()
                || c.len() > 100
                || c.ends_with(b".")
                || c.ends_with(b" ")
                || !c
                    .iter()
                    .all(|x| x.is_ascii_alphanumeric() || b"-_. ".contains(x))
            {
                return false;
            }
            let stem = c.split(|&x| x == b'.').next().unwrap();
            !stem.ends_with(b" ")
                && ![b"CON", b"PRN", b"NUL", b"AUX"]
                    .iter()
                    .any(|d| stem.eq_ignore_ascii_case(*d))
                && !(stem.len() == 4
                    && stem[3].is_ascii_digit()
                    && (stem[..3].eq_ignore_ascii_case(b"COM")
                        || stem[..3].eq_ignore_ascii_case(b"LPT")))
        })
}

fn mkdir(p: &Path) -> Result<()> {
    if unsafe { CreateDirectoryW(p.as_ptr(), 0) } == 0 {
        let e = unsafe { GetLastError() };
        if e != 183 {
            return Err(e);
        }
    }
    Ok(())
}

fn path(name: &[u8], create: bool) -> Result<Path> {
    if !valid(name) {
        return Err(INVALID);
    }
    let mut p = [0; 240];
    for (i, &c) in ROOT.iter().chain(name).enumerate() {
        if create && c == b'/' {
            mkdir(&p)?;
        }
        p[i] = if i == 0 {
            drive() as u16
        } else if c == b'/' {
            92
        } else {
            c as u16
        };
    }
    Ok(p)
}

fn open(p: &Path, create: bool) -> Result<Owned> {
    let file = unsafe {
        CreateFileW(
            p.as_ptr(),
            if create { 0x40000000 } else { 0x80000000 },
            1,
            0,
            if create { 1 } else { 3 },
            0,
            0,
        )
    };
    if file == H::MAX {
        Err(unsafe { GetLastError() })
    } else {
        Ok(Owned(file))
    }
}

fn read_some(file: H, buf: &mut [u8]) -> Result<usize> {
    let mut n = 0;
    if unsafe { ReadFile(file, buf.as_mut_ptr(), buf.len() as u32, &mut n, 0) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    if n == 0 {
        return Err(38);
    }
    Ok(n as usize)
}

fn size(file: H) -> Result<usize> {
    let mut size = 0;
    if unsafe { GetFileSizeEx(file, &mut size) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    if size > LIMIT as u64 {
        return Err(223);
    }
    Ok(size as usize)
}

pub(super) fn tile(letter: u16, bytes: &mut [u8]) -> Result<usize> {
    let mut name = path(b"exchange/gen6/tile.bin", false)?;
    name[0] = letter;
    let input = open(&name, false)?;
    let len = size(input.0)?;
    let single = (17..=1 + size_of::<deados_abi::LabFaces>()).contains(&len) && (len - 1) % 16 == 0;
    if len > bytes.len() || !(single || len == gen6::TURN_INPUT) {
        return Err(INVALID);
    }
    let mut at = 0;
    while at < len {
        at += read_some(input.0, &mut bytes[at..len])?;
    }
    Ok(len)
}

pub(crate) fn pair(config: &mut [u8; 38], letter: u8) -> Result<()> {
    let mut path = [0; 240];
    for (x, &b) in path.iter_mut().zip(br"D:\LAB.PSK") {
        *x = b as u16;
    }
    path[0] = letter as u16;
    let file = open(&path, false)?;
    DRIVE.store(letter, Ordering::Relaxed);
    if size(file.0)? != 38 || read_some(file.0, config)? != 38 || config[6..] == [0; 32] {
        return Err(13);
    }
    Ok(())
}

pub(super) fn prepare() -> Result<()> {
    let mut root = path(b"src", false)?;
    root[ROOT.len() - 1] = 0;
    mkdir(&root)?;
    mkdir(&path(b"src", false)?)?;
    mkdir(&path(b"out", false)?)
}

fn source(name: &[u8]) -> Result<()> {
    if name.starts_with(b"src/") || name.starts_with(b"exchange/") || name == b"manifest.json" {
        Ok(())
    } else {
        Err(5)
    }
}

struct Stage(Path);
impl Drop for Stage {
    fn drop(&mut self) {
        unsafe {
            DeleteFileW(self.0.as_ptr());
        }
    }
}

pub(super) fn put(link: &mut Link, arg: &[u8]) -> Result<()> {
    if arg.len() < 37 {
        return Err(INVALID);
    }
    let name = &arg[36..];
    source(name)?;
    let len = u32::from_le_bytes(arg[..4].try_into().unwrap()) as usize;
    if len > LIMIT {
        return Err(223);
    }
    let dest = path(name, true)?;
    let mut tmp = [0; 48];
    tmp[..4].copy_from_slice(b"put-");
    let mut nonce = [0; 8];
    if unsafe { ProcessPrng(nonce.as_mut_ptr(), 8) } == 0 {
        return Err(21);
    }
    for i in 0..16 {
        tmp[i + 4] = b"0123456789abcdef"[((nonce[i / 2] >> ((i % 2) * 4)) & 15) as usize];
    }
    let stage_path = path(&tmp[..20], false)?;
    // Keep a bounded private snapshot until the whole request verifies.
    // Avoid a durable FAT replacement for every small network packet.
    let storage = Buffer::new(len)?;
    // VirtualAlloc returned at least len zeroed bytes, owned until drop.
    let data = unsafe { core::slice::from_raw_parts_mut(storage.0, len) };
    link.send(b'R', b"")?;
    let mut digest = Digest::new(SHA256);
    let mut offset = 0;
    let mut buf = [0; 4094];
    while offset < len {
        let (op, bytes) = link.receive(&mut buf)?;
        if op != b'D' || bytes.is_empty() || bytes.len() > len - offset {
            return Err(PROTOCOL);
        }
        digest.update(bytes);
        data[offset..offset + bytes.len()].copy_from_slice(bytes);
        offset += bytes.len();
    }
    if digest.finish() != arg[4..36] {
        return Err(23);
    }
    let file = open(&stage_path, true)?;
    let stage = Stage(stage_path);
    // Drop the file before deleting the stage on every failure path.
    let output = file;
    for chunk in data.chunks(256 * 1024) {
        write(output.0, chunk)?;
    }
    if unsafe { FlushFileBuffers(output.0) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    drop(output);
    if stream(&stage.0, None)? != arg[4..36] {
        return Err(23);
    }
    if unsafe { MoveFileExW(stage.0.as_ptr(), dest.as_ptr(), 1) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    core::mem::forget(stage);
    link.send(b'K', &arg[4..36])
}

fn stream(path: &Path, mut link: Option<&mut Link>) -> Result<[u8; 32]> {
    let file = open(path, false)?;
    let mut left = size(file.0)?;
    let mut digest = Digest::new(SHA256);
    let mut data = [0; MAX];
    while left != 0 {
        let n = read_some(file.0, &mut data[..left.min(MAX)])?;
        left -= n;
        digest.update(&data[..n]);
        if let Some(link) = link.as_mut() {
            link.send(b'D', &data[..n])?;
        }
    }
    Ok(digest.finish())
}

pub(super) fn get(link: &mut Link, name: &[u8], hash_only: bool) -> Result<()> {
    if !name.starts_with(b"out/") {
        source(name)?;
    }
    let digest = stream(
        &path(name, false)?,
        if hash_only { None } else { Some(link) },
    )?;
    link.send(b'K', &digest)
}

pub(super) fn remove(link: &mut Link, arg: &[u8]) -> Result<()> {
    if arg.len() < 33 || !arg[32..].starts_with(b"src/") {
        return Err(INVALID);
    }
    let path = path(&arg[32..], false)?;
    if stream(&path, None)? != arg[..32] {
        return Err(23);
    }
    if unsafe { DeleteFileW(path.as_ptr()) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    link.send(b'K', b"")
}
