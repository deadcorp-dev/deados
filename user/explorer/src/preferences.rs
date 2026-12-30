//! Shell-owned desktop preferences. Apply commits a validated snapshot; the
//! dialog edits a separate copy, and only confirmed modes are saved.
use alloc::{rc::Rc, vec::Vec};
use branding::wallpaper::{Bitmap, COLORS, Sampler, Source};
use core::ptr::null;
use deados_abi::Appearance;
use win32::{files, runtime::wide, *};

pub const NAMES: [&str; 4] = ["(None)", "DeadOS Horizon", "Midnight", "Forest"];
const PATH: &str = "C:\\Users\\Default\\AppData\\Local\\DeadOS\\display.dat";
const MAX_BITMAP: usize = 2_621_440;
// DOD1 byte 7 retains the appearance ID in its low bits. Older records
// have the flag clear, so their Windows 11 taskbars stay centered.
const ALIGN_LEFT: u8 = 0x80;
#[derive(Clone)]
pub struct Custom {
    pub path: Vec<u16>,
    bytes: Rc<Vec<u8>>,
}
#[derive(Clone)]
pub struct Preferences {
    pub background: usize,
    pub placement: usize,
    pub color: usize,
    pub appearance: Appearance,
    pub align_left: bool,
    pub custom: Option<Custom>,
    pub mode: (u32, u32),
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            background: 0,
            placement: 4,
            color: 0,
            appearance: Appearance::Classic,
            align_left: false,
            custom: None,
            mode: (0, 0),
        }
    }
}
impl Preferences {
    pub fn centered(&self) -> bool {
        self.appearance.modern() && !self.align_left
    }

    pub fn sampler(&self, width: u32, height: u32) -> Sampler<'_> {
        let source = match self.background {
            1 => Source::Horizon,
            2 => Source::Midnight,
            3 => Source::Forest,
            4 => self
                .custom
                .as_ref()
                .and_then(|c| Bitmap::parse(&c.bytes))
                .map_or(Source::None, Source::Bitmap),
            _ => Source::None,
        };
        Sampler::new(source, COLORS[self.color], self.placement, width, height)
    }
    pub fn custom(path: Vec<u16>) -> Result<Custom, u32> {
        if path.is_empty() || path.len() > 1024 || path.contains(&0) {
            return Err(87);
        }
        let bytes = files::contents(&path, MAX_BITMAP)?;
        Bitmap::parse(&bytes).ok_or(13u32)?;
        Ok(Custom {
            path,
            bytes: Rc::new(bytes),
        })
    }
    pub fn load() -> Self {
        let mut result = Self::default();
        let Ok(bytes) = files::contents(&wide(PATH), 4096) else {
            return result;
        };
        if bytes.len() < 16
            || bytes[..4] != *b"DOD1"
            || bytes[4] > 4
            || bytes[5] >= 5
            || bytes[6] as usize >= COLORS.len()
            || (bytes.len() - 16) % 2 != 0
        {
            return result;
        }
        result.background = bytes[4] as usize;
        result.placement = bytes[5] as usize;
        result.color = bytes[6] as usize;
        let Some(appearance) = Appearance::from_id((bytes[7] & !ALIGN_LEFT).into()) else {
            return Self::default();
        };
        result.appearance = appearance;
        result.align_left = bytes[7] & ALIGN_LEFT != 0;
        result.mode = (
            u32::from_le_bytes(bytes[8..12].try_into().unwrap()),
            u32::from_le_bytes(bytes[12..16].try_into().unwrap()),
        );
        let path: Vec<u16> = bytes[16..]
            .chunks_exact(2)
            .map(|s| u16::from_le_bytes([s[0], s[1]]))
            .collect();
        if !path.is_empty() {
            result.custom = Self::custom(path).ok();
        }
        if result.background == 4 && result.custom.is_none() {
            result.background = 0;
        }
        result
    }
    pub fn save(&self) -> Result<(), u32> {
        unsafe {
            CreateDirectoryW(
                wide("C:\\Users\\Default\\AppData\\Local\\DeadOS").as_ptr(),
                null(),
            );
        }
        let mut data = Vec::from(*b"DOD1");
        data.extend_from_slice(&[
            self.background as u8,
            self.placement as u8,
            self.color as u8,
            self.appearance as u8 | if self.align_left { ALIGN_LEFT } else { 0 },
        ]);
        data.extend_from_slice(&self.mode.0.to_le_bytes());
        data.extend_from_slice(&self.mode.1.to_le_bytes());
        if let Some(custom) = &self.custom {
            for &unit in &custom.path {
                data.extend_from_slice(&unit.to_le_bytes());
            }
        }
        files::replace(&wide(PATH), &data)
    }
}
