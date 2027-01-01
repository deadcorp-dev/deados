//! Polled legacy-descriptor Intel Gigabit miniport. The 82579LM PCH LAN
//! and discrete 82574L share the DMA engine, not their PHY/reset ownership.
//! See DESIGN-REFERENCES.txt. No flash writes or imported driver code.
use super::{
    clock::{Clock, ticks},
    hal::{DmaBuffer, DmaPool, MmioMapping},
    pci::{Bar, Function, Inventory, Record},
};
use core::{
    mem::{offset_of, size_of},
    ptr,
    sync::atomic::{Ordering, fence},
};
use deados_kernel::{
    drivers::intel_gigabit_protocol::{
        BUFFER_BYTES, DD, PchTransmitSetup, RX_COUNT, ReceiveRing, RxDescriptor, TX_COUNT,
        TransmitRing, TxDescriptor, is_82579_phy, pch_can_reset_phy, pch_packet_buffer_rx,
        valid_mac,
    },
    memory::PhysicalMemory,
    net::FRAME_BYTES,
};

pub(crate) const BAR_BYTES: u64 = 128 * 1024;
const CTRL: u64 = 0;
const STATUS: u64 = 8;
const CTRL_EXT: u64 = 0x18;
const MDIC: u64 = 0x20;
const IMC: u64 = 0xd8;
const ICR: u64 = 0xc0;
const RCTL: u64 = 0x100;
const TCTL: u64 = 0x400;
const EXTCNF_CTRL: u64 = 0xf00;
const PBA: u64 = 0x1000;
const PBS: u64 = 0x1008;
const FEXTNVM: u64 = 0x28;
const FWSM: u64 = 0x5b54;
const GCR: u64 = 0x5b00;
const PHY_RESET: u32 = 1 << 31;
const PHY_INIT_DONE: u32 = 1 << 9;
const PHY_RESET_ASSERTED: u32 = 1 << 10;
const RAL: u64 = 0x5400;
const RAH: u64 = 0x5404;
const MASTER_DISABLE: u32 = 1 << 2;
const MASTER_PENDING: u32 = 1 << 19;
const RESET: u32 = 1 << 26;
const SWFLAG: u32 = 1 << 5;
const DRIVER_LOADED: u32 = 1 << 28;
const ENABLE: u32 = 1 << 1;
const PAD_SHORT: u32 = 1 << 3;
const LINK_UP: u32 = 1 << 1;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Model {
    Pch82579,
    Discrete82574,
}
impl Model {
    pub(crate) fn from_record(record: Record) -> Option<Self> {
        match record.device_id {
            0x1502 if record.matches(0x8086, 0x1502, 0x0200) => Some(Self::Pch82579),
            0x10d3 if record.matches(0x8086, 0x10d3, 0x0200) => Some(Self::Discrete82574),
            _ => None,
        }
    }
    pub(crate) fn service(self) -> &'static str {
        match self {
            Self::Pch82579 => "e1000pch",
            Self::Discrete82574 => "e1000e",
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Pch82579 => "Intel 82579LM",
            Self::Discrete82574 => "Intel 82574L",
        }
    }
    pub(crate) fn device(self) -> u16 {
        match self {
            Self::Pch82579 => 0x1502,
            Self::Discrete82574 => 0x10d3,
        }
    }
}

pub(crate) struct Adapter {
    pub(crate) bar: Bar,
    pub(crate) base: u64,
    pci: Function,
    model: Model,
}
impl Adapter {
    pub(crate) fn from_record(record: Record, inventory: &Inventory) -> Option<Self> {
        let model = Model::from_record(record)?;
        let bar = record.bars[0]?;
        let Bar::Memory {
            base,
            prefetch: false,
            ..
        } = bar
        else {
            return None;
        };
        if base == 0 || base % BAR_BYTES != 0 || record.capabilities.malformed {
            return None;
        }
        Some(Self {
            bar,
            base,
            pci: inventory.function(record),
            model,
        })
    }
}

