//! Native DeadOS diagnostics, kept separate from Windows IP Helper contracts.
use super::Shell;
use alloc::format;
use core::mem::{MaybeUninit, size_of};
use deados_abi::{
    NET_DIAG_FULL_DUPLEX, NET_DIAG_INTEL, NET_DIAG_LINK_UP, NET_DIAG_PCH, NET_DIAG_PHY_POWER_VALID,
    NET_DIAG_PHY_RESET, NET_DIAG_PHY_VALID, NetworkDiagnostics, NetworkDiagnosticsV3,
};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn DeadosQueryNetworkDiagnostics(data: *mut NetworkDiagnostics, bytes: u32) -> u32;
    fn DeadosQueryAdapterDiagnostics(index: u32, data: *mut NetworkDiagnostics, bytes: u32) -> u32;
    fn DeadosResumeWlan(slot: u32) -> u32;
    fn DeadosQueryWlanInventory(data: *mut deados_abi::WlanInventory, bytes: u32) -> u32;
}

pub(super) fn snapshot(index: Option<u32>) -> Result<NetworkDiagnosticsV3, u32> {
    let mut data = MaybeUninit::<NetworkDiagnosticsV3>::uninit();
    let result = unsafe {
        let length = size_of::<NetworkDiagnosticsV3>() as u32;
        match index {
            Some(i) => DeadosQueryAdapterDiagnostics(i, data.as_mut_ptr().cast(), length),
            None => DeadosQueryNetworkDiagnostics(data.as_mut_ptr().cast(), length),
        }
    };
    if result == 0 {
        Ok(unsafe { data.assume_init() })
    } else {
        Err(result)
    }
}

impl Shell {
    pub(super) fn wlan_progress(&self, p: &deados_abi::WlanProgress) {
        use deados_abi as abi;
        if p.flags & abi::WLAN_SCAN_LISTEN != 0 && p.band != 0 {
            self.line(&format!(
                "   RXON {} GHz channel {}. Timed listens {}/{}, PHY/MPDU pairs {}",
                if p.band == 2 { "2.4" } else { "5" },
                p.channel,
                p.results,
                p.expected,
                p.status
            ));
        } else if p.band != 0 {
            let band = if p.band == 2 { "2.4" } else { "5" };
            let state = if p.flags & abi::WLAN_SCAN_DONE != 0 {
                "complete"
            } else if p.flags & abi::WLAN_SCAN_STARTED != 0 && p.flags & abi::WLAN_SCAN_ACK != 0 {
                "started"
            } else if p.flags & abi::WLAN_SCAN_STARTED != 0 {
                "started without ACK"
            } else if p.flags & abi::WLAN_SCAN_ACK != 0 {
                "acknowledged"
            } else if p.flags & abi::WLAN_SCAN_POSTED != 0 {
                "posted"
            } else {
                "not posted"
            };
            self.line(&format!(
                "   Scan {band} GHz index {} {state}, {} of {} channel reports",
                p.index, p.results, p.expected
            ));
            if p.last != 0 {
                self.line(&format!(
                    "   Scan event {:02X} length {} channel {} status {:08X}",
                    p.last, p.length, p.channel, p.status
                ));
            }
        }
        if p.cause == abi::WLAN_FW_RECEIVER_PENDING {
            self.line(&format!("   Queued RX message ID {:02X}", p.last));
        }
        if p.interrupt != 0 {
            if p.interrupt & (1 << 29) != 0 {
                self.line(&format!(
                    "   DMA hardware error, interrupt flags {:08X}",
                    p.interrupt
                ));
            } else {
                self.line(&format!("   Firmware interrupt flags {:08X}", p.interrupt));
            }
        }
        for (bit, step) in [
            (abi::WLAN_STOP_HALT, "runtime processor halt"),
            (abi::WLAN_STOP_TX, "command DMA idle"),
            (abi::WLAN_STOP_QUEUE, "queue disable"),
            (abi::WLAN_STOP_SCHEDULER, "scheduler disable"),
            (abi::WLAN_STOP_RX, "receive DMA idle"),
            (abi::WLAN_STOP_DRAIN, "bus master drain"),
            (abi::WLAN_STOP_PCI, "PCI DMA disable"),
            (abi::WLAN_STOP_RESET, "processor reset"),
        ] {
            if p.stop & bit != 0 {
                self.line(&format!("   Shutdown could not confirm {step}."));
            }
        }
    }

