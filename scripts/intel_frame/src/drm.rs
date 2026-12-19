//! Minimal i915 GEM access through the render node: buffer objects, CPU
//! mappings and execbuffer2 with relocations. Linux uapi i915_drm.h.
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;

unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
    fn __errno_location() -> *mut i32;
}

const fn ioc(dir: u64, nr: u64, size: usize) -> u64 {
    dir << 30 | (size as u64) << 16 | (b'd' as u64) << 8 | nr
}
/// i915 driver ioctls start at DRM_COMMAND_BASE.
const fn iowr(nr: u64, size: usize) -> u64 {
    ioc(3, 0x40 + nr, size)
}
const fn iow(nr: u64, size: usize) -> u64 {
    ioc(1, 0x40 + nr, size)
}

#[repr(C)]
#[derive(Default)]
struct Create {
    size: u64,
    handle: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct MmapOffset {
    handle: u32,
    pad: u32,
    offset: u64,
    flags: u64,
    extensions: u64,
}

#[repr(C)]
struct SetDomain {
    handle: u32,
    read: u32,
    write: u32,
}

#[repr(C)]
struct Caching {
    handle: u32,
    caching: u32,
}

#[repr(C)]
struct Wait {
    handle: u32,
    flags: u32,
    timeout: i64,
}

#[repr(C)]
struct Close {
    handle: u32,
    pad: u32,
}

#[repr(C)]
struct SetTiling {
    handle: u32,
    mode: u32,
    stride: u32,
    swizzle: u32,
}

#[repr(C)]
struct GetParam {
    param: i32,
    value: *mut i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Reloc {
    pub target: u32,
    pub delta: u32,
    pub offset: u64,
    pub presumed: u64,
    pub read: u32,
    pub write: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct ExecObject {
    pub handle: u32,
    pub relocation_count: u32,
    pub relocs: u64,
    pub alignment: u64,
    pub offset: u64,
    pub flags: u64,
    pub rsvd1: u64,
    pub rsvd2: u64,
}

#[repr(C)]
#[derive(Default)]
struct Execbuffer2 {
    buffers: u64,
    count: u32,
    start: u32,
    length: u32,
    dr1: u32,
    dr4: u32,
    cliprects: u32,
    cliprects_ptr: u64,
    flags: u64,
    rsvd1: u64,
    rsvd2: u64,
}

pub const DOMAIN_CPU: u32 = 1;
pub const DOMAIN_RENDER: u32 = 2;
pub const DOMAIN_SAMPLER: u32 = 4;
pub const DOMAIN_INSTRUCTION: u32 = 0x10;
pub const DOMAIN_VERTEX: u32 = 0x20;
pub const NEEDS_GTT: u64 = 1 << 1;
pub const OBJECT_WRITE: u64 = 1 << 2;
const EXEC_RENDER: u64 = 1;
const EXEC_NO_RELOC: u64 = 1 << 11;
const EXEC_HANDLE_LUT: u64 = 1 << 12;
const EXEC_BATCH_FIRST: u64 = 1 << 18;

pub struct Drm {
    file: File,
}

fn errno() -> i32 {
    unsafe { *__errno_location() }
}

impl Drm {
    pub fn open() -> std::io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/dri/renderD128")?;
        Ok(Self { file })
    }

    fn call<T>(&self, request: u64, arg: &mut T) -> Result<(), i32> {
        loop {
            let r = unsafe { ioctl(self.file.as_raw_fd(), request, arg as *mut T) };
            if r == 0 {
                return Ok(());
            }
            let e = errno();
            if e != 4 && e != 11 {
                return Err(e);
            }
        }
    }

    pub fn param(&self, param: i32) -> Option<i32> {
        let mut value = 0;
        let mut p = GetParam {
            param,
            value: &mut value,
        };
        self.call(iowr(0x06, size_of::<GetParam>()), &mut p).ok()?;
        Some(value)
    }

    pub fn create(&self, size: usize) -> Bo {
        let size = size.next_multiple_of(4096);
        let mut c = Create {
            size: size as u64,
            ..Default::default()
        };
        self.call(iowr(0x1b, size_of::<Create>()), &mut c)
            .expect("GEM_CREATE");
        // Sandy Bridge shares the LLC: cached objects stay coherent.
        let mut k = Caching {
            handle: c.handle,
            caching: 1,
        };
        self.call(iow(0x2f, size_of::<Caching>()), &mut k)
            .expect("SET_CACHING");
        let mut m = MmapOffset {
            handle: c.handle,
            flags: 2,
            ..Default::default()
        };
        self.call(iowr(0x24, size_of::<MmapOffset>()), &mut m)
            .expect("MMAP_OFFSET");
        let ptr = unsafe {
            mmap(
                std::ptr::null_mut(),
                size,
                3,
                1,
                self.file.as_raw_fd(),
                m.offset as i64,
            )
        };
        assert!(ptr as isize != -1, "mmap {}", errno());
        Bo {
            handle: c.handle,
            ptr,
            size,
            offset: 0,
        }
    }

    pub fn close(&self, bo: Bo) {
        unsafe { munmap(bo.ptr, bo.size) };
        let mut c = Close {
            handle: bo.handle,
            pad: 0,
        };
        let _ = self.call(ioc(1, 0x09, size_of::<Close>()), &mut c);
    }

    /// Declare a tiling mode and return the bit-6 swizzle the kernel
    /// reports for it.
    pub fn tiling(&self, bo: &Bo, mode: u32, stride: u32) -> Option<u32> {
        let mut t = SetTiling {
            handle: bo.handle,
            mode,
            stride,
            swizzle: 0,
        };
        self.call(iowr(0x21, size_of::<SetTiling>()), &mut t).ok()?;
        Some(t.swizzle)
    }

    /// Wait for the GPU and make CPU access coherent.
    pub fn cpu(&self, bo: &Bo, write: bool) {
        let mut d = SetDomain {
            handle: bo.handle,
            read: DOMAIN_CPU,
            write: if write { DOMAIN_CPU } else { 0 },
        };
        self.call(iow(0x1f, size_of::<SetDomain>()), &mut d)
            .expect("SET_DOMAIN");
    }

    pub fn wait(&self, bo: &Bo) -> bool {
        let mut w = Wait {
            handle: bo.handle,
            flags: 0,
            timeout: 10_000_000_000,
        };
        self.call(iowr(0x2c, size_of::<Wait>()), &mut w).is_ok()
    }

    /// Submit with the batch object first. Objects keep their presumed
    /// offsets; the kernel patches relocations only if one moved.
    pub fn execute(&self, objects: &mut [ExecObject], length: usize) -> Result<(), i32> {
        let mut e = Execbuffer2 {
            buffers: objects.as_mut_ptr() as u64,
            count: objects.len() as u32,
            length: length as u32,
            flags: EXEC_RENDER | EXEC_HANDLE_LUT | EXEC_NO_RELOC | EXEC_BATCH_FIRST,
            ..Default::default()
        };
        // DRM_IOCTL_I915_GEM_EXECBUFFER2_WR updates the offsets.
        self.call(iowr(0x29, size_of::<Execbuffer2>()), &mut e)
    }
}

pub struct Bo {
    pub handle: u32,
    pub ptr: *mut u8,
    pub size: usize,
    /// The GPU address the kernel last reported.
    pub offset: u64,
}

impl Bo {
    pub fn empty() -> Self {
        Self {
            handle: 0,
            ptr: std::ptr::null_mut(),
            size: 0,
            offset: 0,
        }
    }
    pub fn bytes(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.size) }
    }
    pub fn words(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr.cast(), self.size / 4) }
    }
}
