//! Runtime I/O ownership; init constructs it, shutdown quiesces real backends.
use crate::drivers::{display::Display, input::Controller, serial::Serial, storage::Ata};
use core::fmt::Write;
use deados_kernel::io::{
    fs::Mounted,
    pnp::{DeviceId, Manager},
};
pub(crate) type DataVolume = Mounted<'static, Ata>;
pub(crate) struct Devices {
    pub(crate) manager: Manager<3>,
    pub(crate) display: DeviceId,
    pub(crate) input: DeviceId,
    pub(crate) storage: DeviceId,
}
impl Devices {
    /// Project the retained PnP owner state, not simulated PCI inventory.
    pub(crate) fn query(&self, index: usize) -> Option<deados_abi::DeviceQuery> {
        use deados_kernel::io::pnp::State;
        let node = self.manager.devices().nth(index)?;
        let (description, class) = match node.hardware {
            "DEADOS\\BOOTDISPLAY" => ("Firmware framebuffer", "Display"),
            "DEADOS\\I8042" => ("i8042 keyboard and mouse controller", "System"),
            "DEADOS\\ATA_PIO" => ("Primary ATA PIO controller", "hdc"),
            _ => (node.hardware, "Unknown"),
        };
        let (status, problem) = match node.state {
            State::Started => (0x0000000a, 0),
            State::Disabled => (0x400, 22),
            State::Failed => (0x400, 10),
            State::Absent => (0x400, 24),
            _ => (0, 0),
        };
        fn copy<const N: usize>(text: &str) -> [u16; N] {
            let mut units = [0; N];
            for (unit, byte) in units[..N - 1].iter_mut().zip(text.bytes()) {
                *unit = u16::from(byte);
            }
            units
        }
        Some(deados_abi::DeviceQuery {
            devinst: index as u32 + 1,
            present: u32::from(node.state != State::Absent),
            status,
            problem,
            instance: copy(node.instance),
            hardware: copy(node.hardware),
            service: copy(node.service.unwrap_or("")),
            description: copy(description),
            class: copy(class),
        })
    }
    /// Terminal handoff: no further scheduler/input/I/O work can run afterwards.
    pub(crate) fn quiesce(
        &mut self,
        display: &mut Display,
        input: &mut Controller,
        storage: Option<&mut DataVolume>,
    ) {
        if let Some(storage) = storage {
            self.manager
                .stop(self.storage, || {
                    storage.store.flush().map_err(|_| 0xc0000185)
                })
                .expect("data-device quiescence");
        }
        self.manager
            .stop(self.input, || input.stop().map_err(|_| 0xc0000185))
            .expect("input quiescence");
        self.manager
            .stop(self.display, || {
                display.clear(0);
                Ok(())
            })
            .expect("display quiescence");
        for device in self.manager.devices() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: device stopped instance={} state={:?}",
                device.instance,
                device.state
            );
        }
    }
}
