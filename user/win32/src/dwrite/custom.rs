//! Base dwrite.h loader callbacks. Foreign interfaces have only the public
//! COM vtable prefix. Never use our private Header fields on those pointers.
use super::*;

const ALREADY_REGISTERED: i32 = 0x88985006u32 as i32;
const FILE_FORMAT: i32 = 0x88985000u32 as i32;

macro_rules! call {
    ($obj:expr, $idx:literal, $result:ty $(,$ty:ty => $arg:expr)* $(,)?) => {{
        let obj=$obj;
        let table=*obj.cast::<*const *const ()>();
        let method:unsafe extern "system" fn(This,$($ty),*)->$result =
            core::mem::transmute(*table.add($idx));
        method(obj,$($arg),*)
    }};
}

/// One owned reference, either returned by a callback or explicitly retained.
pub(super) struct Ref(This);
impl Ref {
    pub(super) unsafe fn retain(obj: This) -> Self {
        unsafe {
            call!(obj, 1, u32);
        }
        Self(obj)
    }
    pub(super) fn ptr(&self) -> This {
        self.0
    }
    pub(super) unsafe fn copy_to(&self, out: Out) -> i32 {
        if out.is_null() {
            return POINTER;
        }
        unsafe {
            call!(self.0, 1, u32);
            out.write(self.0)
        }
        0
    }
    pub(super) fn returned(status: i32, obj: This) -> Result<Self, i32> {
        if status < 0 {
            Err(status)
        } else if obj.is_null() {
            Err(FAIL)
        } else {
            Ok(Self(obj))
        }
    }
}
impl Drop for Ref {
    fn drop(&mut self) {
        unsafe {
            call!(self.0, 2, u32);
        }
    }
}

pub(super) struct Factory(format::Locked<Vec<(bool, Ref)>>);
impl Default for Factory {
    fn default() -> Self {
        Self(format::Locked::new(Vec::new()))
    }
}
impl Factory {
    fn registered(&self, collection: bool, obj: This) -> bool {
        self.0.with(|list| {
            list.iter()
                .any(|(kind, r)| *kind == collection && r.0 == obj)
        })
    }
}
pub(super) unsafe extern "system" fn register<const COLLECTION: bool>(
    this: This,
    obj: This,
) -> i32 {
    if obj.is_null() {
        return INVALID;
    }
    let factory = unsafe { value::<Factory>(this) };
    // Keep application callbacks (including AddRef/Release) outside the lock.
    let mut held = Some(unsafe { Ref::retain(obj) });
    factory.0.with(|list| {
        if list
            .iter()
            .any(|(kind, r)| *kind == COLLECTION && r.0 == obj)
        {
            return ALREADY_REGISTERED;
        }
        if list.try_reserve(1).is_err() {
            return MEMORY;
        }
        list.push((COLLECTION, held.take().unwrap()));
        0
    })
}
pub(super) unsafe extern "system" fn unregister<const COLLECTION: bool>(
    this: This,
    obj: This,
) -> i32 {
    let factory = unsafe { value::<Factory>(this) };
    let removed = factory.0.with(|list| {
        let i = list
            .iter()
            .position(|(kind, r)| *kind == COLLECTION && r.0 == obj)?;
        Some(list.swap_remove(i))
    });
    if removed.is_some() { 0 } else { INVALID }
}