// Ring storage is always pinned. Each buffer has a separate device-owned
// slot; no Rust reference to memory shared with the DMA engine is created.
#[repr(C, align(4096))]
struct TxRingMemory {
    descriptors: [TxDescriptor; TX_COUNT],
}
#[repr(C, align(4096))]
struct Dma {
    rx: [RxDescriptor; RX_COUNT],
    tx: TxRingMemory,
    input: [[u8; BUFFER_BYTES]; RX_COUNT],
    output: [[u8; BUFFER_BYTES]; TX_COUNT],
}
const _: () = {
    assert!(offset_of!(Dma, rx) % 128 == 0);
    assert!(offset_of!(Dma, tx) % 4096 == 0);
    assert!(offset_of!(TxRingMemory, descriptors) == 0);
};

pub(crate) struct IntelGigabit {
    adapter: Adapter,
    mmio: MmioMapping,
    dma: DmaBuffer<Dma>,
    command: u16,
    hz: u64,
    rx: ReceiveRing,
    tx: TransmitRing,
    driver_loaded: bool,
    completed: u64,
    packet_buffer_before: u32,
    phy_reset_used: bool,
    phy_power: Option<u16>,
    saved_k1: Option<u16>,
    hardware_stats: [u64; 3],
    pub(crate) mac: [u8; 6],
    pub(crate) received: u64,
    pub(crate) submitted: u64,
    pub(crate) dropped: u64,
}
impl IntelGigabit {
    pub(crate) fn model(&self) -> Model {
        self.adapter.model
    }
    /// The admitted BAR and PCI function are exclusive to this miniport.
    /// Boot owns PIT calibration before the scheduler and APs start.
    pub(crate) fn start(
        adapter: Adapter,
        mmio: MmioMapping,
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<Self, &'static str> {
        let hz = Clock::calibrate_tsc()?;
        let dma = pool.allocate(memory, 32)?;
        let command = (adapter.pci.command() | 0x402) & !4;
        let mut nic = Self {
            adapter,
            mmio,
            dma,
            command,
            hz,
            rx: ReceiveRing::default(),
            tx: TransmitRing::default(),
            driver_loaded: false,
            completed: 0,
            packet_buffer_before: 0,
            phy_reset_used: false,
            phy_power: None,
            saved_k1: None,
            hardware_stats: [0; 3],
            mac: [0; 6],
            received: 0,
            submitted: 0,
            dropped: 0,
        };
        // No old firmware DMA can acquire memory belonging to our new rings.
        nic.adapter.pci.set_command(command);
        if let Err(error) = nic.initialize() {
            let _ = nic.stop();
            return Err(error);
        }
        Ok(nic)
    }

