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
}

pub(super) fn snapshot() -> Result<NetworkDiagnosticsV3, u32> {
    let mut data = MaybeUninit::<NetworkDiagnosticsV3>::uninit();
    let result = unsafe {
        DeadosQueryNetworkDiagnostics(
            data.as_mut_ptr().cast(),
            size_of::<NetworkDiagnosticsV3>() as u32,
        )
    };
    if result == 0 {
        Ok(unsafe { data.assume_init() })
    } else {
        Err(result)
    }
}

impl Shell {
    pub(super) fn netdiag(&mut self, arg: &str) {
        if !arg.trim().is_empty() {
            self.line("NETDIAG");
            self.code = 1;
            return;
        }
        let report = match snapshot() {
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