struct File {
    key: Vec<u8>,
    loader: Ref,
}
pub(super) unsafe extern "system" fn reference(
    this: This,
    key: *const u8,
    n: u32,
    loader: This,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if key.is_null() || n == 0 || !unsafe { value::<Factory>(this) }.registered(false, loader) {
        return INVALID;
    }
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(n as usize).is_err() {
        return MEMORY;
    }
    unsafe {
        bytes.extend_from_slice(core::slice::from_raw_parts(key, n as usize));
        create(
            out,
            &FILE_TABLE,
            files::FILE,
            File {
                key: bytes,
                loader: Ref::retain(loader),
            },
        )
    }
}
unsafe extern "system" fn key(this: This, data: *mut *const u8, size: *mut u32) -> i32 {
    if data.is_null() || size.is_null() {
        return POINTER;
    }
    unsafe {
        let file = value::<File>(this);
        data.write(file.key.as_ptr());
        size.write(file.key.len() as u32);
    }
    0
}
unsafe extern "system" fn loader(this: This, out: Out) -> i32 {
    unsafe { value::<File>(this).loader.copy_to(out) }
}
unsafe extern "system" fn analyze(
    this: This,
    supported: *mut i32,
    file: *mut u32,
    face: *mut u32,
    count: *mut u32,
) -> i32 {
    if supported.is_null() || file.is_null() || count.is_null() {
        return POINTER;
    }
    unsafe {
        supported.write(0);
        file.write(0);
        count.write(0);
        if !face.is_null() {
            face.write(5);
        }
        match read(this) {
            Ok(_) => files::analyze(this, supported, file, face, count),
            Err(FILE_FORMAT) => 0,
            Err(e) => e,
        }
    }
}
table!(FILE_TABLE, 6, key, loader, analyze);

/// Snapshot one bounded, validated TrueType outline before the stream
/// releases the fragment. The file remains alive for GetFiles and its key.
pub(super) unsafe fn read(file: This) -> Result<Vec<u8>, i32> {
    unsafe {
        let mut key = ptr::null();
        let mut n = 0;
        let status = call!(file,3,i32,*mut *const u8=>&mut key,*mut u32=>&mut n);
        if status < 0 {
            return Err(status);
        }
        let mut loader = ptr::null_mut();
        let loader = Ref::returned(call!(file,4,i32,Out=>&mut loader), loader)?;
        let mut stream = ptr::null_mut();
        let stream = Ref::returned(
            call!(loader.0,3,i32,*const u8=>key,u32=>n,Out=>&mut stream),
            stream,
        )?;
        let mut size = 0;
        let status = call!(stream.0,5,i32,*mut u64=>&mut size);
        if status < 0 {
            return Err(status);
        }
        if size == 0 {
            return Err(FILE_FORMAT);
        }
        if size > 16 * 1024 * 1024 {
            return Err(UNSUPPORTED);
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size as usize).map_err(|_| MEMORY)?;
        let mut data = ptr::null();
        let mut context = ptr::null_mut();
        let status =
            call!(stream.0,3,i32,*mut *const u8=>&mut data,u64=>0,u64=>size,*mut Ptr=>&mut context);
        if status < 0 {
            return Err(status);
        }
        if !data.is_null() {
            bytes.extend_from_slice(core::slice::from_raw_parts(data, size as usize));
        }
        call!(stream.0,4,(),Ptr=>context);
        deados_truetype::Face::parse(&bytes).map_err(|_| FILE_FORMAT)?;
        Ok(bytes)
    }
}

pub(super) struct Source {
    pub file: Ref,
    pub bytes: Vec<u8>,
}
unsafe fn enumerate(this: This, loader: This, key: Ptr, n: u32) -> Result<Vec<Source>, i32> {
    if (n != 0 && key.is_null()) || !unsafe { value::<Factory>(this) }.registered(true, loader) {
        return Err(INVALID);
    }
    unsafe {
        let mut iter = ptr::null_mut();
        let iter = Ref::returned(
            call!(loader,3,i32,This=>this,Ptr=>key,u32=>n,Out=>&mut iter),
            iter,
        )?;
        let mut sources = Vec::new();
        loop {
            let mut more = 0;
            let status = call!(iter.0,3,i32,*mut i32=>&mut more);
            if status < 0 {
                return Err(status);
            }
            if more == 0 {
                return Ok(sources);
            }
            if sources.len() == 7 {
                return Err(UNSUPPORTED);
            }
            let mut file = ptr::null_mut();
            let file = Ref::returned(call!(iter.0,4,i32,Out=>&mut file), file)?;
            let bytes = read(file.0)?;
            sources.try_reserve(1).map_err(|_| MEMORY)?;
            sources.push(Source { file, bytes });
        }
    }
}
pub(super) unsafe extern "system" fn collection(
    this: This,
    loader: This,
    key: Ptr,
    n: u32,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    match unsafe { enumerate(this, loader, key, n) } {
        Ok(sources) => unsafe { fonts::custom_collection(sources, out) },
        Err(hr) => hr,
    }
}
