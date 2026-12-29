"""Exercise the actual PuTTY clients through the DeadOS desktop and a loopback SSH peer."""
import argparse
import asyncio
from pathlib import Path
import re
import secrets
import subprocess
import sys
import tempfile

import asyncssh

from storage_image import create
from verify_xhci import ROOT, guest


class Desktop:
    def __init__(self, process, log, evidence):
        self.vm = process
        self.log = log
        self.evidence = evidence

    def serial(self):
        return self.log.read_bytes() if self.log.exists() else b""

    async def expect(self, pattern, offset=0, timeout=60):
        async with asyncio.timeout(timeout):
            while self.vm.poll() is None:
                match = re.search(pattern, self.serial()[offset:])
                if match:
                    return match
                await asyncio.sleep(.2)
        raise RuntimeError(f"VM stopped while waiting for {pattern!r}")

    async def send(self, command, delay):
        self.vm.stdin.write((command + "\n").encode())
        self.vm.stdin.flush()
        await asyncio.sleep(delay)

    async def type_text(self, text):
        keys = {" ": "spc", ".": "dot", ":": "shift-semicolon", "@": "shift-2",
                "-": "minus", "\\": "backslash", "/": "slash", "+": "shift-equal"}
        for char in text:
            key = keys.get(char, "shift-" + char.lower() if char.isupper() else char)
            await self.send(f"sendkey {key} 35", .09)

    async def enter(self, text):
        await self.type_text(text)
        await self.send("sendkey ret 50", .4)

    async def launch(self, text):
        start = len(self.serial())
        await self.enter(text)
        match = await self.expect(rb"desktop PE role=4 pid=(\d+) ", start, 15)
        return match[1]

    async def exited(self, pid, expected=0):
        match = await self.expect(rb"desktop process exited pid=" + pid + rb" status=(\d+) mappings_retired=true")
        if int(match[1]) != expected:
            raise RuntimeError(f"PID {pid!r} exited with {match[1]!r}, expected {expected}")
        await asyncio.sleep(.4)

    async def capture(self, name):
        if self.evidence:
            dest = self.evidence / (name + ".ppm")
            await self.send(f'screendump "{dest}"', .5)
            if not dest.is_file():
                raise RuntimeError("No desktop capture")


