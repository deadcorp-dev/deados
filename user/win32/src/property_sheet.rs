//! Modal Unicode property sheets using USER dialogs and the tab control.
use crate::*;
use alloc::vec::Vec;
use core::{ffi::c_void, mem::offset_of, ptr};
use deados_bindings::{
    SrwLock,
    comctl32::{InitCommonControls, NotifyHeader, TCN_SELCHANGE, TCN_SELCHANGING, TabItem},
};

type Callback = unsafe extern "system" fn(Handle, u32, *mut Page) -> u32;
// V1 prefixes. Retain the entire variable-size page for WM_INITDIALOG.
#[repr(C)]
pub struct Page {
    size: u32,
    flags: u32,
    instance: Handle,
    template: *const u16,
    icon: Handle,
    title: *const u16,
    procedure: Option<WindowProc>,
    parameter: isize,
    callback: Option<Callback>,
    parent_refs: *mut u32,
}
#[repr(C)]
pub struct Header {
    size: u32,
    flags: u32,
    parent: Handle,
    instance: Handle,
    icon: Handle,
    title: *const u16,
    count: u32,
    start: usize,
    pages: *const Handle,
    callback: Option<unsafe extern "system" fn(Handle, u32, isize) -> i32>,
}
#[repr(C)]
struct Notification {
    header: NotifyHeader,
    param: isize,
}
const _: () = {
    const W: usize = size_of::<Handle>();
    assert!(size_of::<Page>() == 8 + 8 * W && offset_of!(Page, parameter) == 8 + 5 * W);
    assert!(size_of::<Header>() == 8 + 8 * W && offset_of!(Header, pages) == 8 + 6 * W);
    assert!(size_of::<Notification>() == 4 * W);
};
struct Owned {
    words: Vec<usize>,
    title: Vec<u16>,
    window: Handle,
}
impl Owned {
    fn page(&self) -> &Page {
        unsafe { &*self.words.as_ptr().cast() }
    }
    fn callback(&self, event: u32) -> u32 {
        if self.page().flags & 128 != 0
            && let Some(f) = self.page().callback
        {
            return unsafe { f(0, event, self.words.as_ptr().cast_mut().cast()) };
        }
        1
    }
    unsafe fn copy(raw: *const Page) -> Result<Self, u32> {
        if raw.is_null() {
            return Err(87);
        }
        let n = unsafe { raw.cast::<u32>().read_unaligned() } as usize;
        if !(size_of::<Page>()..=65536).contains(&n) {
            return Err(87);
        }
        let mut words = Vec::<usize>::new();
        let count = n.div_ceil(size_of::<usize>());
        words.try_reserve_exact(count).map_err(|_| 8u32)?;
        words.resize(count, 0);
        unsafe { ptr::copy_nonoverlapping(raw.cast::<u8>(), words.as_mut_ptr().cast(), n) }
        let page = unsafe { &mut *words.as_mut_ptr().cast::<Page>() };
        if page.procedure.is_none()
            || page.template.is_null()
            || page.flags & 64 != 0 && page.parent_refs.is_null()
        {
            return Err(87);
        }
        let mut title = Vec::new();
        if page.flags & 8 != 0 {
            title = unsafe { caption(page.instance, page.title) }?;
            page.title = title.as_ptr();
        }
        if page.flags & 64 != 0 {
            unsafe { *page.parent_refs = (*page.parent_refs).wrapping_add(1) }
        }
        let result = Self {
            words,
            title,
            window: 0,
        };
        result.callback(0);
        Ok(result)
    }
    fn template(&self) -> Result<(*const c_void, usize), u32> {
        let p = self.page();
        if p.flags & 1 != 0 {
            return Ok((p.template.cast(), 65536));
        }
        unsafe {
            let resource = FindResourceW(p.instance, p.template, 5usize as *const u16);
            if resource == 0 {
                return Err(1814);
            }
            let data = LoadResource(p.instance, resource);
            if data == 0 {
                return Err(1814);
            }
            Ok((
                data as *const c_void,
                SizeofResource(p.instance, resource) as usize,
            ))
        }
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        self.callback(1);
        let p = self.page();
        if p.flags & 64 != 0 {
            unsafe { *p.parent_refs = (*p.parent_refs).wrapping_sub(1) }
        }
    }
}
unsafe fn caption(instance: Handle, name: *const u16) -> Result<Vec<u16>, u32> {
    if name.is_null() {
        return Ok(alloc::vec![0]);
    }
    if name.addr() <= 65535 {
        let mut text = alloc::vec![0u16;256];
        let n = unsafe { LoadStringW(instance, name.addr() as u32, text.as_mut_ptr(), 256) };
        if n <= 0 {
            return Err(1814);
        }
        text.truncate(n as usize + 1);
        return Ok(text);
    }
    let mut result = unsafe { process::units(name, 32767) }
        .ok_or(87u32)?
        .to_vec();
    result.push(0);
    Ok(result)
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut PAGES: [Option<Owned>; 64] = [const { None }; 64];
fn registry<T>(op: impl FnOnce(&mut [Option<Owned>]) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let result = op(&mut *(&raw mut PAGES));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}
fn take(id: Handle) -> Option<Owned> {
    registry(|slots| {
        slots
            .iter_mut()
            .find(|p| p.as_ref().is_some_and(|o| o.words.as_ptr().addr() == id))?
            .take()
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreatePropertySheetPageW(input: *const Page) -> Handle {
    let mut owned = match unsafe { Owned::copy(input) } {
        Ok(v) => Some(v),
        Err(e) => {
            unsafe { SetLastError(e) };
            return 0;
        }
    };
    let h = registry(|slots| {
        let slot = slots.iter_mut().find(|s| s.is_none())?;
        *slot = owned.take();
        Some(slot.as_ref()?.words.as_ptr().addr())
    });
    h.unwrap_or_else(|| {
        unsafe { SetLastError(8) };
        0
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DestroyPropertySheetPage(id: Handle) -> i32 {
    if take(id).is_some() {
        1
    } else {
        unsafe { SetLastError(6) };
        0
    }
}

struct Sheet {
    pages: Vec<Owned>,
    index: usize,
    tabs: Handle,
    header: *const Header,
}
const TAB_ID: usize = 12320;
const USER: i32 = (2 * size_of::<Handle>()) as i32;
unsafe fn notify(parent: Handle, page: Handle, code: i32, param: isize) -> isize {
    let msg = Notification {
        header: NotifyHeader {
            window: parent as *mut _,
            id: 0,
            code: code as u32,
        },
        param,
    };
    unsafe { SendMessageW(page, 0x4e, 0, (&raw const msg) as isize) }
}
unsafe fn init(h: Handle, s: *mut Sheet) -> Result<(), u32> {
    unsafe {
        let header = &*(*s).header;
        let mut rc = Rect::default();
        GetClientRect(h, &mut rc);
        let tabs = CreateWindowExW(
            0,
            wide::<16>("SysTabControl32\0").as_ptr(),
            ptr::null(),
            0x50010000,
            8,
            8,
            rc.right - 16,
            rc.bottom - 54,
            h,
            TAB_ID,
            header.instance,
            ptr::null(),
        );
        if tabs == 0 {
            return Err(GetLastError());
        }
        (*s).tabs = tabs;
        if header.flags & 256 != 0
            && let Some(cb) = header.callback
        {
            cb(h, 1, 0);
        }
        for i in 0..(*s).pages.len() {
            let owned = &mut (&mut (*s).pages)[i];
            let item = TabItem {
                mask: 1,
                state: 0,
                state_mask: 0,
                text: owned.title.as_mut_ptr(),
                text_max: 0,
                image: 0,
                parameter: 0,
            };
            if SendMessageW(tabs, 0x133e, i, (&raw const item) as isize) < 0 {
                return Err(8);
            }
            if owned.callback(2) == 0 {
                return Err(1223);
            }
            let (template, size) = owned.template()?;
            let p = owned.page();
            let child = modal::modeless(
                p.instance,
                template,
                h,
                p.procedure,
                owned.words.as_ptr() as isize,
                size,
            );
            if child == 0 {
                return Err(GetLastError());
            }
            owned.window = child;
            SetWindowPos(child, 0, 14, 34, rc.right - 28, rc.bottom - 87, 0x10);
            ShowWindow(child, 0);
        }
        SendMessageW(tabs, 0x130c, (*s).index, 0);
        activate(h, s, (*s).index);
        Ok(())
    }
}
unsafe fn activate(h: Handle, s: *mut Sheet, i: usize) {
    unsafe {
        if i >= (*s).pages.len() {
            return;
        }
        let old = (&(*s).pages)[(*s).index].window;
        let new = (&(*s).pages)[i].window;
        if old != new {
            ShowWindow(old, 0);
        }
        (*s).index = i;
        ShowWindow(new, 5);
        notify(h, new, -200, 0);
    }
}
unsafe extern "system" fn procedure(h: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == 0x110 {
            SetWindowLongPtrW(h, USER, lp);
            if let Err(e) = init(h, lp as *mut Sheet) {
                SetLastError(e);
                EndDialog(h, -1);
            }
            return 1;
        }
        let s = GetWindowLongPtrW(h, USER) as *mut Sheet;
        if s.is_null() {
            return 0;
        }
        let page = (&(*s).pages)[(*s).index].window;
        match msg {
            0x4e if wp == TAB_ID && lp != 0 => {
                let code = (*(lp as *const NotifyHeader)).code;
                if code == TCN_SELCHANGING && notify(h, page, -201, 0) != 0 {
                    SetWindowLongPtrW(h, 0, 1);
                    return 1;
                }
                if code == TCN_SELCHANGE {
                    activate(h, s, SendMessageW((*s).tabs, 0x130b, 0, 0) as usize);
                }
            }
            0x111 if matches!(wp as u16, 1 | 2 | 0x3021) => {
                let cancel = wp as u16 == 2;
                if notify(h, page, if cancel { -209 } else { -201 }, 0) != 0 {
                    return 1;
                }
                for p in &(*s).pages {
                    let reply = notify(
                        h,
                        p.window,
                        if cancel { -203 } else { -202 },
                        (wp as u16 == 1) as isize,
                    );
                    if !cancel && reply != 0 {
                        return 1;
                    }
                }
                if wp as u16 != 0x3021 {
                    EndDialog(h, if cancel { 0 } else { 1 });
                }
                return 1;
            }
            _ => {}
        }
        0
    }
}
unsafe fn show(header: &Header) -> Result<isize, u32> {
    if header.count == 0 || header.count > 7 || header.pages.is_null() {
        return Err(87);
    }
    if header.flags & (32 | 64 | 1024 | 0x1002000 | 0x400000) != 0 {
        return Err(50);
    }
    let mut pages = Vec::new();
    pages
        .try_reserve_exact(header.count as usize)
        .map_err(|_| 8u32)?;
    let mut source = header.pages;
    let (mut width, mut height) = (190i16, 80i16);
    for _ in 0..header.count {
        let owned = if header.flags & 8 != 0 {
            let p = unsafe { Owned::copy(source.cast()) }?;
            source = unsafe { source.byte_add(p.page().size as usize) };
            p
        } else {
            let h = unsafe { source.read() };
            source = unsafe { source.add(1) };
            take(h).ok_or(6u32)?
        };
        pages.push(owned);
    }
    for p in &mut pages {
        let (template, n) = p.template()?;
        let t = unsafe { template::parse(template, n) }.map_err(|_| 87u32)?;
        if t.style & 0x40000000 == 0 {
            return Err(50);
        }
        width = width.max(t.rect[2]);
        height = height.max(t.rect[3]);
        if p.title.is_empty() {
            p.title = match t.title {
                template::Value::Text(name) => unsafe { caption(p.page().instance, name) }?,
                _ => alloc::vec![0],
            };
        }
    }
    if width > 2000 || height > 2000 {
        return Err(87);
    }
    let title = unsafe { caption(header.instance, header.title) }?;
    let apply = header.flags & 128 == 0;
    let mut b = builder::Builder::new(
        [0, 0, width + 22, height + 60],
        &title[..title.len() - 1],
        if apply { 3 } else { 2 },
    )?;
    let right = width + 16;
    for (i, (id, name)) in [(1, "OK"), (2, "Cancel"), (0x3021, "Apply")]
        .into_iter()
        .take(if apply { 3 } else { 2 })
        .enumerate()
    {
        let x = right - 50 - 54 * ((if apply { 2 } else { 1 }) - i as i16);
        b.item(
            0x80,
            id,
            0x10000 + u32::from(id == 1),
            [x, height + 38, 50, 15],
            &name.encode_utf16().collect::<Vec<_>>(),
        )?;
    }
    let mut sheet = Sheet {
        pages,
        index: if header.start < header.count as usize {
            header.start
        } else {
            0
        },
        tabs: 0,
        header,
    };
    unsafe {
        if InitCommonControlsEx(&InitCommonControls {
            size: 8,
            classes: 8,
        }) == 0
        {
            return Err(GetLastError());
        }
        Ok(DialogBoxIndirectParamW(
            header.instance,
            b.pointer(),
            header.parent,
            Some(procedure),
            (&raw mut sheet) as isize,
        ))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PropertySheetW(header: *const Header) -> isize {
    if header.is_null() || (unsafe { header.cast::<u32>().read() } as usize) < size_of::<Header>() {
        unsafe { SetLastError(87) };
        return -1;
    }
    unsafe { show(&*header) }.unwrap_or_else(|e| {
        unsafe { SetLastError(e) };
        -1
    })
}
