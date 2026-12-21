//! Built-in device matching, exclusive resources and synchronous lifetimes.
//! Backends perform hardware work inside start/stop; configuration alone never
//! establishes a started device. The selected firmware profile has no hotplug.
use crate::{drivers::pci_bus, registry::Registry};
use core::fmt::{self, Write};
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
    Unsupported,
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
    generation: u64,
    index: usize,
}
/// Owned ASCII instance/hardware identifiers, including dynamically
/// enumerated PCI identities. No fabricated static string lifetimes.
#[derive(Clone, Copy)]
pub struct Identity {
    bytes: [u8; 64],
    len: usize,
}
impl Identity {
    pub const fn empty() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
        }
    }
    fn new(text: &str) -> Result<Self, Error> {
        let mut value = Self::empty();
        value.write_str(text).map_err(|_| Error::Identity)?;
        if value.len == 0 {
            return Err(Error::Identity);
        }
        Ok(value)
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).expect("ASCII identity")
    }
}
impl Write for Identity {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len.checked_add(text.len()).ok_or(fmt::Error)?;
        if end > self.bytes.len() || !text.is_ascii() || text.contains('\0') {
            return Err(fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}
impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_str().fmt(f)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Device {
    generation: u64,
    pub instance: Identity,
    pub hardware: Identity,
    pub pci: Option<pci_bus::Function>,
    pub description: Option<Identity>,
    pub service: Option<&'static str>,
    pub state: State,
    pub failure: Option<Error>,
    resources: [Option<Resource>; 4],
    reserved: bool,
}
pub struct Manager<const N: usize> {
    domain: u64,
    devices: [Option<Device>; N],
    generation: u64,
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
            generation: 0,
        })
    }
    pub fn discover(
        &mut self,
        instance: &str,
        hardware: &str,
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
                .any(|d| d.instance.as_str().eq_ignore_ascii_case(instance))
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
        let generation = self.generation.checked_add(1).ok_or(Error::Capacity)?;
        self.devices[index] = Some(Device {
            generation,
            instance: Identity::new(instance)?,
            hardware: Identity::new(hardware)?,
            pci: None,
            description: None,
            service: None,
            state: State::Discovered,
            failure: None,
            resources: stored,
            reserved: false,
        });
        self.generation = generation;
        Ok(DeviceId {
            domain: self.domain,
            generation,
            index,
        })
    }
    pub fn discover_pci(
        &mut self,
        record: pci_bus::Function,
        resources: &[Resource],
    ) -> Result<DeviceId, Error> {
        let mut hardware = Identity::empty();
        write!(
            hardware,
            "PCI\\VEN_{:04X}&DEV_{:04X}",
            record.vendor, record.device_id
        )
        .map_err(|_| Error::Identity)?;
        let mut instance = hardware;
        if record.address.segment != 0 {
            write!(
                instance,
                "\\S{:04X}B{:02X}D{:02X}F{:X}",
                record.address.segment,
                record.address.bus,
                record.address.device,
                record.address.function
            )
        } else {
            write!(
                instance,
                "\\B{:02X}D{:02X}F{:X}",
                record.address.bus, record.address.device, record.address.function
            )
        }
        .map_err(|_| Error::Identity)?;
        let id = self.discover(instance.as_str(), hardware.as_str(), resources)?;
        self.devices[id.index].as_mut().unwrap().pci = Some(record);
        Ok(id)
    }
    pub fn unsupported(&mut self, id: DeviceId) -> Result<(), Error> {
        if self.device(id)?.state != State::Discovered {
            return Err(Error::State);
        }
        self.devices[id.index].as_mut().unwrap().state = State::Unsupported;
        Ok(())
    }
    pub fn resource_failure(&mut self, id: DeviceId) -> Result<(), Error> {
        if self.device(id)?.state != State::Discovered {
            return Err(Error::State);
        }
        let device = self.devices[id.index].as_mut().unwrap();
        device.state = State::Failed;
        device.failure = Some(Error::Resource);
        Ok(())
    }
    /// A probe can return no owner after complete rollback even though
    /// the device is present. This cannot release a failed start's claims.
    pub fn probe_failure(&mut self, id: DeviceId, status: u32) -> Result<(), Error> {
        if self.device(id)?.state != State::Absent {
            return Err(Error::State);
        }
        let device = self.devices[id.index].as_mut().unwrap();
        device.state = State::Failed;
        device.failure = Some(Error::Driver(status));
        Ok(())
    }
    pub fn device(&self, id: DeviceId) -> Result<&Device, Error> {
        if id.domain != self.domain {
            return Err(Error::Identity);
        }
        self.devices
            .get(id.index)
            .and_then(Option::as_ref)
            .filter(|device| device.generation == id.generation)
            .ok_or(Error::Identity)
    }
    /// Retire a logical child with no hardware reservations. A reused
    /// table entry receives a distinct generation on discovery.
    pub fn remove_child(&mut self, id: DeviceId) -> Result<(), Error> {
        let device = self.device(id)?;
        if device.pci.is_some()
            || device.resources.iter().any(Option::is_some)
            || !matches!(
                device.state,
                State::Stopped
                    | State::Failed
                    | State::Absent
                    | State::Disabled
                    | State::Unsupported
            )
        {
            return Err(Error::State);
        }
        self.devices[id.index] = None;
        Ok(())
    }
    /// A discovered child or started driver may publish a detected description.
    pub fn describe(&mut self, id: DeviceId, description: &str) -> Result<(), Error> {
        if !matches!(self.device(id)?.state, State::Discovered | State::Started) {
            return Err(Error::State);
        }
        self.devices[id.index].as_mut().unwrap().description = Some(Identity::new(description)?);
        Ok(())
    }
    pub fn devices(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().flatten()
    }
    /// Use the same dense, one-based indices as DeviceQuery. Firmware may
    /// enumerate a downstream function before its bridge is registered.
    pub fn parent(&self, devinst: u32) -> Option<u32> {
        use deados_abi::DEVICE_ROOT;
        let node = self.devices().nth(devinst.checked_sub(1)? as usize)?;
        let Some(child) = &node.pci else {
            return Some(DEVICE_ROOT);
        };
        let mut parent = None;
        for (index, candidate) in self.devices().enumerate() {
            let Some(bridge) = &candidate.pci else {
                continue;
            };
            let Some((primary, secondary, subordinate)) = bridge.bridge_buses else {
                continue;
            };
            // Only the secondary bus is directly attached. Require increasing
            // bus numbers to exclude loops and never guess between bridges.
            if candidate.state != State::Absent
                && (bridge.class, bridge.subclass, bridge.header) == (6, 4, 1)
                && bridge.address.segment == child.address.segment
                && bridge.address.bus == primary
                && primary < secondary
                && secondary <= subordinate
                && secondary == child.address.bus
            {
                if parent.is_some() {
                    return Some(DEVICE_ROOT);
                }
                parent = Some(index as u32 + 1);
            }
        }
        Some(parent.unwrap_or(DEVICE_ROOT))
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
        let configuration = configuration(registry, service, hardware.as_str());
        self.start_checked(id, service, configuration, backend)
    }
    /// Bind a class-compliant PCI driver by the exact class/subclass/interface
    /// identifier in its service key, retaining the real vendor/device identity.
    pub fn start_pci_class<T>(
        &mut self,
        id: DeviceId,
        registry: &Registry<'_, 2>,
        service: &'static str,
        backend: impl FnOnce() -> Result<Option<T>, u32>,
    ) -> Result<Option<T>, Error> {
        let pci = self.device(id)?.pci.ok_or(Error::Identity)?;
        let mut class = Identity::empty();
        write!(
            class,
            "PCI\\CC_{:02X}{:02X}{:02X}",
            pci.class, pci.subclass, pci.interface
        )
        .map_err(|_| Error::Identity)?;
        let configuration = configuration(registry, service, class.as_str());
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
    fn removed_child_id_cannot_control_a_replacement() {
        let mut m = Manager::<1>::new().unwrap();
        let old = m.discover("USB", "disk", &[]).unwrap();
        assert_eq!(m.remove_child(old), Err(Error::State));
        m.unsupported(old).unwrap();
        m.remove_child(old).unwrap();
        let new = m.discover("USB", "disk", &[]).unwrap();
        assert_ne!(old, new);
        assert!(matches!(m.device(old), Err(Error::Identity)));
        assert_eq!(m.unsupported(old), Err(Error::Identity));
        assert_eq!(m.device(new).unwrap().state, State::Discovered);
    }
    fn pci_record() -> pci_bus::Function {
        pci_bus::Function {
            address: pci_bus::Address {
                segment: 0,
                bus: 1,
                device: 3,
                function: 0,
            },
            vendor: 0x8086,
            device_id: 0x100e,
            class: 2,
            subclass: 0,
            interface: 0,
            revision: 0,
            header: 0,
            extended_config: false,
            capabilities: Default::default(),
            bars: [None; 6],
            interrupt: None,
            bridge_buses: None,
        }
    }
    #[test]
    fn pci_parent_uses_only_unique_direct_bridges_in_the_same_segment() {
        use deados_abi::DEVICE_ROOT;
        let mut m = Manager::<8>::new().unwrap();
        let mut endpoint = pci_record();
        endpoint.address.bus = 3;
        m.discover_pci(endpoint, &[]).unwrap();
        let mut port = endpoint;
        port.address.bus = 0;
        port.device_id = 0x1c10;
        port.class = 6;
        port.subclass = 4;
        port.header = 1;
        port.bridge_buses = Some((0, 2, 3));
        let id = m.discover_pci(port, &[]).unwrap();
        m.unsupported(id).unwrap();
        assert_eq!(m.parent(1), Some(DEVICE_ROOT));
        assert_eq!(m.parent(2), Some(DEVICE_ROOT));
        port.address.bus = 2;
        port.bridge_buses = Some((2, 3, 3));
        port.address.segment = 1;
        m.discover_pci(port, &[]).unwrap();
        assert_eq!(m.parent(1), Some(DEVICE_ROOT));
        port.address.segment = 0;
        m.discover_pci(port, &[]).unwrap();
        assert_eq!(m.parent(1), Some(4));
        assert_eq!(m.parent(4), Some(2));
        assert_eq!(m.parent(3), Some(DEVICE_ROOT));
        assert_eq!(m.device(id).unwrap().state, State::Unsupported);
        assert_eq!(m.device(id).unwrap().service, None);
        for (device, buses) in [(4, (1, 3, 3)), (5, (2, 3, 2)), (6, (2, 3, 3))] {
            port.address.device = device;
            port.bridge_buses = Some(buses);
            m.discover_pci(port, &[]).unwrap();
            assert_eq!(m.parent(1), Some(if device == 6 { DEVICE_ROOT } else { 4 }));
        }
        assert_eq!(m.parent(0), None);
        assert_eq!(m.parent(8), None);
    }
    #[test]
    fn pci_discovery_owns_unique_bus_identities_without_a_driver() {
        use crate::drivers::pci_bus::{Address, Function};
        let mut manager = Manager::<3>::new().unwrap();
        let record = pci_record();
        let first = manager.discover_pci(record, &[]).unwrap();
        let second = manager
            .discover_pci(
                Function {
                    address: Address {
                        bus: 2,
                        ..record.address
                    },
                    ..record
                },
                &[],
            )
            .unwrap();
        let segment = manager
            .discover_pci(
                Function {
                    address: Address {
                        segment: 5,
                        ..record.address
                    },
                    ..record
                },
                &[],
            )
            .unwrap();
        assert_eq!(
            manager.device(segment).unwrap().instance.as_str(),
            "PCI\\VEN_8086&DEV_100E\\S0005B01D03F0"
        );
        assert_eq!(manager.discover_pci(record, &[]), Err(Error::Identity));
        manager.unsupported(first).unwrap();
        let device = manager.device(first).unwrap();
        assert_eq!(device.instance.as_str(), "PCI\\VEN_8086&DEV_100E\\B01D03F0");
        assert_eq!(device.hardware.as_str(), "PCI\\VEN_8086&DEV_100E");
        assert_eq!(device.state, State::Unsupported);
        assert_eq!(device.service, None);
        assert!(!device.reserved);
        assert_ne!(
            device.instance.as_str(),
            manager.device(second).unwrap().instance.as_str()
        );
    }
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
        assert_eq!(manager.probe_failure(first, 1), Err(Error::State));
        manager.probe_failure(absent, 0xc0000185).unwrap();
        assert_eq!(manager.device(absent).unwrap().state, State::Failed);
        assert_eq!(
            manager.device(absent).unwrap().failure,
            Some(Error::Driver(0xc0000185))
        );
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