async def verify(args, work):
    tree = work / "fixture"
    remote = work / "remote"
    tree.mkdir()
    remote.mkdir()
    password = secrets.token_hex(8)
    connected = asyncio.Event()
    challenge = asyncio.Event()
    ready = asyncio.Event()
    received = []
    data = bytes(range(256)) * 64 + b"DeadOS"
    (tree / "data.bin").write_bytes(data)
    (tree / "pass.txt").write_bytes(password.encode() + b"\r\n")
    (tree / "batch.txt").write_bytes(b"get sent.bin c:\\back.bin\r\nput c:\\back.bin back.bin\r\nquit\r\n")

    class Peer(asyncssh.SSHServer):
        def connection_made(self, conn):
            connected.set()

        def password_auth_supported(self):
            return True

        def begin_auth(self, username):
            challenge.set()
            return True

        def validate_password(self, username, supplied):
            return username == "test" and supplied == password

    async def terminal(process):
        # No shell or host command execution.
        if process.command:
            received.append(process.command)
            process.stdout.write("Plink connected\r\n")
        else:
            process.stdout.write("PuTTY connected\r\n")
            ready.set()
            async for line in process.stdin:
                received.append(line.strip())
                if line.strip() == "exit":
                    break
                process.stdout.write("Received " + line.strip() + "\r\n")
        process.exit(0)

    key = asyncssh.generate_private_key("ssh-ed25519")
    wrong = asyncssh.generate_private_key("ssh-ed25519").get_fingerprint()
    iso = work / "test.iso"
    subprocess.run([sys.executable, "-B", ROOT / "scripts/image.py", ROOT,
                    "--output", iso, "--putty", args.putty, "--fixture-tree", tree], check=True)
    disk = create(work / "data.raw", files=30)
    log = (args.evidence or work) / "serial.log"
    command = guest(iso, log, args.kvm, desktop=True)
    command[command.index("-nic") + 1] = "user,model=rtl8139"
    command += ["-drive", f"file={disk},format=raw,if=ide,index=0",
                "-device", "qemu-xhci,id=hc", "-device", "usb-kbd", "-device", "usb-mouse"]
    async with asyncssh.listen("127.0.0.1", 0, server_factory=Peer, server_host_keys=[key],
                               sftp_factory=lambda chan: asyncssh.SFTPServer(chan, chroot=remote),
                               allow_scp=True, process_factory=terminal) as server:
        port = server.get_port()
        options = f"-P {port} -hostkey {key.get_fingerprint()}"
        auth = options + r" -pwfile c:\pass.txt -noagent"
        batch = auth + " -batch"
        host = "test@10.0.2.2"
        with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
            ui = Desktop(vm, log, args.evidence)
            try:
                await ui.expect(b"compositor present pid=")
                await ui.expect(b"DHCP bound")
                await ui.send("sendkey meta_l-r 55", .6)
                await ui.expect(rb"window show role=1 hwnd=\d+ mode=5")
                await asyncio.sleep(.8)
                start = len(ui.serial())
                await ui.launch("cmd.exe")
                await ui.expect(rb"window show role=4 hwnd=\d+ mode=5", start)
                # The shell still has to attach and start its line editor.
                await asyncio.sleep(2)
                pid = await ui.launch(fr"pscp -batch -P {port} -hostkey {wrong} c:\data.bin {host}:bad.bin")
                await ui.exited(pid, 1)
                if not connected.is_set() or challenge.is_set() or any(remote.iterdir()):
                    raise RuntimeError("Host key mismatch did not stop authentication")
                print("Wrong host key rejected before authentication", flush=True)

                pid = await ui.launch(fr"scp {options} c:\data.bin {host}:sent.bin")
                await asyncio.wait_for(challenge.wait(), 20)
                await asyncio.sleep(1)
                await ui.enter(password)
                await ui.exited(pid)
                await ui.capture("upload")
                for line in (fr"psftp {batch} -b c:\batch.txt {host}",
                             fr"pscp -scp {batch} {host}:back.bin c:\copy.bin",
                             fr"pscp -scp {batch} c:\copy.bin {host}:copy.bin",
                             f"plink -ssh {batch} {host} check"):
                    await ui.exited(await ui.launch(line))
                    print(line.split()[0], "exited successfully", flush=True)
                for name in ("sent.bin", "back.bin", "copy.bin"):
                    if (remote / name).read_bytes() != data:
                        raise RuntimeError(f"{name} contents differ")
                print(f"SFTP and SCP round trips matched all {len(data)} bytes", flush=True)

                pid = await ui.launch(f"putty -ssh {auth} {host}")
                await asyncio.wait_for(ready.wait(), 30)
                await asyncio.sleep(1)
                await ui.enter("abc")
                await asyncio.sleep(.8)
                await ui.capture("terminal")
                await ui.enter("exit")
                await ui.exited(pid)
                if received != ["check", "abc", "exit"]:
                    raise RuntimeError(f"Unexpected shell input {received!r}")
                print("Plink command and interactive PuTTY input received")
                await ui.send("sendkey meta_l-r 55", 1.5)
                await ui.send("sendkey ctrl-a 60", .2)
                pid = await ui.launch("putty.exe")
                await asyncio.sleep(5)
                # The 1024x768 guest starts the pointer at screen center.
                # Click the host edit box before typing, as in the desktop.
                await ui.send("mouse_move 0 -52", .3)
                await ui.send("mouse_button 1", .2)
                await ui.send("mouse_button 0", .4)
                await ui.type_text("10.0.2.2")
                await asyncio.sleep(.8)
                await ui.capture("configuration")
                await ui.send("sendkey esc 55", .5)
                await ui.exited(pid)
                print("Closed PuTTY configuration with Escape")
            except Exception:
                await ui.capture("failure")
                raise
            finally:
                vm.terminate()
                try:
                    vm.wait(10)
                except subprocess.TimeoutExpired:
                    vm.kill()
                    vm.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("putty", type=Path)
    parser.add_argument("--kvm", action="store_true")
    parser.add_argument("--evidence", type=Path, help="New folder for serial log and screenshots")
    args = parser.parse_args()
    if args.evidence:
        args.evidence = args.evidence.resolve()
        args.evidence.mkdir(parents=True)
    with tempfile.TemporaryDirectory() as directory:
        asyncio.run(verify(args, Path(directory)))
