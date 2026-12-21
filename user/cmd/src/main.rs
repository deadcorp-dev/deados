//! The initial DeadOS command interpreter, using ordinary console, filesystem,
//! environment and process APIs. The console provider owns presentation/input.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::{format, string::String, vec::Vec};
use core::ptr::{null, null_mut};
use win32::{
    command,
    runtime::{OwnedHandle, string, wide},
    *,
};
use deados_branding::RELEASE;
#[cfg(feature = "status-probe")]
mod regression;
mod netdiag;
mod wlan_lab;
struct Shell {
    out: Handle,
    code: u32,
    echo: bool,
}
fn cwd() -> String {
    let mut buffer = [0u16; 260];
    let len = unsafe { GetCurrentDirectoryW(buffer.len() as u32, buffer.as_mut_ptr()) } as usize;
    if len == 0 || len >= buffer.len() {
        String::from("C:\\")
    } else {
        string(&buffer[..len])
    }
}
fn argument(text: &str) -> String {
    let units: Vec<_> = text.encode_utf16().collect();
    let (first, _) = command::argument(&units);
    string(&first)
}
impl Shell {
    fn ipconfig(&mut self, arg: &str) {
        use win32::iphlpapi::{GetAdaptersInfo, IpAdapterInfo};
        let all = arg.trim().eq_ignore_ascii_case("/all");
        if !arg.trim().is_empty() && !all {
            self.line("IPCONFIG [/ALL]");
            self.code = 1;
            return;
        }
        let mut bytes = 0;
        let result = unsafe { GetAdaptersInfo(null_mut(), &mut bytes) };
        self.line("DeadOS IP Configuration");
        self.line("");
        if result == 232 {
            self.line("No started IPv4 network adapters.");
            return;
        }
        if result != 111 || bytes == 0 {
            self.error("Unable to size network adapters", result);
            return;
        }
        let count = (bytes as usize).div_ceil(core::mem::size_of::<IpAdapterInfo>());
        let mut buffer = Vec::<IpAdapterInfo>::with_capacity(count);
        let mut cursor = buffer.as_mut_ptr();
        let result = unsafe { GetAdaptersInfo(cursor, &mut bytes) };
        if result != 0 {
            self.error("Unable to query network adapters", result);
            return;
        }
        // The provider links records within this buffer for the duration of the call.
        while !cursor.is_null() {
            let info = unsafe { &*cursor };
            self.ip_adapter(info, all);
            cursor = info.next;
        }
    }
    fn ip_adapter(&self, info: &win32::iphlpapi::IpAdapterInfo, all: bool) {
        fn ascii(bytes: &[u8]) -> &str {
            core::str::from_utf8(
                &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())],
            )
            .unwrap_or("")
        }
        let medium = if info.kind == 71 { "Wi-Fi" } else { "Ethernet" };
        self.line(&format!("{medium} adapter {}:", info.index));
        self.line(&format!(
            "   Description . . . . . . : {}",
            ascii(&info.description)
        ));
        if all {
            if let Ok(diag) = netdiag::snapshot(Some(info.index)) {
                self.line(&format!(
                    "   Media State . . . . . . : {}",
                    if diag.v2.base.flags & deados_abi::NET_DIAG_LINK_UP != 0 { "Connected" } else { "Disconnected" }
                ));
            }
            self.line(&format!(
                "   Physical Address. . . . : {:02X}-{:02X}-{:02X}-{:02X}-{:02X}-{:02X}",
                info.address[0],
                info.address[1],
                info.address[2],
                info.address[3],
                info.address[4],
                info.address[5]
            ));
            self.line("   DHCP Enabled. . . . . . : Yes");
            self.line(&format!(
                "   DHCP Server . . . . . . : {}",
                ascii(&info.dhcp_server.address)
            ));
        }
        self.line(&format!(
            "   IPv4 Address. . . . . . : {}",
            ascii(&info.ip_address_list.address)
        ));
        self.line(&format!(
            "   Subnet Mask . . . . . . : {}",
            ascii(&info.ip_address_list.mask)
        ));
        self.line(&format!(
            "   Default Gateway . . . . : {}",
            ascii(&info.gateway_list.address)
        ));
        if ascii(&info.ip_address_list.address) == "0.0.0.0" {
            self.line("   No IPv4 address has been configured.");
            self.line("   Run NETDIAG for link and DHCP diagnostics.");
        }
    }
    fn write(&self, text: &str) {
        // Console output uses UTF-16. Redirected diagnostics are byte streams.
        if unsafe { matches!(GetFileType(self.out), 1 | 3) } {
            let mut rest = text.as_bytes();
            while !rest.is_empty() {
                let mut n = 0;
                if unsafe { WriteFile(self.out, rest.as_ptr().cast(), rest.len() as u32, &mut n, null_mut()) } == 0 || n == 0 {
                    break;
                }
                rest = &rest[n as usize..];
            }
            return;
        }
        let units: Vec<_> = text.encode_utf16().collect();
        if !units.is_empty() {
            unsafe {
                let mut written = 0;
                WriteConsoleW(
                    self.out,
                    units.as_ptr(),
                    units.len() as u32,
                    &mut written,
                    null_mut(),
                );
            }
        }
    }
    fn line(&self, text: &str) {
        self.write(text);
        self.write("\r\n");
    }
    fn error(&mut self, context: &str, error: u32) {
        self.code = 1;
        self.line(&format!("{context} (Windows error {error})"));
    }
    fn version(&self) {
        self.line(&format!("DeadOS [Version {RELEASE}]"));
    }
    fn clear(&mut self) {
        unsafe {
            let mut info = ConsoleScreenBufferInfo::default();
            if GetConsoleScreenBufferInfo(self.out, (&raw mut info).cast()) == 0 {
                self.error("Unable to clear the console", GetLastError());
                return;
            }
            let length = info.size.x as u32 * info.size.y as u32;
            let mut count = 0;
            if FillConsoleOutputCharacterW(self.out, 32, length, 0, &mut count) == 0
                || FillConsoleOutputAttribute(self.out, info.attributes, length, 0, &mut count) == 0
                || SetConsoleCursorPosition(self.out, 0) == 0
            {
                self.error("Unable to clear the console", GetLastError());
            }
        }
    }
    fn dir(&mut self, arg: &str) {
        unsafe {
            let bare = arg.eq_ignore_ascii_case("/b") || arg.starts_with("/b ");
            let raw = if bare {
                arg.get(2..).unwrap_or("").trim()
            } else {
                arg.trim()
            };
            if raw.starts_with('/') {
                self.line("DIR [path or wildcard] [/B]");
                self.code = 1;
                return;
            }
            let mut pattern = if raw.is_empty() {
                String::from("*")
            } else {
                argument(raw)
            };
            if GetFileAttributesW(wide(&pattern).as_ptr()) & 0x10 != 0
                && GetFileAttributesW(wide(&pattern).as_ptr()) != u32::MAX
            {
                if !pattern.ends_with('\\') {
                    pattern.push('\\');
                }
                pattern.push('*');
            } else if pattern.ends_with('\\') {
                pattern.push('*');
            }
            if !bare {
                self.line(&format!(
                    " Directory of {}",
                    if raw.is_empty() {
                        cwd()
                    } else {
                        String::from(raw)
                    }
                ));
                self.line("");
            }
            let mut data: FindData = core::mem::zeroed();
            let search = FindFirstFileW(wide(&pattern).as_ptr(), &mut data);
            if search as isize == -1 {
                self.error("File Not Found", GetLastError());
                return;
            }
            let (mut files, mut dirs, mut bytes) = (0u32, 0u32, 0u64);
            loop {
                let name = string(&data.file_name);
                if name != "." && name != ".." {
                    if data.attributes & 0x10 != 0 {
                        dirs += 1;
                        if bare {
                            self.line(&name)
                        } else {
                            self.line(&format!("        <DIR>          {name}"))
                        }
                    } else {
                        files += 1;
                        let len = (u64::from(data.size_high) << 32) | u64::from(data.size_low);
                        bytes += len;
                        if bare {
                            self.line(&name)
                        } else {
                            self.line(&format!("{len:>20} {name}"))
                        }
                    }
                }
                if FindNextFileW(search, &mut data) == 0 {
                    break;
                }
            }
            let error = GetLastError();
            FindClose(search);
            if error != 18 {
                self.error("Directory enumeration failed", error);
            }
            if !bare {
                self.line(&format!("{files:>13} File(s) {bytes:>12} bytes"));
                self.line(&format!("{dirs:>13} Dir(s)"));
            }
        }
    }
    fn change_dir(&mut self, arg: &str) {
        if arg.is_empty() {
            self.line(&cwd());
            return;
        }
        let arg = if arg.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("/d ")) {
            arg[3..].trim()
        } else {
            arg
        };
        let path = argument(arg);
        unsafe {
            if SetCurrentDirectoryW(wide(&path).as_ptr()) == 0 {
                self.error("The system cannot find the path specified.", GetLastError());
            }
        }
    }
    fn file_type(&mut self, arg: &str) {
        if arg.is_empty() {
            self.line("The syntax of the command is incorrect.");
            self.code = 1;
            return;
        }
        unsafe {
            let path = argument(arg);
            let Some(file) = OwnedHandle::new(CreateFileW(
                wide(&path).as_ptr(),
                0x80000000,
                3,
                null(),
                3,
                0x80,
                null_mut(),
            )) else {
                self.error("Unable to open file", GetLastError());
                return;
            };
            let mut buffer = [0u8; 1024];
            let mut total = 0;
            loop {
                let mut read = 0;
                if ReadFile(
                    file.raw(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut read,
                    null_mut(),
                ) == 0
                {
                    self.error("Read failed", GetLastError());
                    return;
                }
                if read == 0 {
                    break;
                }
                // Initial console is text-oriented; do not interpret binary
                // control sequences or claim binary/Unicode codepage fidelity.
                let text = String::from_utf8_lossy(&buffer[..read as usize]);
                let normalized: String = text
                    .chars()
                    .map(|c| {
                        if c.is_control() && !matches!(c, '\r' | '\n' | '\t') {
                            '?'
                        } else {
                            c
                        }
                    })
                    .collect();
                self.write(&normalized);
                total += read;
                if total >= 65536 {
                    self.line("\r\n[Output limited to 64 KiB.]");
                    self.code = 1;
                    break;
                }
            }
            self.line("");
        }
    }
    fn set(&mut self, arg: &str) {
        unsafe {
            if let Some((name, value)) = arg.split_once('=') {
                let value = wide(value);
                if SetEnvironmentVariableW(
                    wide(name).as_ptr(),
                    if value.len() == 1 {
                        null()
                    } else {
                        value.as_ptr()
                    },
                ) == 0
                {
                    self.error("Environment variable update failed", GetLastError());
                }
            } else if !arg.is_empty() {
                let mut value = [0u16; 4096];
                let n = GetEnvironmentVariableW(
                    wide(arg).as_ptr(),
                    value.as_mut_ptr(),
                    value.len() as u32,
                );
                if n == 0 || n as usize >= value.len() {
                    self.error("Environment variable not found", GetLastError())
                } else {
                    self.line(&format!("{arg}={}", string(&value[..n as usize])))
                }
            } else {
                let block = GetEnvironmentStringsW();
                if block.is_null() {
                    self.error("Environment unavailable", GetLastError());
                    return;
                }
                let mut offset = 0;
                while offset < 4096 && *block.add(offset) != 0 {
                    let start = offset;
                    while offset < 4096 && *block.add(offset) != 0 {
                        offset += 1
                    }
                    self.line(&string(core::slice::from_raw_parts(
                        block.add(start),
                        offset - start,
                    )));
                    offset += 1;
                }
                FreeEnvironmentStringsW(block);
            }
        }
    }
    fn launch(&mut self, text: &str, background: bool) {
        let units: Vec<u16> = text.encode_utf16().collect();
        let (child, pid) = match command::spawn_with_id(None, &units, 0, None) {
            Ok(child) => child,
            Err(error) => {
                self.error("Command or program could not be started", error);
                return;
            }
        };
        if background {
            return;
        }
        // GUI applications run independently. Keep servicing the console
        // window while a foreground command writes into its output queue.
        unsafe {
            let mut ids = [0; 64];
            let count = GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) as usize;
            if !ids.get(..count).is_some_and(|list| list.contains(&pid))
                && WaitForSingleObject(child.raw(), 0) != 0
            {
                return;
            }
            loop {
                match WaitForSingleObject(child.raw(), 16) {
                    0 => break,
                    258 => {
                        let mut message = Message::new();
                        for _ in 0..32 {
                            if PeekMessageW(&mut message, null_mut(), 0, 0, 1) == 0 {
                                break;
                            }
                            TranslateMessage(&message);
                            DispatchMessageW(&message);
                        }
                    }
                    _ => {
                        self.error("Unable to wait for command", GetLastError());
                        return;
                    }
                }
            }
            if GetExitCodeProcess(child.raw(), &mut self.code) == 0 {
                self.error("Unable to read command status", GetLastError());
            }
        }
    }
    fn execute(&mut self, input: &str) -> Option<u32> {
        let input = input.trim();
        if input.is_empty() {
            return None;
        }
        let units: Vec<u16> = input.encode_utf16().collect();
        let expanded = command::expand_environment(&units);
        let (name, next) = command::argument(&expanded);
        let name = string(&name).to_ascii_lowercase();
        let arg = string(&expanded[next..]);
        let mut quoted = false;
        if input.chars().any(|c| {
            if c == '"' {
                quoted = !quoted;
                false
            } else {
                !quoted && matches!(c, '|' | '>' | '<' | '&')
            }
        }) {
            self.line("Pipes, redirection and compound commands are not implemented yet.");
            self.code = 1;
            return None;
        }
        // EXIT without a number returns the last command's status.
        if name == "exit" {
            return Some(arg.trim().parse().unwrap_or(self.code));
        }
        self.code = 0;
        match name.as_str() {
            "help" | "?" => {
                self.line("DeadOS Command Prompt - available commands:");
                for line in [
                    "CD     Display or change the current directory.",
                    "CLS    Clear the console screen.",
                    "COLOR  Set console text and background colors.",
                    "DIR    List actual files and directories.",
                    "ECHO   Display a message.",
                    "EXIT   Close Command Prompt.",
                    "HELP   Display this list.",
                    "IPCONFIG Display IPv4 adapter configuration (also /ALL).",
                    "NETDIAG [index] Ethernet diagnostics, /WLAN [/RETRY] wireless startup.",
                    "        /WLAN /ALL, /TEST 1-6, /LISTEN 2.4|5, /REPORT or /RESET on a lab boot.",
                    "MD     Create a directory (also MKDIR).",
                    "SET    Display or set environment variables.",
                    "START  Launch a separate program.",
                    "TITLE  Set the window title.",
                    "TYPE   Display a text file.",
                    "VER    Display the DeadOS version.",
                ] {
                    self.line(line)
                }
            }
            "ver" => self.version(),
            "ipconfig" => self.ipconfig(&arg),
            "netdiag" => self.netdiag(&arg),
            "cls" => self.clear(),
            "echo" => {
                if arg.eq_ignore_ascii_case("off") {
                    self.echo = false
                } else if arg.eq_ignore_ascii_case("on") {
                    self.echo = true
                } else if arg.is_empty() {
                    self.line(if self.echo {
                        "ECHO is on."
                    } else {
                        "ECHO is off."
                    })
                } else {
                    self.line(&arg)
                }
            }
            "echo." => self.line(""),
            "dir" => self.dir(&arg),
            "cd" | "chdir" => self.change_dir(&arg),
            "c:" => {}
            "md" | "mkdir" => unsafe {
                let path = argument(&arg);
                if path.is_empty() {
                    self.line("The syntax of the command is incorrect.");
                    self.code = 1;
                } else if CreateDirectoryW(wide(&path).as_ptr(), null()) == 0 {
                    self.error("Unable to create directory", GetLastError());
                }
            },
            "type" => self.file_type(&arg),
            "set" => self.set(&arg),
            "color" => {
                let a = if arg.is_empty() {
                    Some(7)
                } else {
                    u16::from_str_radix(arg.trim(), 16)
                        .ok()
                        .filter(|&x| x <= 255 && x & 15 != (x >> 4) & 15)
                };
                if let Some(a) = a {
                    unsafe {
                        SetConsoleTextAttribute(self.out, a);
                    }
                } else {
                    self.line("COLOR [two hexadecimal color digits]");
                    self.code = 1;
                }
            }
            "title" => unsafe {
                SetConsoleTitleW(wide(&arg).as_ptr());
            },
            "start" => self.launch(&arg, true),
            _ => self.launch(&string(&expanded), false),
        }
        None
    }
}
#[cfg(not(feature = "status-probe"))]
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let tail = command::command_tail(command::command_line());
        let (switch, at) = command::argument(tail);
        let switch = string(&switch).to_ascii_lowercase();
        let redirected = switch == "/c" && matches!(GetFileType(GetStdHandle(-11i32 as u32)), 1 | 3);
        if !redirected {
            if GetConsoleWindow().is_null() && AllocConsole() == 0 {
                ExitProcess(1)
            }
            SetConsoleTitleW(wide("Command Prompt").as_ptr());
        }
        let input = GetStdHandle(-10i32 as u32);
        let out = GetStdHandle(-11i32 as u32);
        let mut shell = Shell {
            out,
            code: 0,
            echo: true,
        };
        if switch == "/c" || switch == "/k" {
            let code = shell.execute(&string(&tail[at..]));
            if switch == "/c" || code.is_some() {
                FreeConsole();
                ExitProcess(code.unwrap_or(shell.code));
            }
        } else {
            shell.version();
            shell.line("(C) Copyright 2026 DeadCorp. All Rights Reserved.");
            shell.line("");
            if !tail.is_empty() {
                shell.line("Only /C and /K command switches are currently supported.");
            }
        }
        loop {
            shell.write(&format!("{}>", cwd()));
            let mut line = [0u16; 1024];
            let mut read = 0;
            if ReadConsoleW(
                input,
                line.as_mut_ptr(),
                line.len() as u32,
                &mut read,
                null_mut(),
            ) == 0
            {
                break;
            }
            let text = string(&line[..read as usize]);
            if let Some(code) = shell.execute(text.trim_end_matches(['\r', '\n'])) {
                FreeConsole();
                ExitProcess(code)
            }
        }
        FreeConsole();
        ExitProcess(0)
    }
}
