//! WGL_ARB_create_context and legacy display list sharing. Each context
//! keeps its window format when it joins a share group.
use super::{Handle, Store, create_context, fail, locked, window};

impl Store {
    fn transfer(&mut self, from: usize, to: usize, retiring: bool) {
        let [a, b] = self.contexts.get_disjoint_mut([from, to]).unwrap();
        debug_assert!(a.owner && !b.owner && a.group == b.group);
        // SAFETY: the WGL lock serializes all GL entry points. The caller
        // has detached pending work. Only members of this group can take
        // its tables, and deletion drops a retiring member under this lock.
        unsafe { a.state.transfer_shared(&mut b.state, retiring) };
        a.owner = false;
        b.owner = true;
    }

    // Different threads can each have a current context in this group.
    // Recheck ownership on every access, not only on wglMakeCurrent.
    pub(super) fn activate(&mut self, index: usize) {
        let c = &self.contexts[index];
        if c.owner {
            return;
        }
        let from = self
            .contexts
            .iter()
            .position(|a| a.group == c.group && a.owner)
            .unwrap();
        if self.pending.is_some_and(|p| p.owner == Some(from)) {
            self.unbind();
        }
        self.transfer(from, index, false);
    }

    pub(super) fn retire(&mut self, index: usize) {
        let c = &self.contexts[index];
        if let Some(peer) = self
            .contexts
            .iter()
            .position(|a| a.group == c.group && a.id != c.id)
        {
            // Recover parked references before dropping the local state.
            self.activate(index);
            self.transfer(index, peer, true);
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglShareLists(source: Handle, destination: Handle) -> i32 {
    locked(|s, _| {
        let Some(group) = s.contexts.iter().find(|c| c.id == source).map(|c| c.group) else {
            return fail(6);
        };
        let Some(i) = s.contexts.iter().position(|c| c.id == destination) else {
            return fail(6);
        };
        if source == destination {
            return 1;
        }
        // On the Intel Windows ICD even a repeated join checks the
        // destination's namespace. A parked member has no tables of its
        // own, so consult the current owner without changing either binding.
        let dest = s.contexts[i].group;
        let owner = s
            .contexts
            .iter()
            .find(|c| c.group == dest && c.owner)
            .unwrap();
        if !owner.state.can_join_group() {
            return fail(0xc00710dd); // NTSTATUS_FROM_WIN32(ERROR_INVALID_OPERATION)
        }
        if dest == group {
            return 1;
        }
        // Never split a live group.
        if s.contexts
            .iter()
            .any(|c| c.group == dest && c.id != destination)
        {
            return fail(0xc00710dd);
        }
        s.contexts[i].group = group;
        s.contexts[i].owner = false;
        1
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglCreateLayerContext(dc: Handle, layer: i32) -> Handle {
    if layer != 0 {
        return fail(87) as Handle;
    }
    create_context(dc, 0)
}

const INVALID_VERSION: u32 = 0x2095;
const INVALID_PROFILE: u32 = 0x2096;

unsafe extern "system" fn create_attribs(
    dc: Handle,
    share: Handle,
    mut attrs: *const i32,
) -> Handle {
    let (mut major, mut minor, mut layer, mut flags, mut profile) = (1, 0, 0, 0, 1);
    // The Windows ICD reports attribute errors as NTSTATUS_FROM_WIN32.
    let reject = |code| fail(0xc0070000 | code) as Handle;
    if !attrs.is_null() {
        loop {
            // SAFETY: WGL callers provide key/value pairs and one zero key.
            let key = unsafe { attrs.read_unaligned() };
            if key == 0 {
                break;
            }
            let value = unsafe { attrs.add(1).read_unaligned() };
            match key {
                0x2091 => major = value,
                0x2092 => minor = value,
                0x2093 => layer = value,
                0x2094 => flags = value,
                0x9126 => profile = value,
                _ => return reject(87),
            }
            attrs = unsafe { attrs.add(2) };
        }
    }
    if !matches!(
        (major, minor),
        (1, 0..=5) | (2, 0..=1) | (3, 0..=3) | (4, 0..=6)
    ) || (major < 3 && flags & 2 != 0)
    {
        return reject(INVALID_VERSION);
    }
    if (major, minor) >= (3, 2) && !matches!(profile, 1 | 2) {
        return reject(INVALID_PROFILE);
    }
    // Keep requests within the experimental version reported by glGetString.
    // There are no debug, forward-compatible or overlay contexts.
    if major > 2 || flags != 0 || layer != 0 {
        return reject(2000);
    }
    create_context(dc, share)
}

unsafe extern "system" fn extensions() -> *const u8 {
    c"WGL_ARB_extensions_string WGL_EXT_extensions_string WGL_ARB_create_context WGL_ARB_pixel_format"
        .as_ptr()
        .cast()
}

unsafe extern "system" fn extensions_for_dc(dc: Handle) -> *const u8 {
    if window(dc) == 0 {
        fail(6);
        return core::ptr::null();
    }
    unsafe { extensions() }
}

pub(super) fn address(key: &[u8]) -> Option<usize> {
    Some(match key {
        b"wglGetExtensionsStringARB" => extensions_for_dc as *const () as usize,
        b"wglGetExtensionsStringEXT" => extensions as *const () as usize,
        b"wglCreateContextAttribsARB" => create_attribs as *const () as usize,
        _ => return None,
    })
}