    fn wlan_inventory(&mut self, retry: bool) {
        use deados_abi as abi;
        let mut detail = abi::WlanInventoryV6::default();
        let result = unsafe {
            DeadosQueryWlanInventory(
                (&raw mut detail).cast(),
                size_of::<abi::WlanInventoryV6>() as u32,
            )
        };
        let full = &detail.v5;
        let report = &full.v4;
        let data = &report.v3.v2.inventory;
        if result != 0 {
            self.error("Unable to read WLAN inventory", result);
            return;
        }
        if retry {
            let slot = report
                .v3
                .v2
                .radios
                .iter()
                .take(data.count as usize)
                .position(|r| r.firmware == abi::WLAN_FW_DEFERRED);
            if let Some(index) = slot {
                self.line("Checking wireless startup. This may take a few seconds.");
                let code = unsafe { DeadosResumeWlan(index as u32 + 1) };
                if code != 0 {
                    self.code = 1;
                    match code {
                        21 => self.line("The hardware RF switch blocked startup."),
                        31 => self.line("Wireless startup test failed."),
                        _ => self.error("Unable to resume wireless startup", code),
                    }
                }
                return self.wlan_inventory(false);
            }
            self.line("No wireless startup is waiting for the RF switch.");
            self.code = 1;
        }
        self.line("DeadOS WLAN - PCI inventory");
        if data.count == 0 {
            self.line("No wireless or unidentified PCI network controller detected.");
        }
        for (slot, (item, radio)) in data
            .devices
            .iter()
            .zip(&report.v3.v2.radios)
            .take(data.count as usize)
            .enumerate()
        {
            let label = if item.recognized != 0 {
                "WLAN"
            } else {
                "Unidentified network controller"
            };
            self.line(&format!(
                "{}  {:04X}:{:02X}:{:02X}.{}  VEN_{:04X}&DEV_{:04X}  rev {:02X}",
                label,
                item.segment,
                item.bus,
                item.slot,
                item.function,
                item.vendor,
                item.device,
                item.revision
            ));
            if radio.nvm_version != 0 {
                self.line("   Intel Centrino Ultimate-N 6300 (diagnostics)");
                let switch = match radio.rf_switch {
                    abi::WLAN_RF_ALLOWED => "allowed",
                    abi::WLAN_RF_BLOCKED => "blocked",
                    _ => "unknown",
                };
                self.line(&format!(
                    "   Hardware RF {}  NVM {:04X}  Calibration {}  Radio {:04X}",
                    switch, radio.nvm_version, radio.calibration, radio.radio
                ));
                let [a, b, c, d, e, f] = radio.mac;
                self.line(&format!(
                    "   MAC {a:02X}-{b:02X}-{c:02X}-{d:02X}-{e:02X}-{f:02X}  Channels 2.4 GHz {} / 5 GHz {}",
                    radio.channels_2g, radio.channels_5g
                ));
            } else if item.recognized != 0 {
                if item.firmware_bytes == 0 {
                    self.line("   No matching firmware staged.");
                } else {
                    self.line(&format!(
                        "   Firmware staged ({} bytes).",
                        item.firmware_bytes
                    ));
                }
            }
            if radio.nvm_version != 0 || radio.firmware != 0 {
                let progress = &full.progress[slot];
                let status = |code| match code {
                    abi::WLAN_PROBE_PROFILE => {
                        "   PCI revision, subsystem, capabilities or BAR0 outside driver profile."
                    }
                    abi::WLAN_PROBE_PNP => {
                        "   PnP could not start the Intel driver. Check Device Manager."
                    }
                    abi::WLAN_PROBE_MAP => "   Unable to map the Intel radio registers.",
                    abi::WLAN_PROBE_PCI => {
                        "   PCI device unavailable or command register setup failed."
                    }
                    abi::WLAN_PROBE_TIMER => "   Driver timing source unavailable.",
                    abi::WLAN_PROBE_REMOVED => "   Intel radio registers became inaccessible.",
                    abi::WLAN_PROBE_REVISION => "   Unsupported radio hardware revision.",
                    abi::WLAN_PROBE_HBUS => "   Intel internal register access timed out (HBUS).",
                    abi::WLAN_PROBE_BUSY => {
                        "   Controller busy. Driver could not take exclusive access."
                    }
                    abi::WLAN_PROBE_READY => {
                        "   Timed out waiting for the controller to become ready."
                    }
                    abi::WLAN_PROBE_CLOCK => "   Timed out waiting for the radio clock.",
                    abi::WLAN_PROBE_SIGNATURE => {
                        "   Unexpected NVM signature or OTP addressing mode."
                    }
                    abi::WLAN_PROBE_LOCK => "   Timed out acquiring the NVM semaphore.",
                    abi::WLAN_PROBE_READ => "   Timed out reading the NVM shadow.",
                    abi::WLAN_PROBE_ECC => "   Uncorrectable error reading radio NVM.",
                    abi::WLAN_PROBE_IDENTITY => "   Unexpected board identity in radio NVM.",
                    abi::WLAN_PROBE_LAYOUT => {
                        "   Invalid NVM version, calibration link or channel table."
                    }
                    abi::WLAN_PROBE_MAC => "   Invalid permanent address in radio NVM.",
                    abi::WLAN_PROBE_RADIO => "   Unsupported NVM radio configuration.",
                    abi::WLAN_PROBE_TRIM => {
                        "   Crystal trim outside the NVM shadow. Calibration skipped."
                    }
                    abi::WLAN_PROBE_RESTORE => "   Controller register restore failed.",
                    abi::WLAN_PROBE_QUIESCE => {
                        "   Could not confirm radio DMA shutdown or processor reset."
                    }
                    abi::WLAN_PROBE_FAILED => "   Unexpected Intel radio startup failure.",
                    abi::WLAN_FW_LAB_READY => "   Local lab ready. Run NETDIAG /WLAN /TEST 6.",
                    abi::WLAN_FW_RECEIVER_READY => {
                        "   Receiver setup acknowledged through command 95."
                    }
                    abi::WLAN_FW_VERIFIED => {
                        "   Intel 9.221.4.1 verified in device SRAM, execution disabled."
                    }
                    abi::WLAN_FW_SCAN_COMPLETE => "   Passive scan complete. Radio stopped.",
                    abi::WLAN_FW_SCAN_TIMEOUT => "   Passive scan timed out.",
                    abi::WLAN_FW_SCAN_INVALID => "   Passive scan rejected or incomplete.",
                    abi::WLAN_FW_RUNTIME_ACK => {
                        "   Runtime firmware acknowledged all calibration records. Stopped."
                    }
                    abi::WLAN_FW_RUNTIME_QUEUE => "   INIT complete. Runtime queue setup failed.",
                    abi::WLAN_FW_RUNTIME_NO_REPLY => {
                        "   Runtime signaled ALIVE. No RX reply before timeout."
                    }
                    abi::WLAN_FW_RECEIVER_CONFIG => {
                        "   No usable receiver channel or address. Setup was not sent."
                    }
                    abi::WLAN_FW_RECEIVER_PENDING => {
                        "   A queued RX message blocked the next receiver command."
                    }
                    abi::WLAN_FW_RECEIVER_SETUP => {
                        "   Runtime receiver setup timed out or was rejected."
                    }
                    abi::WLAN_FW_RUNTIME_FAILED if progress.interrupt & (1 << 25) != 0 => {
                        "   INIT complete. Runtime firmware reported an error."
                    }
                    abi::WLAN_FW_RUNTIME_FAILED => {
                        "   INIT complete. Runtime firmware startup or device error."
                    }
                    abi::WLAN_FW_REPLAY_TIMEOUT => {
                        "   Runtime ALIVE verified. Calibration acknowledgement timed out."
                    }
                    abi::WLAN_FW_REPLAY_REJECTED => {
                        "   Runtime calibration record or acknowledgement invalid."
                    }
                    abi::WLAN_FW_CALIB_COMPLETE => {
                        "   Intel INIT calibration complete. Firmware stopped."
                    }
                    abi::WLAN_FW_COMMAND_FAILED => {
                        "   Intel INIT received. Command queue setup failed."
                    }
                    abi::WLAN_FW_COMMAND_TIMEOUT => {
                        "   Intel INIT received. No calibration command acknowledgement."
                    }
                    abi::WLAN_FW_COEX_FAILED => {
                        "   WiMAX coexistence setup was not acknowledged correctly."
                    }
                    abi::WLAN_FW_CRYSTAL_FAILED => {
                        "   Factory crystal trim was not acknowledged correctly."
                    }
                    abi::WLAN_FW_CALIB_EMPTY => {
                        "   Calibration command acknowledged. No results received."
                    }
                    abi::WLAN_FW_CALIB_FULL => {
                        "   INIT receive buffers filled before calibration finished."
                    }
                    abi::WLAN_FW_CALIB_TIMEOUT => {
                        "   Calibration results received. Completion timed out."
                    }
                    abi::WLAN_FW_CALIB_INVALID => {
                        "   Intel INIT calibration returned an invalid response."
                    }
                    abi::WLAN_FW_INIT_IRQ => {
                        "   Intel INIT signaled ALIVE. DMA off, processor reset."
                    }
                    abi::WLAN_FW_INIT_REPLY => {
                        "   Intel INIT ALIVE reply verified. RX stopped, processor reset."
                    }
                    abi::WLAN_FW_INIT_TIMEOUT => "   Intel INIT timed out waiting for ALIVE.",
                    abi::WLAN_FW_NO_REPLY => {
                        "   Intel INIT signaled ALIVE. No RX reply before timeout."
                    }
                    abi::WLAN_FW_BAD_REPLY => "   Intel INIT returned an invalid response.",
                    abi::WLAN_FW_RX_FAILED => "   Intel receive queue unavailable or invalid.",
                    abi::WLAN_FW_INIT_ERROR => {
                        "   Intel radio reported a device or firmware error."
                    }
                    abi::WLAN_FW_FAILED => "   Device firmware transfer or reset check failed.",
                    abi::WLAN_FW_REJECTED => {
                        "   Firmware rejected. Expected Intel 6000 API 4 build 25532."
                    }
                    abi::WLAN_FW_DEFERRED => match radio.rf_switch {
                        abi::WLAN_RF_ALLOWED => {
                            "   RF now allowed. Run NETDIAG /WLAN /RETRY to resume startup."
                        }
                        abi::WLAN_RF_BLOCKED => {
                            "   RF blocked. Turn wireless on, then run NETDIAG /WLAN /RETRY."
                        }
                        _ => "   Startup deferred by RF switch. Current state unknown.",
                    },
                    abi::WLAN_FW_RF_INTERRUPTED => {
                        "   RF blocked again during retry. Startup stopped."
                    }
                    0 => "   No matching firmware staged.",
                    _ => "   Unknown radio startup status.",
                };
                self.line(status(radio.firmware));
                if progress.stop != 0 && progress.cause != 0 {
                    let before = if progress.cause == abi::WLAN_FW_DEFERRED {
                        "RF switch blocked operation."
                    } else {
                        status(progress.cause).trim_start()
                    };
                    self.line(&format!("   Before shutdown - {before}"));
                }
                let t = &report.startup[slot];
                if t.stage != 0 {
                    let stage = if t.stage == 1 { "INIT" } else { "Runtime" };
                    let mut line = format!("   {stage} RX");
                    for id in t.ids.iter().take(usize::from(t.received)) {
                        use core::fmt::Write;
                        let _ = write!(line, " {id:02X}");
                    }
                    self.line(&line);
                    if t.command != 0 {
                        let mut command =
                            format!("   Command {:02X} index {} ", t.command, t.index);
                        if t.reply == 0 {
                            command.push_str("without matching reply");
                        } else {
                            use core::fmt::Write;
                            let _ =
                                write!(command, "reply length {} flags {:02X}", t.length, t.flags);
                            if t.length == 8 {
                                let _ = write!(command, " word {:08X}", t.word);
                            }
                        }
                        self.line(&command);
                    }
                    if t.operations != 0 {
                        self.line(&format!(
                            "   Observed calibration mask {:08X}",
                            t.operations
                        ));
                    }
                }
                self.wlan_progress(progress);
                if progress.interrupt & (1 << 25) != 0 {
                    let fault = detail.faults[slot];
                    if fault.valid == 1 {
                        self.line(&format!(
                            "   Firmware error ID {:08X} line {} last command {:08X}",
                            fault.id, fault.line, fault.command
                        ));
                    } else {
                        self.line("   Firmware error. No valid device error table.");
                    }
                }
                if radio.calibration_records != 0 {
                    self.line(&format!(
                        "   Calibration records received: {}",
                        radio.calibration_records
                    ));
                }
            }
        }
        if data.omitted != 0 {
            self.line(&format!("Additional controllers omitted: {}", data.omitted));
        }
        let scan = &report.v3.scan;
        if scan.slot != 0 {
            self.line(&format!(
                "Passive discovery on adapter {} across {} channels",
                scan.slot, scan.channels
            ));
            for name in scan.entries.iter().take(usize::from(scan.count)) {
                if let Some(bytes) = name.ssid.get(..usize::from(name.len)) {
                    let band = match name.bands {
                        1 => "2.4",
                        2 => "5",
                        3 => "2.4/5",
                        _ => "?",
                    };
                    self.line(&format!("   {band} GHz  {}", win32::text::ssid(bytes)));
                }
            }
            if scan.count == 0 {
                self.line("   No named networks observed.");
            }
            if scan.truncated != 0 {
                self.line("   Additional networks omitted.");
            }
        }
        self.line("Wireless networking is not active.");
    }

