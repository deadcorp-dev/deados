//! Shared ShellAboutW over the Shell32 resource and ordinary USER controls.
//! The presentation is adapted from the project's original About application.
mod paint;
use crate::shell_ui::{resource_text, substitute, terminated};
use crate::*;
use alloc::{string::ToString, vec::Vec};

struct About {
    title: Vec<u16>,
    display: Option<Vec<u16>>,
    version: Vec<u16>,
    compatibility: Vec<u16>,
    other: Option<Vec<u16>>,
}
unsafe extern "system" fn dialog(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match message {
            0x110 => {
                SetWindowLongPtrW(window, 16, lp);
                let context = &*(lp as *const About);
                SetWindowTextW(window, context.title.as_ptr());
                if let Some(display) = &context.display {
                    SetWindowTextW(GetDlgItem(window, 100), display.as_ptr());
                }
                SetWindowTextW(GetDlgItem(window, 101), context.version.as_ptr());
                SetWindowTextW(GetDlgItem(window, 102), context.compatibility.as_ptr());
                if let Some(other) = &context.other {
                    SetWindowTextW(GetDlgItem(window, 103), other.as_ptr());
                }
                1
            }
            WM_PAINT => {
                let mut paint = PaintStruct::new();
                let dc = BeginPaint(window, &mut paint);
                if dc != 0 {
                    paint::paint(window, dc);
                }
                EndPaint(window, &paint);
                1
            }
            0x138 => {
                SetTextColor(wp, GetSysColor(18));
                SetBkColor(wp, GetSysColor(15));
                GetSysColorBrush(15) as isize
            }
            0x111 if matches!(wp as u16, 1 | 2) => {
                EndDialog(window, wp as u16 as isize);
                1
            }
            _ => 0,
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ShellAboutW(
    parent: Handle,
    app: *const u16,
    other: *const u16,
    icon: Handle,
) -> i32 {
    let result = (|| -> Result<i32, u32> {
        if app.is_null() {
            return Err(87);
        }
        // Icon handles need the common icon-object path; do not pretend a
        // caller-supplied icon was drawn when that path is not yet available.
        if icon != 0 {
            return Err(50);
        }
        let app = unsafe { process::units(app, 201) }.ok_or(87u32)?;
        let other = if other.is_null() {
            None
        } else {
            Some(terminated(
                unsafe { process::units(other, 32767) }
                    .ok_or(87u32)?
                    .to_vec(),
            ))
        };
        const DLL: [u16; 12] = abi::ascii_wide("shell32.dll\0");
        let instance = unsafe { GetModuleHandleW(DLL.as_ptr()) };
        if instance == 0 {
            return Err(126);
        }
        let mut version = OsVersionInfo::new();
        if unsafe { RtlGetVersion(&mut version) } < 0 {
            return Err(31);
        }
        let build: Vec<u16> = version.build.to_string().encode_utf16().collect();
        let major: Vec<u16> = version.major.to_string().encode_utf16().collect();
        let minor: Vec<u16> = version.minor.to_string().encode_utf16().collect();
        let release: Vec<u16> = env!("CARGO_PKG_VERSION").encode_utf16().collect();
        let split = app.iter().position(|u| *u == 35);
        let title = if let Some(at) = split {
            terminated(app[..at].to_vec())
        } else {
            substitute(&unsafe { resource_text(instance, 200) }?, &[app])
        };
        let context = About {
            title,
            display: split.map(|at| terminated(app[at + 1..].to_vec())),
            version: substitute(
                &unsafe { resource_text(instance, 201) }?,
                &[&release, &build],
            ),
            compatibility: substitute(&unsafe { resource_text(instance, 202) }?, &[&major, &minor]),
            other,
        };
        let code = unsafe {
            DialogBoxParamW(
                instance,
                100usize as *const u16,
                parent,
                Some(dialog),
                (&raw const context) as isize,
            )
        };
        if code < 0 {
            return Err(unsafe { GetLastError() });
        }
        Ok(i32::from(code != 0))
    })();
    match result {
        Ok(code) => code,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
