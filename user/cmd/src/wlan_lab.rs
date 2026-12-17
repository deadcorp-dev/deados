//! Local 6300 experiments on an explicitly enabled diagnostic boot.
use super::Shell;
use alloc::format;
use deados_abi as abi;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn DeadosWlanLab(action: u32, report: *mut abi::WlanLabReport, bytes: u32) -> u32;
}

const TESTS: [&str; abi::WLAN_LAB_TESTS] = [
    "Baseline",
    "Radio ID",
    "Radio + power",
    "Full calib",
    "Replay only",
    "Passive scan",
];

fn read_report() -> Result<abi::WlanLabReportV4, u32> {
    let mut report = abi::WlanLabReportV4::default();
    let code = unsafe {
        DeadosWlanLab(
            abi::WLAN_LAB_REPORT,
            (&raw mut report).cast(),
            size_of::<abi::WlanLabReportV4>() as u32,
        )
    };
    if code == 0 { Ok(report) } else { Err(code) }
}

fn action(id: u32) -> u32 {
    unsafe { DeadosWlanLab(id, core::ptr::null_mut(), 0) }
}

fn passed(row: &abi::WlanLabRow) -> bool {
    matches!(
        row.firmware,
        abi::WLAN_FW_RECEIVER_READY | abi::WLAN_FW_RUNTIME_ACK | abi::WLAN_FW_SCAN_COMPLETE
    )
}

impl Shell {
    pub(super) fn wlan_find(&mut self, hex: &str, operation: &str) {
        if !(2..=64).contains(&hex.len())
            || hex.len() % 2 != 0
            || !hex.bytes().all(|c| c.is_ascii_hexdigit())
            || hex.bytes().all(|c| c == b'0')
        {
            self.line("Expected 1-32 SSID bytes encoded as hexadecimal pairs.");
            self.code = 1;
            return;
        }
        let mut result = abi::WlanLookup {
            len: (hex.len() / 2) as u32,
            ..Default::default()
        };
        for (i, dst) in result.name[..hex.len() / 2].iter_mut().enumerate() {
            *dst = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
        }
        let mut rejected = false;
        let first_key = operation.eq_ignore_ascii_case("/eapol");
        let assoc = first_key || operation.eq_ignore_ascii_case("/assoc");
        let auth = assoc || operation.eq_ignore_ascii_case("/auth");
        let link = operation.eq_ignore_ascii_case("/link");
        let station = operation.eq_ignore_ascii_case("/station") || link || auth;
        let actions = if first_key {
            [abi::WLAN_LAB_EAPOL_2G, 0]
        } else if assoc {
            [abi::WLAN_LAB_ASSOC_2G, 0]
        } else if auth {
            [abi::WLAN_LAB_AUTH_2G, 0]
        } else if link {
            [abi::WLAN_LAB_LINK_2G, abi::WLAN_LAB_LINK_5G]
        } else if station {
            [abi::WLAN_LAB_STATION_2G, abi::WLAN_LAB_STATION_5G]
        } else {
            [abi::WLAN_LAB_FIND_2G, abi::WLAN_LAB_FIND_5G]
        };
        for (action, band) in actions.into_iter().zip(["2.4 GHz", "5 GHz"]) {
            if action == 0 {
                break;
            }
            let code = unsafe {
                DeadosWlanLab(
                    action,
                    (&raw mut result).cast(),
                    size_of::<abi::WlanLookup>() as u32,
                )
            };
            if code != 0 {
                if station
                    && matches!(code, 31 | 1117)
                    && let Ok(report) = read_report()
                {
                    self.show_lab(&report);
                }
                return self.lab_error(code);
            }
            let has = |flag| result.flags & flag != 0;
            rejected |= has(abi::WLAN_MATCH_REJECTED);
            if result.channel == 0 {
                continue;
            }
            self.line(&format!(
                "Exact name observed on {band}, channel {}, beacon interval {} TU.",
                result.channel, result.interval
            ));
            if has(abi::WLAN_MATCH_RSN) {
                self.line(&format!(
                    "RSN advertised  PSK {}  SAE {}  CCMP group {}  pairwise {}",
                    has(abi::WLAN_MATCH_PSK),
                    has(abi::WLAN_MATCH_SAE),
                    has(abi::WLAN_MATCH_GROUP_CCMP),
                    has(abi::WLAN_MATCH_PAIRWISE_CCMP)
                ));
                self.line(&format!(
                    "Management frame protection  capable {}  required {}",
                    has(abi::WLAN_MATCH_MFPC),
                    has(abi::WLAN_MATCH_MFPR)
                ));
            } else if result.capability & 16 != 0 {
                self.line("Privacy advertised without RSN.");
            } else {
                self.line("No privacy or RSN advertised.");
            }
            if has(abi::WLAN_MATCH_MULTIPLE) {
                self.line("Multiple BSSIDs or profiles observed on this band. Showing the first.");
            }
            if rejected {
                self.line("Some matching beacons failed validation.");
            }
            if auth {
                return self.wlan_auth_result(result.flags, assoc, first_key);
            }
            if station {
                if link && result.flags >> abi::WLAN_MATCH_RATE_SHIFT == 0 {
                    self.line("Link test skipped. No compatible legacy basic rate.");
                    self.code = 2;
                    return;
                }
                if !has(abi::WLAN_MATCH_STATION_ACK) {
                    self.line("Station test skipped. Requires a single validated PSK/CCMP profile without mandatory management frame protection.");
                    self.code = 2;
                    return;
                }
                if link {
                    if !has(abi::WLAN_MATCH_LINK_READY) {
                        self.line("Link test did not confirm the management queue.");
                        self.code = 1;
                        return;
                    }
                    let kbps = (result.flags >> abi::WLAN_MATCH_RATE_SHIFT) * 500;
                    self.line(&format!(
                        "Basic rate {kbps} kb/s. Both retry tables acknowledged."
                    ));
                    self.line("Empty management queue verified and stopped. No frame sent.");
                } else {
                    self.line("Firmware acknowledged broadcast and AP entries. Radio stopped. No connection attempted.");
                }
            } else {
                self.line("Passive observation only. No connection attempted.");
            }
            self.code = 0;
            return;
        }
        if rejected {
            self.line("Matching name received without a usable infrastructure beacon.");
            self.code = 2;
        } else {
            self.line("Exact name not observed during this survey.");
            self.code = 3;
        }
    }

