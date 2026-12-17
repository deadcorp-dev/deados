"""Control a paired DeadOS development session from the Windows checkout.

Run pair once with --bind and --media, then serve in a separate terminal.
Use status, check-boot, put, push, sync, pull, build, test, deploy, scan, find, station, link, auth, assoc, eapol, wpa2, connect, wifi-status, wifi-dhcp, disconnect, diag, logs, screenshot or stop.
"""
import argparse
import getpass
import hashlib
import io
import ipaddress
import json
from pathlib import Path
import re
import secrets
import select
import socket
import ssl
import statistics
import struct
import sys
import time

from dev_bridge import context, ROOT
from lab_gpu import (BENCH_EXE, BENCH_GUEST, PROFILES, TurnError, api_report, build_compare,
                     compare_report, compute_report, load_tile, plan_tile, plan_turn, render_tile,
                     render_turn, shader_report, texture_report)
from lab_link import GuestError, Link, exact, png, relative, LIMIT
from lab_media import private_file, seed_record
from lab_workspace import Workspace, encoded, sha, verify_receipt

DEFAULT = ROOT / "target/deadctl.bin"
LOCAL = ("127.0.0.1", 19472)


def pair(bind, port, media, config):
    address = ipaddress.IPv4Address(bind)
    if not any(address in ipaddress.ip_network(net) for net in
               ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")) or not 1024 <= port <= 65535:
        raise ValueError("Select the Windows host's private LAN IPv4 address and an unused port")
    if not media.is_dir() or not config.parent.is_dir() or config.resolve().is_relative_to(media.resolve()):
        raise ValueError("Select existing, separate guest media and host config directories")
    targets = [media / "LAB.SEED", media / "LAB.PSK", config]
    if any(p.exists() or p.is_symlink() for p in targets):
        raise FileExistsError("Pairing requires new files. Preserve existing media")
    raw = struct.pack(">H", port) + address.packed + secrets.token_bytes(32)
    private_file(targets[0], seed_record())
    private_file(targets[1], raw)
    private_file(config, raw + secrets.token_bytes(32))
    print("Paired media prepared. Keep both files private. Start deadctl serve.")


def safe_output(data):
    # Log bytes stay intact in receipts. Do not send control sequences to a terminal.
    return "".join(c if c.isprintable() or c in "\n\t" else "?" for c in
                   data.decode("utf8", "replace").replace("\r\n", "\n")).encode("utf8")


def render_scenes(link, cancel):
    """Request one fixed scene per call. Save only measured, verified RGB."""
    names = ("near-first", "far-first", "depth-disabled")
    frames = {}
    samples = []
    frequency = None
    for cycle in range(4):
        for scene, name in enumerate(names):
            if cancel():
                raise ValueError("Render test cancelled")
            raw = link.request(b"R", bytes([scene]))
            if len(raw) != 24 + 32 * 32 * 3:
                raise ValueError("Incomplete render frame")
            hz, ticks, sequence, actual = struct.unpack_from("<QQII", raw)
            # A local triangle window shares the engine's 28-bit draw counter.
            if (not hz or not ticks or not 0 < sequence < (1 << 28) or actual != scene
                    or frequency not in (None, hz)
                    or samples and sequence <= samples[-1]["sequence"]):
                raise ValueError("Inconsistent render sequence or clock")
            frequency = hz
            rgb = raw[24:]
            if cycle:
                if frames[name] != rgb:
                    raise ValueError("Repeated scene changed")
            else:
                # Check the three fixed scenes independently of the guest.
                for i in range(1024):
                    x, y = 2 * (i % 32) + 1, 2 * (i // 32) + 1
                    red = x > 4 and y > 6 and (x-4)*20 + (y-6)*24 < 960
                    green = x > 16 and y > 18 and (x-16)*16 + (y-18)*20 < 640
                    expected = (b"\xff\0\0" if red and (scene != 2 or not green)
                                else b"\0\xff\0" if green else b"\x11\x22\x33")
                    if rgb[i*3:i*3+3] != expected:
                        raise ValueError(f"{name} mismatch at pixel {i}")
                frames[name] = rgb
            samples.append({"scene": name, "sequence": sequence, "ticks": ticks,
                            "sha256": hashlib.sha256(rgb).hexdigest()})
    median = statistics.median(s["ticks"] for s in samples[3:]) * 1000 / frequency
    return {"frequency": frequency, "samples": samples, "median_ms": median}, frames


def compare_display_copies(link, cancel):
    """Keep host and network time outside both measurements."""
    record = {"workloads": []}
    profile = None
    for mode, name in ((0, "desktop"), (2, "window")):
        geometry = None
        samples = []
        for i in range(10):
            if cancel():
                raise ValueError("Display comparison cancelled")
            # Warm each order once before keeping four pairs per order.
            raw = link.request(b"B", bytes([mode | (i & 1)]))
            if len(raw) != 48:
                raise ValueError("Incomplete display copy sample")
            hz, cpu, accelerated, w, h, cw, ch, rows, batches = struct.unpack("<QQQ6I", raw)
            if not (hz and cpu and accelerated and 640 <= w <= 1366 and 400 <= h <= 768
                    and (cw, ch) == ((640, 400) if mode else (w, h))
                    and 0 < rows <= ch and 0 < batches <= 16):
                raise ValueError("Invalid display copy sample")
            if profile is not None and profile != (hz, w, h):
                raise ValueError("Display mode or clock changed during comparison")
            profile = (hz, w, h)
            if geometry is not None and geometry != (cw, ch, rows, batches):
                raise ValueError("GPU coverage changed during comparison")
            geometry = (cw, ch, rows, batches)
            if i >= 2:
                samples.append({"gpu_first": bool(i & 1), "cpu_ticks": cpu, "accelerated_ticks": accelerated})
        record["workloads"].append({
            "name": name, "width": cw, "height": ch, "gpu_rows": rows,
            "submissions": batches, "samples": samples,
            "cpu_median_ms": statistics.median(s["cpu_ticks"] for s in samples) * 1000 / hz,
            "accelerated_median_ms": statistics.median(s["accelerated_ticks"] for s in samples) * 1000 / hz,
        })
    record.update(frequency=hz, width=w, height=h)
    return record


def boot_kernel(log):
    # The source snapshot in the workspace manifest survives kernel changes.
    # Only use the initial boot record, never a later application's debug text.
    with log.open("rb") as stream:
        for line in stream.read(4096).splitlines(keepends=True):
            if line.startswith(b"deados: boot regions="):
                args = line.partition(b" command=")[2].split()
                ids = [arg[11:] for arg in args if arg.startswith(b"lab-kernel=")]
                if (line.endswith(b"\n") and b"dev-lab" in args and len(ids) == 1
                        and re.fullmatch(rb"[0-9a-f]{16}", ids[0])):
                    return ids[0].decode("ascii")
                return None
    return None


def gen6_retired(log):
    with log.open("rb") as stream:
        return any(line.startswith(b"deados: Gen6 BLT retired ") for line in stream)


def check_boot(log, expected):
    actual = boot_kernel(log)
    if not actual:
        print(f"Kernel ID unavailable in the boot log. Expected {expected}.")
    elif actual != expected:
        print(f"Booted kernel {actual} differs from expected {expected}.")
    else:
        print(f"Booted kernel matches {expected}.")
    if gen6_retired(log):
        print("Gen6 acceleration retired on this boot. Skip GPU tests.")
        return 1
    return int(actual != expected)


class Session:
    def __init__(self, link, root=ROOT):
        self.link = link
        self.workspace = Workspace(link)
        self.root = root
        self.cursor = 0
        self.directory = root / "target/lab" / (time.strftime("%Y%m%d-%H%M%S") + "-" + secrets.token_hex(4))
        self.directory.mkdir(parents=True)
        self.done = False
        self.sequence = 0
        self.kernel = self.directory / "kernel.log"
        self.kernel.touch(exist_ok=False)
        self.last = 0
        link.tick = self.collect

    def collect(self, force=False):
        now = time.monotonic()
        if not force and now - self.last < .4:
            return
        self.last = now
        with self.kernel.open("ab") as file:
            for start, data in self.link.logs(self.cursor):
                if start != self.cursor:
                    file.write(f"\n[log gap {self.cursor} to {start}]\n".encode())
                file.write(data)
                self.cursor = start + len(data)

    def execute(self, args, emit, cancel):
        self.sequence += 1
        stem = self.directory / f"{self.sequence:04d}"

        def say(text):
            emit((text + "\n").encode("utf8"))

        def save(data, suffix):
            dest = stem.with_suffix(suffix)
            private_file(dest, data)
            say(f"Saved {dest}")

        cmd, *rest = args
        if cmd == "status" and not rest:
            say(self.link.request(b"V").decode("ascii"))
            say("Desktop capture " + ("enabled" if self.link.screen_enabled else "disabled"))
            say(f"Session output {self.directory}")
            self.collect(True)
            say("Booted kernel " + (boot_kernel(self.kernel) or "unknown"))
            manifest = self.workspace.manifest()
            if "snapshot" in manifest:
                say(("Incomplete " if manifest.get("pending") else "Current ") + manifest["snapshot"])
        elif args == ["diag", "gpu-compare"]:
            if not self.link.screen_enabled:
                say("Offscreen rendering requires dc.exe serve-screen.")
                return 1
            self.collect(True)
            if gen6_retired(self.kernel):
                say("Gen6 acceleration retired on this boot. No work submitted.")
                return 1
            path = self.root / BENCH_EXE
            if not path.is_file() or path.is_symlink() or not 0 < path.stat().st_size <= LIMIT:
                raise ValueError("Build the Gen6 comparison executable first")
            binary = path.read_bytes()
            digest = hashlib.sha256(binary).digest()
            if self.link.digest(BENCH_GUEST) != digest:
                self.link.put(BENCH_GUEST, binary)
                if self.link.digest(BENCH_GUEST) != digest:
                    raise ValueError("Gen6 benchmark readback failed")
            if cancel():
                return 1
            output = bytearray()

            def collect(chunk):
                if len(output) <= 1024:
                    output.extend(chunk[:1025 - len(output)])

            try:
                code = self.link.job("gpu-compare", collect, lambda: len(output) > 1024 or cancel())
            except GuestError as e:
                if e.code != 87:
                    raise
                say("This agent lacks gpu-compare. Start the updated dc.exe serve-screen.")
                return 1
            self.collect(True)
            receipt = {"job": "diag gpu-compare", "exit": code, "kernel": boot_kernel(self.kernel),
                       "exe_sha256": digest.hex()}
            if code or gen6_retired(self.kernel):
                emit(safe_output(output))
                save(encoded(receipt), ".failed.json")
                say(f"Gen6 comparison failed (exit {code}). Check the kernel log.")
                return 1
            report = compare_report(output)
            save(encoded({**receipt, **report}), ".json")
            say("Both modes matched SoftGL at 128 poses. Median microseconds over 120 poses")
            for mode, times in report["median_us"].items():
                say(f"{mode}  GPU {times['gpu']}  driver {times['driver']}  SoftGL {times['softgl']}")
        elif args in (["test", "gen6-turn"], ["diag", "gpu-turn"]):
            if cmd == "diag":
                if not self.link.screen_enabled:
                    say("Offscreen rendering requires dc.exe serve-screen.")
                    return 1
                self.collect(True)
                if gen6_retired(self.kernel):
                    say("Gen6 acceleration retired on this boot. No tile submitted.")
                    return 1
            plans, info, manifest = plan_turn(self.workspace, self.root / "target/devlink/turn.bin", cancel)
            say(f"Gen6 DLL unloaded. Verified 128 poses, 512 tiles against SoftGL. "
                f"Kept {info['kept']} of 10240 faces.")
            if cmd == "test":
                save(encoded({"job": "test gen6-turn", "exit": 0, "manifest": manifest,
                              "plan": info}), ".json")
                return 0
            try:
                report, sheet = render_turn(self.link, plans, cancel, self.collect)
            except TurnError as error:
                say(str(error))
                save(encoded(error.data), ".tile.json")
                self.collect(True)
                save(encoded({"error": str(error), "pose": error.pose, "tile": error.data["tile"],
                              "kernel": boot_kernel(self.kernel), "plan": info}), ".failed.json")
                return 1
            report.update(kernel=boot_kernel(self.kernel), plan=info)
            save(encoded(report), ".json")
            save(png(1024, 512, sheet), ".png")
            say(f"All 512 GPU readbacks matched SoftGL. Median driver time per tile "
                f"{report['median_tile_ms']:.3f} ms including staging and readback.")
        elif (1 <= len(rest) <= 2 and
              ((cmd == "diag" and rest[0] in ("gpu-tile", "gpu-compact"))
               or (cmd == "test" and rest[0] == "gen6"))):
            if cmd == "diag" and not self.link.screen_enabled:
                say("Offscreen rendering requires dc.exe serve-screen.")
                return 1
            path = self.root / (rest[1] if len(rest) == 2 else "scripts/fixtures/lab/overlap.json")
            data = load_tile(path)
            self.collect(True)
            if cmd == "diag" and gen6_retired(self.kernel):
                say("Gen6 acceleration retired on this boot. No tile submitted.")
                return 1
            info = None
            if rest[0] != "gpu-tile":
                data, info, manifest = plan_tile(self.workspace, data, cancel)
                say(f"Gen6 DLL unloaded. Verified {len(data['faces'])} of "
                    f"{len(info['input']['faces'])} faces retained, mask {info['mask']:05x}.")
                if cmd == "test":
                    save(encoded({"job": "test gen6", "exit": 0, "manifest": manifest,
                                  "plan": info}), ".json")
                    return 0
            if cancel():
                raise ValueError("Tile test cancelled")
            try:
                report, rgb = render_tile(self.link, data)
            except GuestError as e:
                if e.code not in (50, 87):
                    raise
                self.collect(True)
                say("Tile unavailable or rejected. Check the Gen6 RCS log and agent version.")
                return 1
            report["kernel"] = boot_kernel(self.kernel)
            if info is not None:
                report["plan"] = info
            save(png(32, 32, rgb), ".png")
            save(encoded(report), ".json")
            say(f"Verified 1024 pixels on tile {report['tile']} at sequence {report['sequence']}.")
        elif cmd == "diag" and rest == ["gpu3d"]:
            if not self.link.screen_enabled:
                say("Offscreen rendering requires dc.exe serve-screen.")
                return 1
            try:
                report, frames = render_scenes(self.link, cancel)
            except GuestError as e:
                if e.code not in (50, 87):
                    raise
                say("Offscreen rendering unavailable. Check the Gen6 RCS log and runtime image.")
                return 1
            for name, rgb in frames.items():
                save(png(32, 32, rgb), f".{name}.png")
            save(encoded(report), ".json")
            say(f"12 verified 32x32 renders. Median driver time over 9 after warm-up "
                f"{report['median_ms']:.3f} ms including staging and readback.")
        elif cmd == "diag" and rest == ["gpu"]:
            if not self.link.screen_enabled:
                say("Display comparison requires dc.exe serve-screen.")
                return 1
            try:
                report = compare_display_copies(self.link, cancel)
            except GuestError as e:
                if e.code not in (50, 87):
                    raise
                say("Display comparison unavailable. Check the Gen6 BLT log, unscaled mode and lab image.")
                return 1
            save(encoded(report), ".json")
            say(f"Scanout copy medians over 8 pairs at {report['width']}x{report['height']}")
            for entry in report["workloads"]:
                path = "GPU" if entry["gpu_rows"] == entry["height"] else "GPU + CPU"
                say(f"{entry['name']} {entry['width']}x{entry['height']}  "
                    f"CPU {entry['cpu_median_ms']:.3f} ms  {path} {entry['accelerated_median_ms']:.3f} ms  "
                    f"{entry['gpu_rows']} GPU rows in {entry['submissions']} submissions")
        elif cmd == "wifi-dhcp" and rest == ["iwl6300"]:
            try:
                reply = self.link.request(b"N")
            except GuestError as e:
                if e.code not in (50, 1167):
                    raise
                say("Intel 6300 lab unavailable" if e.code == 50 else "Connect to Wi-Fi first.")
                return 1
            bound, message = dhcp_result(reply)
            say(message)
            return 0 if bound else 2
        elif cmd in ("wifi-status", "disconnect") and rest == ["iwl6300"]:
            try:
                reply = self.link.request(b"I" if cmd == "wifi-status" else b"U")
            except GuestError as e:
                if e.code != 50:
                    raise
                say("Intel 6300 lab unavailable")
                return 1
            state, message = link_result(reply)
            say(message)
            return 0 if state == 0 or (state == 1 and cmd == "wifi-status") else 2
        elif cmd in ("wpa2", "connect") and len(rest) == 3 and rest[0] == "iwl6300":
            # Never pass this operation through the command/job log path.
            name = ssid_bytes(rest[1])
            if len(rest[2]) != 64 or any(c not in "0123456789abcdef" for c in rest[2]):
                raise ValueError("Invalid WPA2 input")
            pmk = bytes.fromhex(rest[2])
            if pmk == bytes(32):
                raise ValueError("Missing WPA2 input")
            try:
                reply = self.link.request(b"A" if cmd == "connect" else b"W", pmk + name)
            except GuestError as e:
                if e.code != 50:
                    raise
                say("Intel 6300 lab unavailable")
                return 1
            ok, message = handshake_result(reply, retain=cmd == "connect")
            say(message)
            return 0 if ok else 2
        elif cmd == "stop" and not rest:
            self.link.request(b"Q")
            self.done = True
            say("Guest stopped")
        elif cmd in ("push", "sync", "deploy") and rest:
            if cmd == "deploy" and rest not in (["iwl6300"], ["gen6"]):
                raise ValueError("Use deploy gen6, deploy iwl6300 or sync <paths> and build <source.rs>")
            mirror = cmd == "sync" or (cmd == "deploy" and rest == ["iwl6300"])
            result = self.workspace.deploy(self.root, rest, mirror)
            save(encoded(result), ".json")
            m = result["manifest"]
            say(f"Revision {m['revision']}\nSnapshot {m['snapshot']}")
            say(f"Sent {len(result['sent'])}, unchanged {result['skipped']}, removed {len(result['removed'])}")
            if cmd == "deploy":
                code = (self.execute(["build", rest[0]], emit, cancel)
                        or self.execute(["test", rest[0]], emit, cancel))
                self.collect(True)
                say(f"Kernel log {self.kernel}")
                return code
        elif cmd == "put" and len(rest) in (1, 2):
            path = self.root / rest[0]
            if path.is_symlink() or not path.is_file() or path.stat().st_size > LIMIT:
                raise ValueError("Select an ordinary file up to 32 MiB")
            name = "exchange/" + (rest[1].replace("\\", "/") if len(rest) == 2 else path.name)
            data = path.read_bytes()
            self.link.put(name, data)
            say(f"Sent {name} ({len(data)} bytes, SHA-256 {sha(data)})")
        elif cmd == "pull" and len(rest) in (1, 2):
            name = rest[0].replace("\\", "/")
            if name.lower().startswith("d:/dlab/"):
                name = name[8:]
            dest = self.root / (rest[1] if len(rest) == 2 else self.directory / name.split("/")[-1])
            if not dest.resolve().is_relative_to((self.root / "target").resolve()):
                raise ValueError("Use a new local file under target/")
            dest.parent.mkdir(parents=True, exist_ok=True)
            data = self.link.get(name)
            private_file(dest, data)
            say(f"Saved {dest} ({len(data)} bytes, SHA-256 {sha(data)})")
        elif cmd in ("find", "station", "link", "auth", "assoc", "eapol") and len(rest) == 2 and rest[0] == "iwl6300":
            # Never include the requested name in the job receipts.
            name = ssid_bytes(rest[1])
            return self.link.job(f"wlan-{cmd} " + name.hex(), lambda b: emit(safe_output(b)), cancel)
        elif cmd in ("build", "test", "scan", "diag") and len(rest) == 1:
            target = rest[0].replace("\\", "/")
            if cmd == "diag" and target in (
                "net", "wlan", "wlan-handshake", "wlan-report", "wlan-setup", "wlan-listen-2g", "wlan-listen-5g", "rustc"
            ):
                job = target
            elif (cmd == "build" and (target == "gen6" or target.endswith(".rs"))) or (cmd in ("build", "test", "scan") and target == "iwl6300"):
                relative("src/" + target)
                job = f"{cmd} {target}"
            else:
                raise ValueError("Use build <path.rs|iwl6300|gen6>, test gen6 [file.json], test gen6-turn, test iwl6300, scan iwl6300 or diag "
                                 "gpu|gpu3d|gpu-tile [file.json]|gpu-compact [file.json]|gpu-turn|gpu-compare|net|wlan|wlan-handshake|wlan-report|wlan-setup|wlan-listen-2g|wlan-listen-5g|wlan-scan|rustc")
            start = time.monotonic()
            with stem.with_suffix(".log").open("xb") as file:
                def output(chunk):
                    file.write(chunk)
                    file.flush()
                    emit(safe_output(chunk))
                code, manifest = self.workspace.job(job, output, cancel)
            duration = round(time.monotonic() - start, 3)
            save(encoded({"job": job, "exit": code, "seconds": duration, "manifest": manifest}), ".json")
            say(f"{job} exited {code} after {duration}s")
            return code
        elif cmd == "logs" and not rest:
            self.collect(True)
            with self.kernel.open("rb") as file:
                while data := file.read(32768):
                    emit(safe_output(data))
                    if cancel():
                        break
        elif cmd == "logfile" and not rest:
            self.collect(True)
            emit(str(self.kernel).encode())
        elif cmd == "screenshot" and not rest:
            save(png(*self.link.screenshot()), ".png")
        else:
            raise ValueError("Unknown command or arguments. See deadctl --help")
        return 0


# The local command port uses a separate host-only PSK. It never accepts a
# guest connection or forwards guest input to the Windows command processor.
def handle_local(session, peer):
    peer.settimeout(10)
    size, = struct.unpack(">H", exact(peer, 2))
    args = json.loads(exact(peer, size))
    if not isinstance(args, list) or not args or not all(isinstance(s, str) for s in args):
        raise ValueError("Invalid local arguments")
    cancelled = False

    def emit(chunk):
        nonlocal cancelled
        if not cancelled and chunk:
            try:
                peer.sendall(struct.pack(">I", len(chunk)) + chunk)
            except OSError:
                cancelled = True

    def cancel():
        nonlocal cancelled
        if not cancelled and (peer.pending() or select.select([peer], [], [], 0)[0]):
            try:
                peer.recv(1)
            except OSError:
                pass
            cancelled = True
        return cancelled

    try:
        code = session.execute(args, emit, cancel)
    except (GuestError, ValueError, FileExistsError, FileNotFoundError, PermissionError) as e:
        emit(f"{e}\n".encode())
        code = 1
    try:
        peer.sendall(struct.pack(">II", 0, code))
    except OSError:
        # A closed command terminal must not take down the guest session.
        pass


def control(session, key, local=LOCAL):
    ctx = context(key)
    with socket.create_server(local) as server:
        server.settimeout(.5)
        print("DeadOS connected. Run deadctl status in a second terminal.", flush=True)
        while not session.done:
            try:
                conn, _ = server.accept()
            except TimeoutError:
                session.collect()
                continue
            with conn:
                conn.settimeout(5)
                try:
                    peer = ctx.wrap_socket(conn, server_side=True)
                except OSError:
                    continue
                with peer:
                    handle_local(session, peer)


def serve(config, keep_listening=False):
    port = int.from_bytes(config[:2], "big")
    host = socket.inet_ntoa(config[2:6])
    ctx = context(config[6:38])
    with socket.create_server((host, port)) as server:
        print(f"Waiting on {host}:{port}. Start dc serve on DeadOS.", flush=True)
        while True:
            conn, _ = server.accept()
            with conn:
                conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
                conn.settimeout(15)
                try:
                    tls = ctx.wrap_socket(conn, server_side=True, suppress_ragged_eofs=False)
                except OSError:
                    continue
                session = None
                try:
                    with tls:
                        tls.settimeout(90)
                        session = Session(Link(tls))
                        try:
                            control(session, config[38:])
                        finally:
                            session.kernel.with_suffix(".closed").touch()
                        tls.unwrap().close()
                        return
                except (ConnectionError, TimeoutError, ssl.SSLError) as error:
                    if not keep_listening or (session and session.done):
                        raise
                    print(f"Guest disconnected ({error}). Waiting for a fresh session.", flush=True)


def ssid_bytes(name):
    raw = name.encode("utf8")
    if not 1 <= len(raw) <= 32 or not any(raw):
        raise ValueError("Expected a visible network name of 1 to 32 UTF-8 bytes")
    return raw


def dhcp_result(reply):
    if len(reply) != 44:
        raise ValueError("Invalid wireless DHCP report")
    phase, gateway, offers, acks, sent, failed, ip, mask, router, dns, lease = struct.unpack(
        "<6I4s4s4s4sI", reply)
    phases = ("", "discovering", "requesting", "checking address", "bound", "conflict hold")
    states = ("none", "resolving", "waiting", "reachable", "timeout")
    if (not 1 <= phase < len(phases) or gateway >= len(states)
            or (phase != 4 and (gateway or any(reply[24:])))
            or (phase == 4 and (not offers or not acks or not lease or not any(ip) or not any(mask)))):
        raise ValueError("Inconsistent wireless DHCP report")
    msg = (f"Wireless DHCP {phases[phase]}. Offers {offers}, ACKs {acks}. "
           f"Data TX acknowledged {sent}, failed {failed}.")
    if phase == 4:
        msg += (f" Address {socket.inet_ntoa(ip)}, mask {socket.inet_ntoa(mask)}, "
                f"gateway {socket.inet_ntoa(router)} ({states[gateway]}), "
                f"DNS {socket.inet_ntoa(dns)}, lease {lease}s. Ethernet routes unchanged.")
    return phase == 4, msg


def link_result(reply):
    if len(reply) != 20:
        raise ValueError("Invalid wireless status")
    state, aid, channel, reserved, beacons, accepted, dropped = struct.unpack("<IHBBIII", reply)
    names = ("Idle", "Associated", "Link lost", "Radio switched off", "Device error", "Shutdown failed")
    if state >= len(names) or reserved or (state == 1 and not (1 <= aid <= 2007 and 1 <= channel <= 11)):
        raise ValueError("Invalid wireless status")
    if state == 0:
        return state, "Wireless link idle."
    return state, (f"{names[state]} (channel {channel}, AID {aid}). Beacons {beacons}, "
                   f"CCMP accepted {accepted}, rejected {dropped}.")


def handshake_result(reply, retain=False):
    if len(reply) != 4:
        raise ValueError("Invalid WPA2 result")
    flags = int.from_bytes(reply, "little")
    state, value = (flags >> 11) & 31, flags >> 16
    if state == (18 if retain else 17):
        # Exact PSK/CCMP, both station ACKs, no ambiguity or required PMF.
        if (flags & 0x7ff) not in (0x63c, 0x6bc) or not 1 <= value <= 2007:
            raise ValueError("Inconsistent WPA2 completion")
        if retain:
            return True, f"WPA2 associated (AID {value}). Receiver active. No wireless IP."
        return True, f"WPA2 four-way exchange completed (AID {value}). Radio stopped."
    reason = {
        1: "No eligible, unique PSK/CCMP network or transmission restricted",
        2: "No matching fresh beacon with timing",
        3: "Authentication TX completion missing",
        4: f"Authentication TX failed ({value:#x})",
        5: "No authentication response",
        6: f"Authentication status {value}",
        7: "Association TX completion missing",
        8: f"Association TX failed ({value:#x})",
        9: "No association response",
        10: f"Association refused ({value})",
        13: "No matching first WPA2 message",
        14: "Second message acknowledged, no verified third message",
        15: f"WPA2 TX completion missing for slot {value}",
        16: f"WPA2 TX failed ({value:#x})",
    }.get(state)
    if reason is None:
        raise ValueError("Unexpected WPA2 state")
    return False, reason


def wpa2_request(name, password, retain=False):
    raw = ssid_bytes(name)
    if not 8 <= len(password) <= 63 or any(not 32 <= ord(c) <= 126 for c in password):
        raise ValueError("Use an 8 to 63 character printable ASCII passphrase")
    pmk = hashlib.pbkdf2_hmac("sha1", password.encode("ascii"), raw, 4096, 32)
    return ["connect" if retain else "wpa2", "iwl6300", name, pmk.hex()]


def legacy_find(raw, data):
    # Match the worker's byte escaping. Spaces and case are significant.
    escaped = b"".join(bytes([b]) if 32 <= b < 127 and b != 92 else
                       f"\\x{b:02X}".encode() for b in raw)
    lines = data.splitlines()
    if b"Discovery complete. Driver unloaded." not in lines:
        return 1, b"Incomplete discovery output.\n"
    for prefix in (b"2.4 GHz  ", b"5 GHz    ", b"Dual     "):
        if prefix + escaped in lines:
            return 0, b"Exact name observed: " + prefix.rstrip() + b". This receiver reports names only.\n"
    if b"Additional names omitted by the radio inventory." in lines:
        return 2, b"Inconclusive: the running receiver omitted additional names.\n"
    return 3, b"Exact name not observed during this survey.\n"


def client(key, args, local=LOCAL, output=None):
    if args and args[0] in ("find", "station", "link", "auth", "assoc", "eapol"):
        if len(args) != 3 or args[1] != "iwl6300":
            raise ValueError(f"Use {args[0]} iwl6300 <SSID>")
        raw = ssid_bytes(args[2])
        result = io.BytesIO()
        code = request_local(key, args, local, result)
        data = result.getvalue()
        # A listener already running before 'find' was added can still
        # run the tested worker. Never retry a failed radio operation.
        if code == 1 and data == b"Unknown command or arguments. See deadctl --help\n":
            if args[0] != "find":
                data = b"This test needs an updated listener, guest agent and Intel lab kernel.\n"
            else:
                survey = io.BytesIO()
                code = request_local(key, ["scan", "iwl6300"], local, survey)
                data = survey.getvalue()
                if code == 0:
                    code, data = legacy_find(raw, data)
        (sys.stdout.buffer if output is None else output).write(data)
        return code
    # The card keeps one discovery result. Save each band's inventory
    # before the next tune. Never issue another radio job after a failure.
    if args == ["diag", "wlan-scan"]:
        for job in ("wlan-listen-5g", "wlan", "wlan-listen-2g", "wlan"):
            code = client(key, ["diag", job], local, output)
            if code:
                return code
        return 0
    return request_local(key, args, local, output)


def request_local(key, args, local, output):
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    ctx.minimum_version = ctx.maximum_version = ssl.TLSVersion.TLSv1_3
    ctx.check_hostname = False
    ctx.verify_mode = ssl.CERT_NONE  # TLS external PSK, no certificate identities
    ctx.set_psk_client_callback(lambda hint: ("deados", key))
    data = encoded(args)
    if len(data) > 65535:
        raise ValueError("Too many arguments")
    if output is None:
        output = sys.stdout.buffer
    with socket.create_connection(local, timeout=5) as conn, ctx.wrap_socket(conn) as peer:
        if peer.getpeercert(binary_form=True):
            raise ConnectionError("The controller did not select the local PSK")
        peer.settimeout(600)
        peer.sendall(struct.pack(">H", len(data)) + data)
        while True:
            # A short readiness wait lets Windows deliver Ctrl+C even when
            # the compiler has not written to its output pipe yet.
            try:
                if not peer.pending() and not select.select([peer], [], [], .1)[0]:
                    continue
            except KeyboardInterrupt:
                peer.sendall(b"C")
                continue
            length, = struct.unpack(">I", exact(peer, 4))
            if not length:
                return int.from_bytes(exact(peer, 4), "big")
            output.write(exact(peer, length))
            output.flush()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, default=DEFAULT)
    parser.add_argument("command", choices=["pair", "serve", "status", "check-boot", "put", "push", "sync", "pull",
                                           "build", "test", "deploy", "scan", "find", "station", "link", "auth", "assoc", "eapol", "wpa2", "connect", "wifi-status", "wifi-dhcp", "disconnect", "diag", "logs", "screenshot", "stop", "verify"])
    parser.add_argument("--bind")
    parser.add_argument("--media", type=Path)
    parser.add_argument("--port", type=int, default=19471)
    parser.add_argument("--follow", action="store_true")
    parser.add_argument("--keep-listening", action="store_true",
                        help="With serve, accept a new session after a lost connection until stop")
    parser.add_argument("items", nargs="*")
    args = parser.parse_args()
    if args.keep_listening and args.command != "serve":
        parser.error("--keep-listening requires serve")
    if args.command == "verify":
        if len(args.items) != 1:
            parser.error("Use verify <job receipt.json>")
        job, manifest = verify_receipt(ROOT, Path(args.items[0]))
        print(f"{job} matched {len(manifest['files'])} source files")
        print("Tested revision", manifest["revision"])
        print("Snapshot", manifest["snapshot"])
        return 0
    cfg = args.config.resolve()
    if not cfg.is_relative_to((ROOT / "target").resolve()) or args.config.is_symlink():
        parser.error("Choose a private config under target/")
    if args.command == "pair":
        if not args.bind or not args.media:
            parser.error("pair requires --bind <host IPv4> --media <guest FAT32 root>")
        pair(args.bind, args.port, args.media, cfg)
        return 0
    data = cfg.read_bytes()
    if len(data) != 70 or bytes(32) in (data[6:38], data[38:]) or data[6:38] == data[38:]:
        parser.error("Expected a deadctl pairing file")
    if args.command == "serve":
        serve(data, args.keep_listening)
        return 0
    profile = None
    if (args.command == "diag" and len(args.items) == 2 and args.items[0] == "gpu-compare"
            and args.items[1] in PROFILES):
        profile = args.items[1]
    if args.follow or args.command == "check-boot" or profile:
        if args.follow and (args.command != "logs" or args.items):
            parser.error("Use logs --follow")
        if args.command == "check-boot":
            if not args.items:
                kernel = ROOT / "target/x86_64-unknown-none/release/deados-kernel"
                expected = hashlib.sha256(kernel.read_bytes()).hexdigest()[:16]
            elif len(args.items) == 1 and re.fullmatch("[0-9a-f]{16}", args.items[0]):
                expected = args.items[0]
            else:
                parser.error("Use check-boot [16 lowercase hex digits from the image build]")
        name = io.BytesIO()
        if client(data[38:], ["logfile"], output=name):
            raise ValueError("No active log")
        path = Path(name.getvalue().decode())
        if not path.resolve().is_relative_to((ROOT / "target/lab").resolve()):
            raise ValueError("Unexpected log location")
        if args.command == "check-boot":
            return check_boot(path, expected)
        if profile:
            # The existing fixed benchmark job accepts the same executable
            # path and arguments. Only the local build adds the extra checks.
            if profile == "standard":
                kernel = ROOT / "target/x86_64-unknown-none/release/deados-kernel"
                if check_boot(path, hashlib.sha256(kernel.read_bytes()).hexdigest()[:16]):
                    return 1
            build_compare(ROOT, profile)
            with path.open("rb") as log:
                log.seek(0, 2)
                code = client(data[38:], ["diag", "gpu-compare"])
                events = log.read()
            if code:
                for line in events.splitlines():
                    if any(tag in line for tag in (b"gen6-shaders ", b"gen6-compute ", b"gen6-api ", b"gen6-texture ")):
                        print(line.decode(errors="replace"))
                return code
            if profile == "textures":
                last = texture_report(events)
                print("Installed OpenGL matched 8192 nearest and bilinear pixels across 4 GPU readbacks.")
                print(f"Thirteen linked shaders matched across 406 GPU readbacks ending at {last}.")
                return 0
            if profile in ("apis", "standard"):
                for name, count in api_report(events, paired=profile == "standard").items():
                    print(f"{name} matched both views with {count} GPU readbacks.")
                return 0
            if profile == "compute":
                installed, linked = compute_report(events)
                print(f"DirectCompute 4.0 and 4.1 matched across {installed} GPU requests via D3D11.")
                print(f"Source modifiers, independent inputs and thread-group dispatches matched across {linked} GPU requests via the linked compiler.")
                return 0
            last = shader_report(events)
            print(f"Shader comparison matched 4032 covered pixels across 66 GPU requests ending at {last}.")
            return 0
        with path.open("rb") as file:
            try:
                while True:
                    if block := file.read(16384):
                        sys.stdout.buffer.write(safe_output(block))
                        sys.stdout.buffer.flush()
                    elif path.with_suffix(".closed").exists():
                        break
                    else:
                        time.sleep(.2)
            except KeyboardInterrupt:
                pass
        return 0
    if args.command in ("wpa2", "connect"):
        if len(args.items) != 2 or args.items[0] != "iwl6300":
            parser.error(f"Use {args.command} iwl6300 <SSID>. Enter the passphrase at the prompt.")
        ssid_bytes(args.items[1])
        if not sys.stdin.isatty():
            parser.error("WPA2 requires an interactive terminal")
        import warnings
        with warnings.catch_warnings():
            warnings.simplefilter("error", getpass.GetPassWarning)
            try:
                request = wpa2_request(args.items[1], getpass.getpass("WPA2 passphrase: "), args.command == "connect")
            except (getpass.GetPassWarning, EOFError):
                parser.error("Hidden input unavailable")
        return request_local(data[38:], request, LOCAL, None)
    if args.command == "diag" and args.items == ["gpu-compare"]:
        build_compare(ROOT)
    return client(data[38:], [args.command, *args.items])


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, GuestError) as error:
        sys.exit(str(error))
