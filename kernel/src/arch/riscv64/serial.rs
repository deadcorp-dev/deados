//! The console, which every hart shares one line at a time.
use super::{
    lock::{Guard, Lock},
    sbi,
};
use core::{
    fmt::{self, Write},
    ptr::{read_volatile, write_volatile},
};
use deados_bootinfo::fdt::platform;

/// Terminals expect a carriage return before each line feed.
pub(super) fn lines(text: &str, mut byte: impl FnMut(u8) -> fmt::Result) -> fmt::Result {
    for value in text.bytes() {
        if value == b'\n' {
            byte(b'\r')?;
        }
        byte(value)?;
    }
    Ok(())
}

/// The board's UART. Its line settings belong to the firmware, which has
/// already used it. The K1's variant also keeps its enable bit in the
/// interrupt register, so only the transmit registers are touched. The base
/// is where paging.rs mapped the registers.
struct Uart(platform::Serial);

impl Uart {
    fn register(&self, index: u64) -> usize {
        (self.0.base + (index << self.0.shift)) as usize
    }

    fn byte(&self, byte: u8) -> fmt::Result {
        let (data, status) = (self.register(0), self.register(5));
        // No unbounded wait if the device never becomes ready.
        for _ in 0..1_000_000 {
            // SAFETY: the device tree describes these registers, with this
            // spacing and width.
            let ready = unsafe {
                if self.0.width == 4 {
                    read_volatile(status as *const u32)
                } else {
                    u32::from(read_volatile(status as *const u8))
                }
            } & 0x20;
            if ready != 0 {
                // SAFETY: as above.
                unsafe {
                    if self.0.width == 4 {
                        write_volatile(data as *mut u32, u32::from(byte));
                    } else {
                        write_volatile(data as *mut u8, byte);
                    }
                }
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(fmt::Error)
    }
}

impl Write for Uart {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        lines(text, |byte| self.byte(byte))
    }
}

/// Use the board's UART, and the firmware's console if it has none we know.
enum Console {
    Uart(Uart),
    Firmware(sbi::Console),
}

impl Write for Console {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        match self {
            Self::Uart(uart) => uart.write_str(text),
            Self::Firmware(console) => console.write_str(text),
        }
    }
}

static CONSOLE: Lock<Console> = Lock::new(Console::Firmware(sbi::Console));

/// Use a UART from now on. Its base is a mapped address.
pub(super) fn use_uart(uart: platform::Serial) {
    *CONSOLE.lock() = Console::Uart(Uart(uart));
}

/// Print one line of the boot log.
pub(super) fn log(line: fmt::Arguments<'_>) {
    let _ = writeln!(Serial::emergency(), "deados: riscv64 {line}");
}

/// Exclusive use of the console, so drop it after each line. Fatal reports go
/// to the firmware's console instead, which needs no lock.
pub(crate) struct Serial(Guard<'static, Console>);

impl Serial {
    /// The name is the AMD64 console's.
    pub(crate) fn emergency() -> Self {
        Self(CONSOLE.lock())
    }
}

impl Write for Serial {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.write_str(text)
    }
}