    fn wlan_auth_result(&mut self, flags: u32, assoc: bool, first_key: bool) {
        let status = flags >> abi::WLAN_AUTH_STATUS_SHIFT;
        self.code = 1;
        match (flags >> abi::WLAN_AUTH_SHIFT) & 31 {
            abi::WLAN_AUTH_RESTRICTED => {
                self.line("No request sent. Check the unique PSK/CCMP profile, basic rates and active channel 1-11 power limits.");
                self.code = 2;
            }
            abi::WLAN_AUTH_NO_BEACON => {
                self.line("No request sent. Could not reconfirm the beacon after tuning.")
            }
            abi::WLAN_AUTH_NO_COMPLETION => self.line("No matching firmware transmit completion."),
            abi::WLAN_AUTH_TX_FAILED => self.line(&format!(
                "Firmware transmit failed with status {status:02X}."
            )),
            abi::WLAN_AUTH_NO_REPLY => {
                self.line("Transmit completed without a matching authentication response.")
            }
            abi::WLAN_AUTH_RESPONSE if status != 0 => self.line(&format!(
                "AP refused Open System authentication with status {status}."
            )),
            abi::WLAN_ASSOC_NO_COMPLETION if assoc => {
                self.line("Authenticated. No association transmit completion.")
            }
            abi::WLAN_ASSOC_TX_FAILED if assoc => self.line(&format!(
                "Authenticated. Association transmit failed with status {status:02X}."
            )),
            abi::WLAN_ASSOC_NO_REPLY if assoc => {
                self.line("Authenticated. No matching valid association reply.")
            }
            abi::WLAN_ASSOC_REFUSED if assoc && status != 0 => {
                self.line(&format!("AP refused association with status {status}."))
            }
            state @ (abi::WLAN_FIRST_KEY | abi::WLAN_NO_FIRST_KEY)
                if first_key
                    && (1..=2007).contains(&status)
                    && flags & abi::WLAN_MATCH_LINK_READY != 0 =>
            {
                self.line(&format!("AP accepted association. AID {status}."));
                if state == abi::WLAN_FIRST_KEY {
                    self.line("First WPA2 message received. No key reply sent. Radio stopped.");
                    self.code = 0;
                } else {
                    self.line("No matching first WPA2 message within 500 ms. Radio stopped.");
                    self.code = 2;
                }
            }
            abi::WLAN_ASSOC_ACCEPTED
                if assoc
                    && !first_key
                    && (1..=2007).contains(&status)
                    && flags & abi::WLAN_MATCH_LINK_READY != 0 =>
            {
                self.line(&format!("AP accepted association. AID {status}. Radio stopped before WPA key exchange. Offline."));
                self.code = 0;
            }
            abi::WLAN_AUTH_RESPONSE if !assoc && flags & abi::WLAN_MATCH_LINK_READY != 0 => {
                self.line("AP accepted Open System authentication. Radio stopped. No association or WPA key exchange.");
                self.code = 0;
            }
            _ => self.line("Invalid authentication result."),
        }
    }

