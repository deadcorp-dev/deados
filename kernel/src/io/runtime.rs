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
