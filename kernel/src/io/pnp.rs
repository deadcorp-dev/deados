//! Built-in device matching, exclusive resources and synchronous lifetimes.
//! Backends perform hardware work inside start/stop; configuration alone never
//! establishes a started device. The selected firmware profile has no hotplug.
use crate::registry::Registry;
use core::sync::atomic::{AtomicU64, Ordering};

static NEXT_DOMAIN: AtomicU64 = AtomicU64::new(1);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resource {
    Ports { start: u16, count: u32 },
    Memory { start: u64, bytes: u64 },
}
impl Resource {
    fn extent(self) -> Result<(bool, u64, u64), Error> {
        let (memory, start, bytes) = match self {
            Self::Ports { start, count } => (false, u64::from(start), u64::from(count)),
            Self::Memory { start, bytes } => (true, start, bytes),
        };
        let end = start.checked_add(bytes).ok_or(Error::Resource)?;
        if bytes == 0 || !memory && end > 65536 {
            return Err(Error::Resource);
        }
        Ok((memory, start, end))
    }
    fn overlaps(self, other: Self) -> bool {
        let (a, start, end) = self.extent().unwrap();
        let (b, other_start, other_end) = other.extent().unwrap();
        a == b && start < other_end && other_start < end
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Discovered,
    Starting,
    Started,
    Absent,
    Disabled,
    Stopping,
    Stopped,
    Failed,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Capacity,
    Identity,
    State,
    Configuration,
    Disabled,
    Resource,
    Driver(u32),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceId {
    domain: u64,
    index: usize,
}
#[derive(Clone, Copy, Debug)]
pub struct Device {
    pub instance: &'static str,
    pub hardware: &'static str,
    pub service: Option<&'static str>,
    pub state: State,
    pub failure: Option<Error>,
    resources: [Option<Resource>; 4],
    reserved: bool,
}
pub struct Manager<const N: usize> {
    domain: u64,
    devices: [Option<Device>; N],
}
impl<const N: usize> Manager<N> {
    pub fn new() -> Result<Self, Error> {
        let mut current = NEXT_DOMAIN.load(Ordering::Relaxed);
        let domain = loop {
            let next = current.checked_add(1).ok_or(Error::Capacity)?;
            match NEXT_DOMAIN.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break current,
                Err(actual) => current = actual,
            }
        };
        Ok(Self {
            domain,
            devices: [None; N],
        })
    }
    pub fn discover(
        &mut self,
        instance: &'static str,
        hardware: &'static str,
        resources: &[Resource],
    ) -> Result<DeviceId, Error> {
        if instance.is_empty()
            || hardware.is_empty()
            || !instance.is_ascii()
            || !hardware.is_ascii()
            || instance.contains('\0')
            || hardware.contains('\0')
            || self
                .devices
                .iter()
                .flatten()
                .any(|d| d.instance.eq_ignore_ascii_case(instance))
        {
            return Err(Error::Identity);
        }
        if resources.len() > 4 {
            return Err(Error::Capacity);
        }
        for (index, resource) in resources.iter().enumerate() {
            resource.extent()?;
            if resources[..index].iter().any(|r| r.overlaps(*resource)) {
                return Err(Error::Resource);
            }
        }
        let index = self
            .devices
            .iter()
            .position(Option::is_none)
            .ok_or(Error::Capacity)?;
        let mut stored = [None; 4];
        for (out, resource) in stored.iter_mut().zip(resources) {
            *out = Some(*resource);
        }
        self.devices[index] = Some(Device {
            instance,
            hardware,
            service: None,
            state: State::Discovered,
            failure: None,
            resources: stored,
            reserved: false,
        });
        Ok(DeviceId {
            domain: self.domain,
            index,
        })
    }
    pub fn device(&self, id: DeviceId) -> Result<&Device, Error> {
        if id.domain != self.domain {
            return Err(Error::Identity);
        }
        self.devices
            .get(id.index)
            .and_then(Option::as_ref)
            .ok_or(Error::Identity)
    }
    pub fn devices(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().flatten()
    }
    /// Resolve a built-in service against the real mounted SYSTEM hive before
    /// touching hardware. Only a successful backend call publishes Started.
    pub fn start<T>(
        &mut self,
        id: DeviceId,
        registry: &Registry<'_, 2>,
        service: &'static str,
        backend: impl FnOnce() -> Result<Option<T>, u32>,
    ) -> Result<Option<T>, Error> {
        let hardware = self.device(id)?.hardware;
        let configuration = configuration(registry, service, hardware);
        self.start_checked(id, service, configuration, backend)
    }
    fn start_checked<T>(
        &mut self,
        id: DeviceId,
        service: &'static str,
        configuration: Result<(), Error>,
        backend: impl FnOnce() -> Result<Option<T>, u32>,
    ) -> Result<Option<T>, Error> {
        let device = *self.device(id)?;
        if !matches!(device.state, State::Discovered | State::Stopped) {
            return Err(Error::State);
        }
        if let Err(error) = configuration {
            let device = self.devices[id.index].as_mut().unwrap();
            device.service = Some(service);
            device.state = if error == Error::Disabled {
                State::Disabled
            } else {
                State::Failed
            };
            device.failure = Some(error);
            return Err(error);
        }
        if self.devices.iter().flatten().any(|other| {
            other.reserved
                && device
                    .resources
                    .iter()
                    .flatten()
                    .any(|r| other.resources.iter().flatten().any(|o| r.overlaps(*o)))
        }) {
            return Err(Error::Resource);
        }
        let device = self.devices[id.index].as_mut().unwrap();
        device.service = Some(service);
        device.state = State::Starting;
        device.reserved = true;
        match backend() {
            Ok(Some(owner)) => {
                device.state = State::Started;
                device.failure = None;
                Ok(Some(owner))
            }
            Ok(None) => {
                device.state = State::Absent;
                device.reserved = false;
                Ok(None)
            }
            Err(status) => {
                // A failed start may have changed hardware. Keep resources
                // reserved; another backend cannot reuse partially owned ports.
                device.state = State::Failed;
                device.failure = Some(Error::Driver(status));
                Err(Error::Driver(status))
            }
        }
    }
    pub fn stop(
        &mut self,
        id: DeviceId,
        backend: impl FnOnce() -> Result<(), u32>,
    ) -> Result<(), Error> {
        if self.device(id)?.state != State::Started {
            return Err(Error::State);
        }
        let device = self.devices[id.index].as_mut().unwrap();
        device.state = State::Stopping;
        match backend() {
            Ok(()) => {
                device.state = State::Stopped;
                device.reserved = false;
                device.failure = None;
                Ok(())
            }
            Err(status) => {
                device.state = State::Failed;
                device.failure = Some(Error::Driver(status));
                Err(Error::Driver(status))
            }
        }
    }
}
fn configuration(registry: &Registry<'_, 2>, service: &str, hardware: &str) -> Result<(), Error> {
    const PREFIX: &str = "\\Registry\\Machine\\System\\CurrentControlSet\\Services\\";
    if service.is_empty()
        || service.len() > 64
        || !service
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(Error::Configuration);
    }
    let mut path = [0; 160];
    for (out, byte) in path.iter_mut().zip(PREFIX.bytes().chain(service.bytes())) {
        *out = u16::from(byte);
    }
    let key = registry
        .open(None, &path[..PREFIX.len() + service.len()], true)
        .map_err(|_| Error::Configuration)?;
    let dword = |name: &str| -> Result<u32, Error> {
        let mut units = [0; 8];
        for (out, byte) in units.iter_mut().zip(name.bytes()) {
            *out = u16::from(byte);
        }
        let value = key
            .value(&units[..name.len()], true)
            .map_err(|_| Error::Configuration)?;
        if value.kind() != 4 || value.data().len() != 4 {
            return Err(Error::Configuration);
        }
        let mut bytes = [0; 4];
        value
            .data()
            .copy_to(&mut bytes)
            .map_err(|_| Error::Configuration)?;
        Ok(u32::from_le_bytes(bytes))
    };
    if dword("Type")? != 1 {
        return Err(Error::Configuration);
    }
    match dword("Start")? {
        0 | 1 | 3 => {}
        4 => return Err(Error::Disabled),
        _ => return Err(Error::Configuration),
    }
    let name = deados_abi::ascii_wide::<10>("HardwareID");
    let value = key.value(&name, true).map_err(|_| Error::Configuration)?;
    let data = value.data();
    if value.kind() != 1 || data.len() != 2 * (hardware.len() + 1) || hardware.len() > 128 {
        return Err(Error::Configuration);
    }
    let mut bytes = [0; 258];
    let count = data.copy_to(&mut bytes).map_err(|_| Error::Configuration)?;
    if bytes[count - 2..count] != [0, 0]
        || !bytes[..count - 2]
            .chunks_exact(2)
            .zip(hardware.bytes())
            .all(|(pair, b)| pair[1] == 0 && pair[0].eq_ignore_ascii_case(&b))
    {
        return Err(Error::Configuration);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    const PORTS: [Resource; 1] = [Resource::Ports {
        start: 0x60,
        count: 1,
    }];
    #[test]
    fn real_backend_outcome_and_quiescence_control_resource_lifetime() {
        let mut manager = Manager::<3>::new().unwrap();
        let first = manager.discover("ROOT\\A\\0", "A", &PORTS).unwrap();
        let second = manager.discover("ROOT\\B\\0", "B", &PORTS).unwrap();
        let absent = manager
            .discover(
                "ROOT\\C\\0",
                "C",
                &[Resource::Ports {
                    start: 0x64,
                    count: 1,
                }],
            )
            .unwrap();
        assert_eq!(
            manager.start_checked(first, "a", Ok(()), || Ok(Some(7))),
            Ok(Some(7))
        );
        assert_eq!(
            manager.start_checked(second, "b", Ok(()), || panic!("conflicting backend called")),
            Err::<Option<()>, _>(Error::Resource)
        );
        assert_eq!(
            manager.start_checked(absent, "c", Ok(()), || Ok(None::<()>)),
            Ok(None)
        );
        assert_eq!(manager.device(absent).unwrap().state, State::Absent);
        manager.stop(first, || Ok(())).unwrap();
        assert_eq!(manager.device(first).unwrap().state, State::Stopped);
        assert_eq!(
            manager.start_checked(second, "b", Ok(()), || Ok(Some(8))),
            Ok(Some(8))
        );
        assert_eq!(
            manager.start_checked(first, "a", Ok(()), || panic!(
                "stopped resource still overlaps"
            )),
            Err::<Option<()>, _>(Error::Resource)
        );
        assert_eq!(
            manager.stop(second, || Err(0xc0000185)),
            Err(Error::Driver(0xc0000185))
        );
        assert_eq!(manager.device(second).unwrap().state, State::Failed);
        assert_eq!(
            manager.start_checked(first, "a", Ok(()), || panic!(
                "failed stop released resource"
            )),
            Err::<Option<()>, _>(Error::Resource)
        );
    }
    #[test]
    fn disabled_failed_start_foreign_identity_and_bad_resources_refuse() {
        let mut manager = Manager::<3>::new().unwrap();
        let id = manager.discover("ROOT\\A\\0", "A", &PORTS).unwrap();
        assert_eq!(
            manager.start_checked(id, "a", Err(Error::Disabled), || panic!(
                "disabled hardware touched"
            )),
            Err::<Option<()>, _>(Error::Disabled)
        );
        assert_eq!(manager.device(id).unwrap().state, State::Disabled);
        let other = Manager::<3>::new().unwrap();
        assert_eq!(other.device(id).err(), Some(Error::Identity));
        assert_eq!(
            manager.discover(
                "bad",
                "B",
                &[Resource::Memory {
                    start: u64::MAX,
                    bytes: 2
                }]
            ),
            Err(Error::Resource)
        );
        assert_eq!(
            manager.discover(
                "bad",
                "B",
                &[Resource::Ports {
                    start: 65535,
                    count: 2
                }]
            ),
            Err(Error::Resource)
        );
        let failed = manager.discover("ROOT\\B\\0", "B", &PORTS).unwrap();
        assert_eq!(
            manager.start_checked(failed, "b", Ok(()), || Err::<Option<()>, _>(9)),
            Err(Error::Driver(9))
        );
        let overlap = manager.discover("ROOT\\C\\0", "C", &PORTS).unwrap();
        assert_eq!(
            manager.start_checked(overlap, "c", Ok(()), || panic!(
                "failed start released resource"
            )),
            Err::<Option<()>, _>(Error::Resource)
        );
    }
}