    fn lab_error(&mut self, code: u32) {
        self.code = 1;
        match code {
            50 => {
                self.line("Intel 6300 lab unavailable. Check the lab boot entry and NETDIAG /WLAN.")
            }
            21 => self.line("Radio switched off. Turn wireless on and repeat the command."),
            31 => self.line("Lab halted. Hardware state uncertain. No more tests this boot."),
            _ => self.error("Unable to run Intel 6300 diagnostics", code),
        }
    }

    fn show_lab(&self, dma: &abi::WlanLabReportV4) {
        let full = &dma.v3;
        let report = &full.v2;
        self.line("Intel 6300   P = setup profile   Cal = record count and operation mask");
        self.line("   Test           P Result   Cmd/Idx  Cal           Detail");
        for (i, row) in report.v1.rows.iter().enumerate() {
            let title = if row.progress.flags & abi::WLAN_SCAN_LISTEN != 0 {
                "RXON listen"
            } else {
                TESTS[i]
            };
            let prefix = format!("{}  {:<14}", i + 1, title);
            if row.firmware == 0 {
                self.line(&format!("{prefix}  - not run"));
                continue;
            }
            let t = &row.startup;
            let p = &row.progress;
            let fault = &row.fault;
            let state = if passed(row) { "PASS" } else { "FAIL" };
            let detail = if p.stop != 0 {
                format!("stop mask {:02X}", p.stop)
            } else if row.firmware == abi::WLAN_PROBE_HBUS {
                alloc::string::String::from("HBUS timeout")
            } else if fault.valid == 1 {
                format!(
                    "FW {:X} line {} cmd {:02X}",
                    fault.id,
                    fault.line,
                    fault.command & 255
                )
            } else if t.command == 0x4e {
                if row.firmware == abi::WLAN_FW_RUNTIME_QUEUE {
                    format!("Management queue setup failed")
                } else {
                    format!(
                        "Link quality reply {:02X} length {} flags {:02X}",
                        t.reply, t.length, t.flags
                    )
                }
            } else if t.command == 0x18 {
                if t.reply == 0x18 && matches!(t.length, 5 | 8) {
                    format!("ADD_STA status {:02X} flags {:02X}", t.word, t.flags)
                } else {
                    format!("ADD_STA reply {:02X} length {}", t.reply, t.length)
                }
            } else if p.band != 0 {
                format!(
                    "{} GHz {}/{}  names {}",
                    if p.band == 2 { "2.4" } else { "5" },
                    p.results,
                    p.expected,
                    row.names
                )
            } else if p.last != 0 {
                format!("queued RX {:02X}", p.last)
            } else if passed(row) {
                format!("ACK {:02X}", t.reply)
            } else {
                let stage = if t.stage == 1 { "INIT" } else { "runtime" };
                format!("{stage} status {} RX {:02X}", row.firmware, t.reply)
            };
            self.line(&format!(
                "{prefix} {} {state:<7}  {:02X}/{:<2}   {:2} {:08X}   {detail}",
                row.profile, t.command, t.index, row.records, t.operations
            ));
        }
        let scan = &report.v1.rows[5];
        let p = &scan.progress;
        if p.flags & abi::WLAN_SCAN_LISTEN != 0 {
            self.wlan_progress(p);
        } else if p.flags & abi::WLAN_SCAN_POSTED != 0 {
            let phase = if p.flags & abi::WLAN_SCAN_DONE != 0 {
                "complete"
            } else if p.flags & abi::WLAN_SCAN_STARTED != 0 {
                "started"
            } else if p.flags & abi::WLAN_SCAN_ACK != 0 {
                "ACK"
            } else {
                "posted"
            };
            self.line(&format!(
                "Scan {} GHz #{} {} {}/{}   Q4 {:02X}->{:02X}   RX {}->{}",
                if p.band == 2 { "2.4" } else { "5" },
                p.index,
                phase,
                p.results,
                p.expected,
                report.before,
                report.after,
                report.closed_before,
                report.closed_after
            ));
            self.line(&format!(
                "No Q4 polling   {} bytes in 2 buffers   {} channels completed earlier",
                dma.command_bytes, dma.completed_channels
            ));
            if p.last != 0 && !passed(scan) {
                self.line(&format!(
                    "Last scan event {:02X} length {} channel {} status {:08X}",
                    p.last, p.length, p.channel, p.status
                ));
            }
            if p.interrupt & (1 << 29) != 0 {
                self.line(&format!(
                    "DMA error at {} us  INT {:08X}  FH {:08X}",
                    dma.dma_us, p.interrupt, dma.fh_interrupt
                ));
                self.line(&format!(
                    "TX error {:08X}  status {:08X}  credit {:08X}  buffer {:08X}",
                    dma.dma_error, dma.dma_status, dma.dma_credit, dma.dma_buffer
                ));
            } else if p.interrupt != 0 {
                self.line(&format!("Interrupt flags {:08X}", p.interrupt));
            }
            if full.samples == 0 {
                self.line("No final queue sample. FFFFFFFF means unavailable.");
            } else {
                self.line(&format!(
                    "Final GP {:08X}  GP1 {:08X}  TX {:08X}  TX error {:08X}",
                    report.gp, report.mailbox, report.tx_status, report.tx_error
                ));
                if full.fault != 0 {
                    let source = match full.fault {
                        1 => "TX status",
                        2 => "Q4",
                        3 => "MAC clock",
                        4 => "TX error",
                        _ => "unknown",
                    };
                    let recovery = match full.recovery {
                        1 => "read recovered",
                        2 => "read OK after halt",
                        _ => "access unconfirmed",
                    };
                    let issue = if full.fault == 3 {
                        "Clock lost"
                    } else {
                        "HBUS timeout"
                    };
                    self.line(&format!(
                        "{issue} at {} us ({source})  GP {:08X}  INT {:08X}",
                        full.first_bad_us, full.first_gp, full.first_interrupt
                    ));
                    self.line(&format!(
                        "Before scan Q4 {:02X}  {} final reads  {recovery}",
                        report.before, full.samples
                    ));
                } else {
                    self.line(&format!(
                        "Final read at {} us Q4 {:02X}",
                        full.last_good_us, full.last_pointer
                    ));
                }
            }
            if p.stop != 0 {
                self.line(&format!(
                    "Stop Q4 {:08X}  scheduler {:08X}  prior status {}",
                    report.queue, report.scheduler, p.cause
                ));
            }
        } else if scan.firmware != 0 && !passed(scan) {
            self.line(&format!(
                "Scan not posted. Status {}  prior status {}  INT {:08X}",
                scan.firmware, p.cause, p.interrupt
            ));
        }
        if scan.fault.valid == 1 && p.stop != 0 {
            self.line(&format!(
                "Firmware error {:08X} line {} last command {:08X}",
                scan.fault.id, scan.fault.line, scan.fault.command
            ));
        }
        if report.v1.stopped != 0 {
            self.line("Lab stopped for this boot. Results are still available.");
        }
    }

