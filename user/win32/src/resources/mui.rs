//! Per-module MUI association and lifetime, using the ordinary data-image API.
use super::{error, tree};
use crate::{FreeLibrary, GetModuleFileNameW, Handle, LoadLibraryExW, modules};
use deados_pe::resources::{Name, mui::Config};
const LANGUAGE: [u16; 5] = [101, 110, 45, 85, 83];
#[derive(Clone, Copy)]
struct View {
    parent: Handle,
    satellite: Handle,
}
static mut VIEWS: [Option<View>; 16] = [None; 16];
unsafe fn config(instance: Handle) -> Result<Option<Config<'static>>, u32> {
    let resources = unsafe { tree(instance) }?;
    match resources.find(Name::Text(&[77, 85, 73]), Name::Id(1), &[0], true) {
        Ok(found) => Config::parse(resources.data(found).map_err(error)?)
            .map(Some)
            .map_err(|_| 15102),
        Err(
            deados_pe::resources::Error::TypeNotFound | deados_pe::resources::Error::NameNotFound,
        ) => Ok(None),
        Err(e) => Err(error(e)),
    }
}
pub(super) unsafe fn existing(instance: Handle) -> Option<Handle> {
    for at in 0..16 {
        if let Some(view) = unsafe { VIEWS[at] } {
            if view.parent == instance && view.satellite != 0 {
                return Some(view.satellite);
            }
        }
    }
    None
}
pub(crate) fn collect_stale() {
    // Called after loader transactions finish, including rollback and no-entry
    // DLL collection. Do not query or free from an active DLL callback.
    for at in 0..16 {
        let Some(view) = (unsafe { VIEWS[at] }) else {
            continue;
        };
        if modules::request(deados_abi::ModuleRequest {
            operation: 5,
            module: view.parent as u64,
            ordinal: 16,
            ..deados_abi::ModuleRequest::default()
        })
        .is_err()
        {
            unsafe {
                VIEWS[at] = None;
                if view.satellite != 0 {
                    FreeLibrary(view.satellite);
                }
            }
        }
    }
}
pub(super) unsafe fn owner(instance: Handle, kind: Name<'_>, language: u16) -> Result<Handle, u32> {
    if instance & 3 != 0 {
        return Ok(instance);
    }
    let Some(main) = unsafe { config(instance) }? else {
        return Ok(instance);
    };
    if !main.is_main() || !main.redirects(kind) {
        return Ok(instance);
    }
    let mut vacant = None;
    for at in 0..16 {
        match unsafe { VIEWS[at] } {
            Some(view) if view.parent == instance => {
                if view.satellite == 0 && matches!(language, 0 | 9 | 0x409) {
                    return Err(15105);
                }
                return if matches!(language, 0 | 0x409) {
                    Ok(view.satellite)
                } else {
                    Err(15100)
                };
            }
            None => {
                vacant = Some(at);
            }
            _ => {}
        }
    }
    if !matches!(language, 0 | 0x409) {
        return Err(15100);
    }
    let at = vacant.ok_or(8u32)?;
    let mut original = [0u16; 512];
    let length = unsafe { GetModuleFileNameW(instance, original.as_mut_ptr(), 512) } as usize;
    if length == 0 {
        return Err(unsafe { crate::GetLastError() });
    }
    let split = original[..length]
        .iter()
        .rposition(|u| *u == 92)
        .ok_or(126u32)?
        + 1;
    if length + 10 >= 512 {
        return Err(206);
    }
    let mut path = [0u16; 512];
    path[..split].copy_from_slice(&original[..split]);
    path[split..split + 5].copy_from_slice(&LANGUAGE);
    path[split + 5] = 92;
    path[split + 6..length + 6].copy_from_slice(&original[split..length]);
    path[length + 6..length + 10].copy_from_slice(&[46, 109, 117, 105]);
    let satellite = unsafe { LoadLibraryExW(path.as_ptr(), 0, 0x60) };
    if satellite == 0 {
        let problem = unsafe { crate::GetLastError() };
        if !matches!(problem, 2 | 3 | 126 | 193) {
            return Err(problem);
        }
    }
    let valid = if satellite == 0 {
        false
    } else {
        unsafe { config(satellite) }
            .ok()
            .flatten()
            .is_some_and(|candidate| {
                !candidate.is_main()
                    && candidate.association() == main.association()
                    && candidate.matches_language(&LANGUAGE)
            })
    };
    if valid {
        unsafe {
            VIEWS[at] = Some(View {
                parent: instance,
                satellite,
            })
        };
        return Ok(satellite);
    }
    if satellite != 0 {
        unsafe { FreeLibrary(satellite) };
    }
    if main.internal_fallback() {
        return Ok(instance);
    }
    unsafe {
        VIEWS[at] = Some(View {
            parent: instance,
            satellite: 0,
        })
    };
    Err(15100)
}