    pub(super) fn netdiag(&mut self, arg: &str) {
        let arg = arg.trim();
        let mut words = arg.split_ascii_whitespace();
        if words
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case("/wlan"))
        {
            match (words.next(), words.next()) {
                (None, None) => return self.wlan_inventory(false),
                (Some(s), None) if s.eq_ignore_ascii_case("/retry") => {
                    return self.wlan_inventory(true);
                }
                (Some(s), None) if s.eq_ignore_ascii_case("/all") => {
                    return self.wlan_lab(deados_abi::WLAN_LAB_BEGIN);
                }
                (Some(s), None) if s.eq_ignore_ascii_case("/report") => {
                    return self.wlan_lab(deados_abi::WLAN_LAB_REPORT);
                }
                (Some(s), None) if s.eq_ignore_ascii_case("/reset") => {
                    return self.wlan_lab(deados_abi::WLAN_LAB_RESET);
                }
                (Some(s), Some(band))
                    if s.eq_ignore_ascii_case("/listen") && words.next().is_none() =>
                {
                    match band {
                        "2.4" => return self.wlan_lab(deados_abi::WLAN_LAB_LISTEN_2G),
                        "5" => return self.wlan_lab(deados_abi::WLAN_LAB_LISTEN_5G),
                        _ => {}
                    }
                }
                (Some(s), Some(hex))
                    if (s.eq_ignore_ascii_case("/find")
                        || s.eq_ignore_ascii_case("/station")
                        || s.eq_ignore_ascii_case("/link")
                        || s.eq_ignore_ascii_case("/auth")
                        || s.eq_ignore_ascii_case("/assoc")
                        || s.eq_ignore_ascii_case("/eapol"))
                        && words.next().is_none() =>
                {
                    return self.wlan_find(hex, s);
                }
                (Some(s), Some(n)) if s.eq_ignore_ascii_case("/test") && words.next().is_none() => {
                    if let Ok(id @ 1..=6) = n.parse::<u32>() {
                        return self.wlan_lab(id);
                    }
                }
                _ => {}
            }
        }
        let index = if arg.is_empty() {
            None
        } else if let Ok(i @ 1..) = arg.parse::<u32>() {
            Some(i)
        } else {
            self.line("NETDIAG [index | /WLAN [/RETRY | /ALL | /TEST 1-6 | /LISTEN 2.4|5 | /FIND hexSSID | /STATION hexSSID | /LINK hexSSID | /AUTH hexSSID | /ASSOC hexSSID | /EAPOL hexSSID | /REPORT | /RESET]]");
            self.code = 1;
            return;
        };
        let report = match snapshot(index) {
            Ok(info) => info,
            Err(232) => {
                self.line("No started Ethernet adapter.");
                return;
            }
            Err(error) => {
                self.error("Unable to query network diagnostics", error);
                return;
            }
        };
        let extended = &report.v2;
        let info = &extended.base;
        self.line("DeadOS Ethernet diagnostics");
        self.line(&format!(
            "Media: {}{}",
            if info.flags & NET_DIAG_LINK_UP != 0 {
                "Connected"
            } else {
                "Disconnected"
            },
            if info.flags & NET_DIAG_LINK_UP != 0 && info.speed_mbps != 0 {
                format!(
                    " / {} Mbps / {}",
                    info.speed_mbps,
                    if info.flags & NET_DIAG_FULL_DUPLEX != 0 {
                        "full duplex"
                    } else {
                        "half duplex"
                    }
                )
            } else {
                alloc::string::String::new()
            }
        ));
        self.line(&format!(
            "DHCP: {}  Offers: {}  ACKs: {}",
            match info.dhcp_phase {
                0 => "Disconnected",
                1 => "Discovering",
                2 => "Requesting",
                3 => "Checking address",
                4 => "Bound",
                5 => "Address conflict",
                _ => "Unknown",
            },
            info.dhcp_offers,
            info.dhcp_acks
        ));
        self.line(&format!(
            "Gateway: {}",
            match info.gateway {
                0 => "Not configured",
                1 => "Resolving",
                2 => "Awaiting reply",
                3 => "Reachable",
                4 => "Timeout",
                _ => "Unknown",
            }
        ));
        self.line(&format!(
            "Driver: RX {}  TX queued {}  Dropped {}",
            info.received, info.submitted, info.dropped
        ));
        if info.flags & NET_DIAG_INTEL != 0 {
            self.line(&format!("TX descriptors completed: {}", info.completed));
            self.line(&format!(
                "MAC: RX {}  TX {}  CRC errors {}",
                info.mac_received, info.mac_transmitted, info.crc_errors
            ));
            self.line(&format!(
                "Rings: RX head {} tail {}  TX head {} tail {}",
                info.rx_head, info.rx_tail, info.tx_head, info.tx_tail
            ));
            self.line(&format!(
                "MAC STATUS {:08X}  RCTL {:08X}  TCTL {:08X}",
                info.mac_status, info.rx_control, info.tx_control
            ));
            self.line(&format!(
                "TXDCTL {:08X}/{:08X} TARC {:08X}/{:08X}",
                extended.tx_desc_control[0],
                extended.tx_desc_control[1],
                extended.tx_arbitration[0],
                extended.tx_arbitration[1]
            ));
            self.line(&format!(
                "TX ring {} B {}  TIDV {} TADV {}  CTRL_EXT {:08X}",
                extended.tx_ring_bytes,
                if extended.tx_ring_matches != 0 {
                    "OK"
                } else {
                    "Mismatch"
                },
                extended.tx_delay,
                extended.tx_absolute_delay,
                extended.extended_control
            ));
            if report.pending_valid != 0 {
                self.line(&format!(
                    "Oldest TX: len {} cmd {:02X} status {:02X}",
                    report.pending_descriptor & 0xffff,
                    (report.pending_descriptor >> 16) & 255,
                    report.pending_descriptor >> 24
                ));
            }
            if report.chipset_flags & NET_DIAG_PCH != 0 {
                self.line(&format!(
                    "PBA {:08X}->{:08X} PBS {:08X} DMA {:08X}",
                    report.packet_buffer_before,
                    report.packet_buffer,
                    report.packet_buffer_size,
                    report.dma_control
                ));
                self.line(&format!(
                    "FWSM {:08X} FEXTNVM {:08X} Reset {}",
                    report.firmware_status,
                    report.nvm_config,
                    if report.chipset_flags & NET_DIAG_PHY_RESET != 0 {
                        "MAC+PHY"
                    } else {
                        "MAC"
                    }
                ));
                if report.chipset_flags & NET_DIAG_PHY_POWER_VALID != 0 {
                    self.line(&format!(
                        "PHY power {:04X} K1 {}",
                        report.phy_power,
                        if report.phy_power & (1 << 14) != 0 {
                            "enabled"
                        } else {
                            "disabled"
                        }
                    ));
                }
            }
            if info.flags & NET_DIAG_PHY_VALID != 0 {
                self.line(&format!(
                    "PHY: {}  BMSR {:04X}  BMCR {:04X}",
                    if info.phy_status & 4 != 0 {
                        "Link up"
                    } else {
                        "Link down"
                    },
                    info.phy_status,
                    info.phy_control
                ));
            }
        }
    }
}