    pub(super) fn wlan_lab(&mut self, request: u32) {
        let mut report = match read_report() {
            Ok(report) => report,
            Err(error) => return self.lab_error(error),
        };
        if request == abi::WLAN_LAB_REPORT {
            self.show_lab(&report);
            return;
        }
        if report.v3.v2.v1.stopped != 0 {
            self.show_lab(&report);
            return self.lab_error(31);
        }
        if request == abi::WLAN_LAB_RESET {
            let code = action(request);
            if code != 0 {
                return self.lab_error(code);
            }
            self.line("Radio reset confirmed. Previous test results retained.");
            return;
        }
        if matches!(request, abi::WLAN_LAB_LISTEN_2G | abi::WLAN_LAB_LISTEN_5G) {
            self.line("Listening for beacons using direct channel tuning...");
            let code = action(request);
            let latest = match read_report() {
                Ok(new) => new,
                Err(error) => return self.lab_error(error),
            };
            self.show_lab(&latest);
            if code != 0 {
                return self.lab_error(code);
            }
            let row = &latest.v3.v2.v1.rows[5];
            if row.progress.flags & abi::WLAN_SCAN_LISTEN == 0 || !passed(row) {
                self.code = 1;
            }
            return;
        }
        let all = request == abi::WLAN_LAB_BEGIN;
        if all {
            let code = action(request);
            if code != 0 {
                return self.lab_error(code);
            }
        }
        let mut failed = false;
        // Collect the scan before optional power experiments can retire
        // the radio. Keep table rows ordered by test number.
        for id in [2, 6, 5, 1, 3, 4] {
            let i = (id - 1) as usize;
            let name = TESTS[i];
            if !all && request != id {
                continue;
            }
            if all && id == 6 && !passed(&report.v3.v2.v1.rows[1]) {
                self.line("Scan skipped. Radio ID did not reach the power acknowledgement.");
                continue;
            }
            self.line(&format!("Running {id}  {name}..."));
            let code = action(id);
            report = match read_report() {
                Ok(new) => new,
                Err(error) => return self.lab_error(error),
            };
            if code != 0 {
                self.lab_error(code);
                break;
            }
            failed |= !passed(&report.v3.v2.v1.rows[i]);
        }
        self.show_lab(&report);
        if failed {
            self.code = 1;
        }
    }
}
