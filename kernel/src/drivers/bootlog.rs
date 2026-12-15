//! Temporary, allocation-free bootstrap scanout. It borrows the validated
//! firmware aperture until the normal display owner begins drawing.
use core::{
    fmt,
    fmt::Write,
    sync::atomic::{AtomicBool, Ordering},
};
use deados_bootinfo::Framebuffer;

// The same licensed UniVGA glyphs used by the Win32 console. No GDI, heap or
// user runtime is needed to report an early boot failure.
const FONT: &[u8; 4096] = include_bytes!("../../../user/win32/src/console_font.bin");
const BACKGROUND: u32 = 0x00101820;
const FOREGROUND: u32 = 0x00e4e9ed;
const ERROR: u32 = 0x00ff9070;

struct Console {
    mode: Framebuffer,
    /// Supervisor mapping of the first pixel at `mode.address`.
    screen: u64,
    column: u32,
    row: u32,
    ink: u32,
}

// A fatal exception may interrupt a write or occur on an AP. Never wait for
// the console from the fatal path; an interrupted writer may never return.
static BUSY: AtomicBool = AtomicBool::new(false);
static mut CONSOLE: Option<Console> = None;

struct Guard;
impl Guard {
    fn acquire() -> Option<Self> {
        BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Self)
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

impl Console {
    fn pixel(&self, x: u32, y: u32, color: u32) {
        let address = self.screen + u64::from(y) * u64::from(self.mode.pitch) + u64::from(x) * 4;
        // SAFETY: begin admits the exact mapped framebuffer. Callers bound
        // coordinates to its dimensions, and the guard excludes other writers.
        unsafe {
            (address as *mut u32).write_volatile(self.mode.convert(color));
        }
    }

    fn clear(&mut self) {
        for y in 0..self.mode.height {
            for x in 0..self.mode.width {
                self.pixel(x, y, BACKGROUND);
            }
        }
        self.column = 0;
        self.row = 0;
    }

    fn newline(&mut self) {
        self.column = 0;
        self.row += 1;
    }

    fn byte(&mut self, byte: u8) {
        if byte == b'\n' {
            self.newline();
            return;
        }
        if self.column == self.mode.width / 8 {
            self.newline();
        }
        // Use a fresh page rather than read back slow device memory. Defer
        // clearing until a glyph needs it, so a terminal line stays visible.
        if self.row >= self.mode.height / 16 {
            self.clear();
        }
        let glyph = &FONT[usize::from(byte) * 16..][..16];
        for (y, bits) in glyph.iter().enumerate() {
            for x in 0..8 {
                let color = if bits & (0x80 >> x) != 0 {
                    self.ink
                } else {
                    BACKGROUND
                };
                self.pixel(self.column * 8 + x, self.row * 16 + y as u32, color);
            }
        }
        self.column += 1;
    }
}

impl Write for Console {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for character in text.chars() {
            let byte = if character == '\n' || character.is_ascii_graphic() || character == ' ' {
                character as u8
            } else {
                b'?'
            };
            self.byte(byte);
        }
        Ok(())
    }
}

/// The boot CPU lends the already mapped, admitted framebuffer once.
/// No normal display access is permitted until finish retires this loan.
pub(crate) unsafe fn begin(mode: Framebuffer, screen: u64) {
    if mode.width < 8 || mode.height < 32 {
        return;
    }
    let _guard = Guard::acquire().expect("boot console owner");
    let mut console = Console {
        mode,
        screen,
        column: 0,
        row: 0,
        ink: FOREGROUND,
    };
    console.clear();
    let _ = writeln!(console, "DeadOS - verbose boot diagnostics\n");
    unsafe {
        (&raw mut CONSOLE).write(Some(console));
    }
}

/// Start the terminal report on a fresh page so it survives a long device log.
pub(crate) fn checkpoint() {
    if let Some(_guard) = Guard::acquire() {
        // SAFETY: the guard exclusively borrows the active console, if any.
        if let Some(console) = unsafe { (&mut *(&raw mut CONSOLE)).as_mut() } {
            console.clear();
        }
    }
}

pub(crate) fn finish() {
    let _guard = Guard::acquire().expect("boot console retirement");
    // SAFETY: the guard excludes all current and future console readers until
    // the None state is published. Desktop scanout can now take ownership.
    unsafe {
        (&raw mut CONSOLE).write(None);
    }
}

pub(crate) fn line(message: fmt::Arguments<'_>) {
    report(message, FOREGROUND);
}

pub(crate) fn fatal(message: fmt::Arguments<'_>) {
    report(message, ERROR);
}

fn report(message: fmt::Arguments<'_>, ink: u32) {
    if let Some(_guard) = Guard::acquire() {
        // SAFETY: the guard is the exclusive console-state loan. After finish
        // the state contains no device pointer; other display owners may draw.
        if let Some(console) = unsafe { (&mut *(&raw mut CONSOLE)).as_mut() } {
            console.ink = ink;
            let _ = writeln!(console, "{message}");
        }
    }
    let _ = writeln!(super::serial::Serial::emergency(), "{message}");
}