    fn read(&self, register: u64) -> u32 {
        unsafe { self.mmio.read32(register).expect("Intel register extent") }
    }
    fn write(&self, register: u64, value: u32) {
        unsafe {
            self.mmio
                .write32(register, value)
                .expect("Intel register extent")
        }
    }
    fn modify(&self, register: u64, clear: u32, set: u32) {
        self.write(register, (self.read(register) & !clear) | set);
    }
    fn wait(&self, us: u64, mut condition: impl FnMut() -> bool) -> bool {
        let start = ticks();
        let limit = (u128::from(self.hz) * u128::from(us) / 1_000_000) as u64;
        loop {
            if condition() {
                return true;
            }
            if ticks().wrapping_sub(start) >= limit {
                return false;
            }
            core::hint::spin_loop();
        }
    }
    fn delay(&self, us: u64) {
        self.wait(us, || false);
    }
    fn drain(&self) -> bool {
        self.write(IMC, u32::MAX);
        self.write(RCTL, 0);
        self.write(TCTL, PAD_SHORT);
        self.modify(CTRL, 0, MASTER_DISABLE);
        self.wait(100_000, || self.read(STATUS) & MASTER_PENDING == 0)
    }
    fn acquire_phy(&self) -> Result<(), &'static str> {
        if !self.wait(100_000, || self.read(EXTCNF_CTRL) & SWFLAG == 0) {
            return Err("PCH firmware semaphore busy");
        }
        self.modify(EXTCNF_CTRL, 0, SWFLAG);
        if !self.wait(100_000, || self.read(EXTCNF_CTRL) & SWFLAG != 0) {
            return Err("PCH firmware semaphore denied");
        }
        Ok(())
    }
    fn phy_access(&self, register: u32, value: Option<u16>) -> Result<u16, &'static str> {
        self.phy_access_at(2, register, value)
    }
    fn phy_access_at(
        &self,
        phy: u32,
        register: u32,
        value: Option<u16>,
    ) -> Result<u16, &'static str> {
        // Caller holds the PCH semaphore. The standard MII registers
        // are at address 2; documented internal PCIe pages use address 1.
        let address = (phy << 21) | (register << 16);
        let command = match value {
            Some(value) => address | (1 << 26) | u32::from(value),
            None => address | (1 << 27),
        };
        self.write(MDIC, command);
        if !self.wait(20_000, || self.read(MDIC) & (1 << 28) != 0) {
            return Err("82579 MDIO timeout");
        }
        let response = self.read(MDIC);
        if response & (1 << 30) != 0 || response & (0x3ff << 16) != address {
            return Err("82579 MDIO response");
        }
        Ok(response as u16)
    }
    /// Read/modify the documented PCIe PHY power control (page 770, reg 17).
    /// Keep the MDIO page selection scoped to the firmware semaphore.
    fn pch_phy_power(&self, k1: Option<bool>) -> Result<(u16, u16), &'static str> {
        let saved_page = self.phy_access_at(1, 31, None)?;
        let result = (|| {
            self.phy_access_at(1, 31, Some(770 << 5))?;
            let before = self.phy_access_at(1, 17, None)?;
            if let Some(enabled) = k1 {
                let after = (before & !(1 << 14)) | if enabled { 1 << 14 } else { 0 };
                if before != after {
                    self.phy_access_at(1, 17, Some(after))?;
                }
            }
            Ok((before, self.phy_access_at(1, 17, None)?))
        })();
        // Restore even after an unsuccessful read or write.
        self.phy_access_at(1, 31, Some(saved_page))?;
        result
    }

    fn configure_pch_phy(&mut self) -> Result<(), &'static str> {
        self.acquire_phy()?;
        let result = (|| {
            let id =
                (u32::from(self.phy_access(2, None)?) << 16) | u32::from(self.phy_access(3, None)?);
            if !is_82579_phy(id) {
                return Err("82579 PHY identity mismatch");
            }
            // FreeBSD's 82579 K1 workaround prevents MAC/PHY packet loss
            // at 100/1000 Mbps. A polled driver need not enter K1 at all.
            // Preserve its original bit for terminal handoff.
            if let Ok((before, after)) = self.pch_phy_power(Some(false)) {
                self.saved_k1 = Some(before);
                self.phy_power = Some(after);
            }
            let control = self.phy_access(0, None)?;
            const POWER_DOWN: u16 = 1 << 11;
            const ISOLATE: u16 = 1 << 10;
            const AUTO: u16 = 1 << 12;
            const RESTART: u16 = 1 << 9;
            // The MAC was reset while the PHY may still have carrier. A
            // fresh negotiation also refreshes the MAC/PHY in-band link
            // parameters. Keep the OEM advertisements.
            self.phy_access(
                0,
                Some((control & !(POWER_DOWN | ISOLATE | (1 << 15))) | AUTO | RESTART),
            )?;
            Ok(())
        })();
        self.modify(EXTCNF_CTRL, SWFLAG, 0);
        result
    }
    fn read_mac(&self) -> [u8; 6] {
        let low = self.read(RAL).to_le_bytes();
        let high = self.read(RAH).to_le_bytes();
        [low[0], low[1], low[2], low[3], high[0], high[1]]
    }

    fn initialize(&mut self) -> Result<(), &'static str> {
        if self.read(STATUS) == u32::MAX || self.adapter.pci.command() & 2 == 0 {
            return Err("Intel LAN MMIO unavailable");
        }
        if !self.drain() {
            return Err("Intel LAN outstanding DMA");
        }
        self.delay(10_000);
        let firmware_mac = self.read_mac();
        // FreeBSD programs PBA before reset so the internal SRAM pointers
        // are rebuilt for the chosen receive and transmit partitions.
        let pch = self.model() == Model::Pch82579;
        let mut reset_bits = RESET;
        if pch {
            self.packet_buffer_before = self.read(PBA);
            if let Some(rx_kib) = pch_packet_buffer_rx(self.read(PBS), self.packet_buffer_before) {
                self.modify(PBA, 0x1f, rx_kib);
            }
            self.acquire_phy()?;
            // A coordinated MAC+PHY reset is useful on PCH2, but do not
            // discard OEM settings that require an NVM replay we cannot
            // yet perform, or reset a PHY blocked by management firmware.
            if pch_can_reset_phy(self.read(FWSM), self.read(FEXTNVM), self.read(EXTCNF_CTRL)) {
                self.modify(STATUS, PHY_INIT_DONE | PHY_RESET_ASSERTED, 0);
                reset_bits |= PHY_RESET;
                self.phy_reset_used = true;
            }
            // Serialize configuration-space access across the reset boundary
            // without accessing the MMIO register file while reset is active.
            let _ = self.adapter.pci.read(0);
        }
        self.modify(CTRL, PHY_RESET, reset_bits);
        self.delay(20_000);
        if pch {
            let _ = self.adapter.pci.read(0);
        }
        if !self.wait(100_000, || self.read(CTRL) & RESET == 0) {
            return Err("Intel LAN MAC reset timeout");
        }
        if pch {
            // PCH2 configuration counter per Intel's compatible reset path.
            self.modify(0x3c, 3 << 26, 2 << 26);
            if self.phy_reset_used {
                if !self.wait(150_000, || self.read(STATUS) & PHY_INIT_DONE != 0) {
                    return Err("82579 coordinated PHY configuration timeout");
                }
                self.modify(STATUS, PHY_INIT_DONE | PHY_RESET_ASSERTED, 0);
                self.delay(10_000);
            }
        }
        self.write(IMC, u32::MAX);
        let _ = self.read(ICR);
        self.mac = self.read_mac();
        if !valid_mac(self.mac) {
            self.mac = firmware_mac;
        }
        if !valid_mac(self.mac) {
            return Err("Intel LAN no valid factory MAC");
        }
        // Normal copper negotiation, no forced speed/duplex, VLAN strip
        // or flow-control offloads in the initial single-queue driver.
        self.modify(
            CTRL,
            MASTER_DISABLE | (1 << 11) | (1 << 12) | (3 << 27) | (1 << 30),
            1 << 6,
        );
        self.modify(CTRL_EXT, 0, DRIVER_LOADED);
        self.driver_loaded = true;
        if self.model() == Model::Pch82579 {
            // CTRL_EXT: disable speed bypass and optional dynamic DMA/MAC
            // clock gating during initial polled operation (datasheet 12.0.3.2.4).
            // The compatible PCH drivers also disable relaxed ordering
            // and set the required extended-control compatibility bit.
            self.modify(CTRL_EXT, (1 << 15) | (1 << 19), (1 << 17) | (1 << 22));
            // PCH LAN TX analog bias, from the compatible PCH reset paths.
            self.modify(0x3004, 0, 0x0005_0000);
            // Request host-coherent DMA for TX data, descriptor fetch and
            // writeback as FreeBSD does for PCH2. Writeback RAM needs snoops.
            self.modify(GCR, 0x3f, 0);
            self.write(0x5808, 0); // WUFC: disable host wake filters
            self.configure_pch_phy()?;
        }

        self.write(RAL, u32::from_le_bytes(self.mac[..4].try_into().unwrap()));
        self.write(
            RAH,
            u32::from(u16::from_le_bytes(self.mac[4..].try_into().unwrap())) | (1 << 31),
        );

        // Legacy descriptors (RFCTL.EXTEN=0, no RSS, no checksum offload).
        self.write(0x5008, 0); // RFCTL
        self.write(0x5818, 0); // MRQC
        self.write(0x5000, 0); // RXCSUM
        let base = self.dma.bus_address();
        let dma = self.dma.as_ptr();
        for index in 0..RX_COUNT {
            let address = base + (offset_of!(Dma, input) + index * BUFFER_BYTES) as u64;
            unsafe {
                (&raw mut (*dma).rx[index]).write_volatile(RxDescriptor {
                    address,
                    ..Default::default()
                });
            }
        }
        self.write(0x2800, (base + offset_of!(Dma, rx) as u64) as u32);
        self.write(0x2804, 0);
        self.write(0x2808, (RX_COUNT * size_of::<RxDescriptor>()) as u32);
        self.write(0x2810, 0);
        self.write(0x2818, 0);
        self.write(0x2820, 0); // RDTR
        self.write(0x2828, 0); // RXDCTL
        self.write(0x282c, 0); // RADV

        // Program the ring geometry before its address, then TDT before TDH
        // with transmit disabled, matching the FreeBSD ring startup order.
        self.write(0x3808, (TX_COUNT * size_of::<TxDescriptor>()) as u32);
        self.write(0x3804, 0);
        self.write(0x3800, (base + offset_of!(Dma, tx) as u64) as u32);
        self.write(0x3818, 0);
        self.write(0x3810, 0);
        let mut pch_tx_control = None;
        if self.model() == Model::Pch82579 {
            let setup = PchTransmitSetup::new(
                self.read(0x3828),
                self.read(0x3840),
                self.read(0x3940),
                self.read(TCTL),
            );
            pch_tx_control = Some(setup.tctl);
            self.write(0x3840, setup.tarc0);
            self.write(0x3940, setup.tarc1);
            // The PCH queue controls must match even in single-queue mode.
            self.write(0x3828, setup.txdctl);
            self.write(0x3928, setup.txdctl);
            self.write(0x3820, setup.tidv);
            self.write(0x382c, setup.tadv);
        } else {
            self.write(0x3820, 0);
            self.write(0x3828, 1 << 16 | 1 << 24);
            self.write(0x382c, 0);
        }
        // Confirm the DMA extent the device sees before enabling bus master.
        // None of these reads reveal bus addresses to applications.
        if !self.tx_ring_matches() {
            return Err("Intel LAN TX ring configuration not retained");
        }

        self.write(
            0x410,
            if self.model() == Model::Pch82579 {
                0x00702008 // Intel 82579 recommended IPG
            } else {
                10 | (8 << 10) | (6 << 20)
            },
        );
        fence(Ordering::Release);
        self.adapter.pci.set_command(self.command | 4);
        if self.adapter.pci.command() & 4 == 0 {
            return Err("Intel LAN bus master not enabled");
        }
        let tx_control = pch_tx_control.unwrap_or(ENABLE | PAD_SHORT | (15 << 4) | (63 << 12));
        self.write(TCTL, tx_control);
        self.write(RCTL, ENABLE | (1 << 15) | (1 << 26)); // BAM, strip CRC, 2 KiB
        self.write(0x2818, (RX_COUNT - 1) as u32);
        let _ = self.read(STATUS); // flush posted writes
        if self.read(RCTL) & ENABLE == 0 || self.read(TCTL) & ENABLE == 0 {
            return Err("Intel LAN engines not enabled");
        }
        // Clear pre-driver counts; subsequent diagnostic snapshots accumulate
        // clear-on-read hardware counters without losing prior samples.
        for register in [0x4074, 0x4080, 0x4000] {
            let _ = self.read(register);
        }
        Ok(())
    }

    fn tx_ring_matches(&self) -> bool {
        let expected = self.dma.bus_address() + offset_of!(Dma, tx) as u64;
        self.read(0x3800) == expected as u32
            && self.read(0x3804) == (expected >> 32) as u32
            && self.read(0x3808) == (TX_COUNT * size_of::<TxDescriptor>()) as u32
    }

    pub(crate) fn link(&self) -> bool {
        self.read(STATUS) & LINK_UP != 0
    }
    fn reclaim_tx(&mut self) {
        while self.tx.pending() {
            let descriptor =
                unsafe { &raw const (*self.dma.as_ptr()).tx.descriptors[self.tx.clean] };
            if unsafe { (&raw const (*descriptor).status).read_volatile() } & DD == 0 {
                break;
            }
            fence(Ordering::Acquire);
            self.tx.complete();
            self.completed = self.completed.saturating_add(1);
        }
    }
    pub(crate) fn ready(&mut self) -> bool {
        self.reclaim_tx();
        !self.tx.full()
    }
    pub(crate) fn transmit(&mut self, frame: &[u8]) -> bool {
        if !self.ready() || !(14..=FRAME_BYTES).contains(&frame.len()) {
            self.dropped += 1;
            return false;
        }
        let index = self.tx.next;
        let dma = self.dma.as_ptr();
        let address =
            self.dma.bus_address() + (offset_of!(Dma, output) + index * BUFFER_BYTES) as u64;
        unsafe {
            ptr::copy_nonoverlapping(
                frame.as_ptr(),
                (&raw mut (*dma).output[index]).cast::<u8>(),
                frame.len(),
            );
            (&raw mut (*dma).tx.descriptors[index]).write_volatile(TxDescriptor {
                address,
                length: frame.len() as u16,
                command: 0b1011, // EOP, IFCS, RS
                ..Default::default()
            });
        }
        // Flush the CPU's prior host-memory stores before the device doorbell.
        // On real PCIe silicon, this is deliberately stronger than a compiler fence.
        fence(Ordering::SeqCst);
        self.tx.submit();
        self.write(0x3818, self.tx.next as u32);
        self.submitted += 1;
        true
    }
    pub(crate) fn receive(&mut self, out: &mut [u8; FRAME_BYTES]) -> Result<Option<usize>, u32> {
        if self.read(STATUS) == u32::MAX {
            return Err(0xc0000185);
        }
        self.reclaim_tx();
        let dma = self.dma.as_ptr();
        for _ in 0..RX_COUNT {
            let index = self.rx.next;
            let descriptor = unsafe { &raw mut (*dma).rx[index] };
            if unsafe { (&raw const (*descriptor).status).read_volatile() } & DD == 0 {
                return Ok(None);
            }
            fence(Ordering::Acquire);
            let data = unsafe { descriptor.read_volatile() };
            let length = self.rx.consume(data);
            if let Some(bytes) = length {
                unsafe {
                    ptr::copy_nonoverlapping(
                        (&raw const (*dma).input[index]).cast::<u8>(),
                        out.as_mut_ptr(),
                        bytes,
                    )
                };
                self.received += 1;
            } else {
                self.dropped += 1;
            }
            unsafe {
                descriptor.write_volatile(RxDescriptor {
                    address: self.dma.bus_address()
                        + (offset_of!(Dma, input) + index * BUFFER_BYTES) as u64,
                    ..Default::default()
                });
            }
            fence(Ordering::Release);
            self.write(0x2818, index as u32);
            if length.is_some() {
                return Ok(length);
            }
        }
        Ok(None)
    }

    pub(crate) fn diagnostics(&mut self, report: &mut deados_abi::NetworkDiagnosticsV3) {
        use deados_abi::{
            NET_DIAG_FULL_DUPLEX, NET_DIAG_INTEL, NET_DIAG_LINK_UP, NET_DIAG_PCH,
            NET_DIAG_PHY_POWER_VALID, NET_DIAG_PHY_RESET, NET_DIAG_PHY_VALID,
        };
        self.reclaim_tx();
        let status = self.read(STATUS);
        let extended = &mut report.v2;
        let info = &mut extended.base;
        info.flags = NET_DIAG_INTEL;
        info.mac_status = status;
        if status == u32::MAX {
            // The next device pump will retire an inaccessible adapter.
            // Do not interpret an all-ones MMIO response as carrier or stats.
            return;
        }
        if self.model() == Model::Pch82579 {
            report.chipset_flags = NET_DIAG_PCH
                | if self.phy_reset_used {
                    NET_DIAG_PHY_RESET
                } else {
                    0
                };
            report.packet_buffer_before = self.packet_buffer_before;
            report.packet_buffer = self.read(PBA);
            report.packet_buffer_size = self.read(PBS);
            report.dma_control = self.read(GCR);
            report.firmware_status = self.read(FWSM);
            report.nvm_config = self.read(FEXTNVM);
            if let Some(value) = self.phy_power {
                report.chipset_flags |= NET_DIAG_PHY_POWER_VALID;
                report.phy_power = u32::from(value);
            }
        }
        if self.tx.pending() {
            let descriptor =
                unsafe { &raw const (*self.dma.as_ptr()).tx.descriptors[self.tx.clean] };
            let d = unsafe { descriptor.read_volatile() };
            report.pending_valid = 1;
            report.pending_descriptor =
                u32::from(d.length) | (u32::from(d.command) << 16) | (u32::from(d.status) << 24);
        }
        extended.tx_desc_control = [self.read(0x3828), self.read(0x3928)];
        extended.tx_arbitration = [self.read(0x3840), self.read(0x3940)];
        extended.tx_ring_bytes = self.read(0x3808);
        extended.tx_ring_matches = u32::from(self.tx_ring_matches());
        extended.extended_control = self.read(CTRL_EXT);
        extended.tx_delay = self.read(0x3820);
        extended.tx_absolute_delay = self.read(0x382c);
        if status & LINK_UP != 0 {
            info.flags |= NET_DIAG_LINK_UP;
            if status & 1 != 0 {
                info.flags |= NET_DIAG_FULL_DUPLEX;
            }
            info.speed_mbps = match (status >> 6) & 3 {
                0 => 10,
                1 => 100,
                _ => 1000,
            };
        }
        info.rx_control = self.read(RCTL);
        info.tx_control = self.read(TCTL);
        info.rx_head = self.read(0x2810);
        info.rx_tail = self.read(0x2818);
        info.tx_head = self.read(0x3810);
        info.tx_tail = self.read(0x3818);
        for (i, register) in [0x4074, 0x4080, 0x4000].into_iter().enumerate() {
            self.hardware_stats[i] =
                self.hardware_stats[i].saturating_add(u64::from(self.read(register)));
        }
        info.mac_received = self.hardware_stats[0];
        info.mac_transmitted = self.hardware_stats[1];
        info.crc_errors = self.hardware_stats[2];
        info.completed = self.completed;
        if self.model() == Model::Pch82579 && self.acquire_phy().is_ok() {
            let result = (|| {
                let control = self.phy_access(0, None)?;
                let _ = self.phy_access(1, None)?; // latched low
                let status = self.phy_access(1, None)?;
                Ok::<_, &'static str>((control, status))
            })();
            self.modify(EXTCNF_CTRL, SWFLAG, 0);
            if let Ok((control, status)) = result {
                info.flags |= NET_DIAG_PHY_VALID;
                info.phy_control = control;
                info.phy_status = status;
            }
        }
    }

    pub(crate) fn stop(&mut self) -> Result<(), u32> {
        let stopped = self.read(STATUS) != u32::MAX && self.drain();
        self.adapter.pci.set_command(self.command);
        if self.driver_loaded && self.read(STATUS) != u32::MAX {
            if let Some(saved) = self.saved_k1.take() {
                if self.acquire_phy().is_ok() {
                    let _ = self.pch_phy_power(Some(saved & (1 << 14) != 0));
                    self.modify(EXTCNF_CTRL, SWFLAG, 0);
                }
            }
            self.modify(CTRL_EXT, DRIVER_LOADED, 0);
            self.driver_loaded = false;
        }
        if stopped && self.adapter.pci.command() & 4 == 0 {
            Ok(())
        } else {
            Err(0xc0000185)
        }
    }
}
