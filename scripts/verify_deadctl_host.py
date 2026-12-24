"""Verify Windows pairing and local CLI dispatch on private loopback sockets.

No boot media, user configurations, account credentials or LAN ports are used.
Guest interoperability is checked separately by verify_deadctl.py.
"""
import io
import hmac
import hashlib
import json
from pathlib import Path
import secrets
import socket
import ssl
import struct
import subprocess
import sys
import tempfile
import threading
import time
from unittest.mock import patch

import deadctl
import lab_gpu
from deadctl import ROOT
from lab_link import exact, relative
from lab_workspace import selection, snapshot, verify_receipt, encoded, sha


def require(condition):
    if not condition:
        raise RuntimeError("Host development check failed")


def check_follow(config, host, address):
    # The viewer reads the session log locally after resolving its path.
    # A second client must be able to run jobs while it follows output.
    base = ROOT / "target/lab"
    base.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=base) as directory:
        path = Path(directory) / "kernel.log"
        path.write_bytes(b"first\n")
        ready = threading.Event()

        class Controller:
            done = False

            def collect(self):
                pass

            def execute(self, args, emit, cancel):
                if args == ["logfile"]:
                    emit(str(path).encode())
                    ready.set()
                else:
                    require(args == ["diag", "net"])
                    with path.open("ab") as file:
                        file.write(b"second\n")
                    self.done = True
                return 0

        controller = Controller()
        thread = threading.Thread(target=deadctl.control, args=(controller, host[38:], address), daemon=True)
        thread.start()
        time.sleep(.15)
        # Bind the test client to its own disposable loopback port.
        source = ("import sys; sys.path.insert(0,'scripts'); import deadctl as d;"
                  "client=d.client; d.client=lambda k,a,output=None:client(k,a,"
                  f"{address!r},output); sys.exit(d.main())")
        args = [sys.executable, "-B", "-c", source, "--config", config, "logs", "--follow"]
        with subprocess.Popen(args, stdout=subprocess.PIPE) as viewer:
            try:
                require(ready.wait(8))
                require(deadctl.client(host[38:], ["diag", "net"], address, io.BytesIO()) == 0)
                path.with_suffix(".closed").touch()
                output, _ = viewer.communicate(timeout=8)
                require(viewer.returncode == 0 and output == b"first\nsecond\n")
            finally:
                if viewer.poll() is None:
                    viewer.kill()
        thread.join(2)
        require(not thread.is_alive())
        print("Log viewer received earlier and concurrent output")


def check_wpa2():
    args = deadctl.wpa2_request("IEEE", "password")
    require(args[:3] == ["wpa2", "iwl6300", "IEEE"])
    require(args[3] == "f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e")
    for name, password in [("", "password"), ("IEEE", "short"), ("IEEE", "x"*64),
                           ("IEEE", "invalid\x00"), ("x"*33, "password")]:
        try:
            deadctl.wpa2_request(name, password)
        except ValueError:
            continue
        raise RuntimeError("Invalid wireless input accepted")
    def reply(state, value=7, flags=0x63c):
        return (value << 16 | state << 11 | flags).to_bytes(4, "little")
    for flags in (0x63c, 0x6bc):
        require(deadctl.handshake_result(reply(17, flags=flags))[0])
    for state in (*range(1,11), 13, 14, 15, 16):
        require(not deadctl.handshake_result(reply(state))[0])
    for bad in [b"", reply(0), reply(11), reply(12), reply(17, 0), reply(17, 2008),
                reply(17, flags=0x63d), reply(17, flags=0x23c), reply(17, flags=0x73c)]:
        try:
            deadctl.handshake_result(bad)
        except ValueError:
            continue
        raise RuntimeError("Invalid wireless result accepted")
    import struct
    def report(state, aid=7, channel=1, reserved=0):
        return struct.pack("<IHBBIII", state, aid, channel, reserved, 16, 5, 1)
    for bad in (b"", report(6), report(1, 0), report(1, 2008), report(1, 7, 12), report(1, 7, 1, 1)):
        try:
            deadctl.link_result(bad)
        except ValueError:
            continue
        raise RuntimeError("Invalid link report accepted")
    for state, retain in [(18, False), (17, True)]:
        try:
            deadctl.handshake_result(reply(state), retain)
        except ValueError:
            continue
        raise RuntimeError("WPA2 completion for a different operation accepted")

    def lease(phase, gateway=0):
        ip = bytes([10,42,0,10, 255,255,255,0, 10,42,0,1, 10,42,0,1])
        return (struct.pack("<6I", phase, gateway, 1, 1, 6, 1)
                + (ip + struct.pack("<I",60) if phase == 4 else bytes(20)))

    for bad in (b"", bytes(44), lease(6), lease(4,5), lease(3,2),
                lease(4)[:24]+bytes(20), lease(3)[:24]+lease(4)[24:]):
        try:
            deadctl.dhcp_result(bad)
        except ValueError:
            continue
        raise RuntimeError("Invalid wireless DHCP report accepted")

    class PairedLink:
        def request(self, op, payload=b""):
            if op == b"N":
                require(not payload)
                return lease(self.state, 3 if self.state == 4 else 0)
            if op in (b"I", b"U"):
                require(not payload)
                return report(self.state) if op == b"I" else bytes(20)
            require(op == (b"A" if self.state == 18 else b"W") and payload == bytes.fromhex(args[3]) + b"IEEE")
            return reply(self.state)

    with tempfile.TemporaryDirectory(dir=ROOT / "target") as directory:
        link = PairedLink()
        session = deadctl.Session(link, Path(directory))
        for link.state, code in [(17, 0), (14, 2), (16, 2)]:
            out = io.BytesIO()
            require(session.execute(args, out.write, lambda: False) == code)
            require(args[3].encode() not in out.getvalue() and b"password" not in out.getvalue())
            require((b"Radio stopped" in out.getvalue()) == (code == 0))
        link.state = 18
        out = io.BytesIO()
        require(session.execute(deadctl.wpa2_request("IEEE", "password", True), out.write, lambda: False) == 0)
        require(b"Receiver active" in out.getvalue() and args[3].encode() not in out.getvalue())
        for link.state in range(1, 6):
            out = io.BytesIO()
            require(session.execute(["wifi-status", "iwl6300"], out.write, lambda: False)
                    == (0 if link.state == 1 else 2))
            require(b"CCMP accepted 5, rejected 1" in out.getvalue())
        for link.state in range(1, 6):
            out = io.BytesIO()
            require(session.execute(["wifi-dhcp", "iwl6300"], out.write, lambda: False)
                    == (0 if link.state == 4 else 2))
            require(b"Data TX acknowledged 6, failed 1" in out.getvalue())
            require((b"Address 10.42.0.10" in out.getvalue()) == (link.state == 4))
            require((b"gateway 10.42.0.1 (reachable)" in out.getvalue()) == (link.state == 4))
        require(session.execute(["disconnect", "iwl6300"], out.write, lambda: False) == 0)
        require(b"link idle" in out.getvalue())
        require(list(session.directory.iterdir()) == [session.kernel])
        require(not session.kernel.read_bytes())
    print("WPA2 PMK derivation, restrictions and completion validation passed")


def check_tile():
    data = lab_gpu.load_tile(ROOT / "scripts/fixtures/lab/overlap.json")
    rgb = lab_gpu.reference(**data)
    # SoftGL pose 2, rows 12..43 and columns 44..75 with the lab clear color.
    require(hashlib.sha256(rgb).hexdigest() == "46bc7ffa57f1b032ec2d919292fa2eddd99c0642b4d1b6d1a4ca2d20342fbf0a")
    require(rgb[3*0x106:3*0x107] == bytes.fromhex("1b72ae"))
    require(rgb == lab_gpu.reference(1, [f for f in data["faces"] if f[7] < 256]))

    class Tile:
        screen_enabled = True
        count = 0
        frame = struct.pack("<QQII", 3000000, 100, 8, 4) + rgb

        def logs(self, cursor):
            return []

        def request(self, op, payload):
            require(op == b"T" and len(payload) == 321 and payload[0] == 1)
            require(list(struct.unpack_from("<8H", payload, 1 + 16*10)) == data["faces"][10])
            self.count += 1
            return self.frame

    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        path = root / "tile.json"
        mock = Tile()
        session = deadctl.Session(mock, root)
        args = ["diag", "gpu-tile", "tile.json"]
        def execute():
            return session.execute(args, lambda _: None, lambda: False)

        for bad in (dict(data, tile=True), dict(data, tile=4), dict(data, faces=[]),
                    dict(data, faces=data["faces"] * 2), dict(data, faces=[[4,4,80,4,4,80,0,0]]),
                    dict(data, faces=[[1,8,509,9,9,510,0,512]]), dict(data, faces=[[0]*8])):
            path.write_text(json.dumps(bad))
            try:
                execute()
            except ValueError:
                continue
            raise RuntimeError("Accepted invalid tile")
        require(mock.count == 0)
        path.write_text(json.dumps(data))
        require(execute() == 0 and mock.count == 1)
        valid = mock.frame
        for mock.frame in (valid[:-1], bytes(24) + rgb, valid[:-1] + b"\0",
                           struct.pack("<QQII", 1, 1, 1, 2) + rgb):
            try:
                execute()
            except ValueError:
                continue
            raise RuntimeError("Accepted invalid render response")
        require(len(list(session.directory.glob("*.png"))) == 1)
        require(len(list(session.directory.glob("*.json"))) == 1)
        session.kernel.write_bytes(b"deados: Gen6 BLT retired after 15 frames\n")
        require(execute() == 1 and mock.count == 5)
        print("Tile input, SoftGL reference, failed frames and retired driver checks passed")


def check_gen6():
    data = lab_gpu.load_tile(ROOT / "scripts/fixtures/lab/overlap.json")
    dll_digest = hashlib.sha256(b"test DLL").digest()
    files = {"gen6/driver.rs": sha(b"source"), "gen6/visibility.rs": sha(b"shared")}
    manifest = {"format": 1, "files": files, "snapshot": sha(encoded(files)),
                "sources": {"gen6/driver.rs": "scripts/fixtures/gen6_driver.rs",
                            "gen6/visibility.rs": "user/triangle/src/visibility.rs"}}

    class Planner:
        screen_enabled = True
        submissions = 0
        installs = 0
        result = b"gen6 mask=0004181f\r\n"
        dll = dll_digest

        def logs(self, cursor):
            return []

        def get(self, name, limit):
            require(name == "manifest.json")
            return encoded(manifest)

        def digest(self, name):
            return self.dll if name == "out/gen6.dll" else bytes.fromhex(files[name[4:]])

        def put(self, name, blob):
            require(name == "exchange/gen6/tile.bin" and blob == lab_gpu.packed_tile(data))
            self.installs += 1

        def job(self, name, emit, cancel):
            require(name == "test gen6")
            emit(self.result[:7])
            emit(self.result[7:])
            return 0

        def request(self, op, payload):
            require(op == b"T" and len(payload) == 129 and payload[0] == 1)
            self.submissions += 1
            return struct.pack("<QQII", 3000000, 100, 8, 4) + lab_gpu.reference(**data)

    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / "tile.json").write_text(json.dumps(data))
        link = Planner()
        session = deadctl.Session(link, root)
        session.workspace.gen6 = manifest["snapshot"], dll_digest

        def run(*args):
            return session.execute([*args, "tile.json"], lambda _: None, lambda: False)

        link.screen_enabled = False
        require(run("diag", "gpu-compact") == 1 and link.installs == 0)
        require(run("test", "gen6") == 0 and link.submissions == 0)
        link.screen_enabled = True
        require(run("diag", "gpu-compact") == 0 and link.submissions == 1)
        for invalid in (b"gen6 mask=0004081f\n", b"gen6 mask=0014181f\n", b"gen6 mask=0",
                        b"gen6 mask=0004181f\nextra", b"", b"x" * 10000):
            link.result = invalid
            try:
                run("diag", "gpu-compact")
            except ValueError:
                continue
            raise RuntimeError("Bad Gen6 worker output accepted")
        require(link.submissions == 1)
        before = link.installs
        link.dll = bytes(32)
        try:
            run("test", "gen6")
        except ValueError as error:
            require("current Gen6 DLL" in str(error) and link.installs == before)
        else:
            raise RuntimeError("Stale Gen6 DLL accepted")
        print("Gen6 visibility, stale DLL, worker output and submission checks passed")
        check_turn(root, Planner, data, session.workspace.gen6)


def check_turn(root, planner, data, identity):
    # Repeat the captured pose so this check needs no Rust build or stored fixture.
    geometry = b"GEN6TRN1" + lab_gpu.packed_tile(data)[1:] * 128
    tiles = [lab_gpu.raster(t, data["faces"]) for t in range(4)]
    reference = b"".join(rgb for rgb, _ in tiles) * 128
    masks = b"".join(f"{mask:05x}".encode() for _, mask in tiles) * 128
    output = b"gen6 turn=" + masks + b"\r\n"
    path = root / "target/devlink/turn.bin"
    path.parent.mkdir(parents=True)
    path.write_bytes(geometry + reference)

    class Turn(planner):
        result = output
        screen_enabled = False

        def put(self, name, blob):
            require(name == "exchange/gen6/tile.bin" and blob == geometry)
            self.installs += 1

    link = Turn()
    session = deadctl.Session(link, root)
    session.workspace.gen6 = identity

    def run():
        return session.execute(["diag", "gpu-turn"], lambda _: None, lambda: False)

    require(run() == 1 and link.installs == 0)
    link.screen_enabled = True
    session.kernel.write_bytes(b"deados: Gen6 BLT retired after 15 frames\n")
    require(run() == 1 and link.installs == 0)
    session.kernel.write_bytes(b"")
    for bad in (output[:-3], output + b"x", output[:-7] + b"00000\n"):
        link.result = bad
        try:
            run()
        except ValueError as error:
            require("turn output" in str(error) or "pose 127 tile 3" in str(error))
        else:
            raise RuntimeError("Invalid rotation accepted")
    require(link.submissions == 0)
    link.result = output
    link.screen_enabled = False
    plans, info, _ = lab_gpu.plan_turn(session.workspace, path, lambda: False)
    require(info["masks"][9] == 0x4181f and info["rgb_sha256"] == sha(reference))
    require(link.installs == 4 and len(plans) == 512)

    class Readback:
        def __init__(self, fault=None):
            self.count = 0
            self.fault = fault

        def request(self, op, payload):
            n = self.count
            self.count += 1
            require(op == b"T" and payload == lab_gpu.packed_tile(plans[n][0]))
            hz, seq = 3000000, n + 1
            rgb = tiles[n % 4][0]
            if n == 9:
                if self.fault == "sequence":
                    seq -= 1
                elif self.fault == "clock":
                    hz += 1
                elif self.fault == "pixel":
                    rgb = rgb[:3*0x106] + bytes.fromhex("2d94c2") + rgb[3*0x107:]
            return struct.pack("<QQII", hz, 100, seq, 4) + rgb

    report, sheet = lab_gpu.render_turn(Readback(), plans, lambda: False, lambda: None)
    require(report["sequence_ticks"][-1] == [512, 100])
    require(report["median_tile_ms"] == 100 / 3000)
    for y in range(512):
        row = (y % 32) * 96
        start = 2 * ((y // 32) % 2)
        pair = tiles[start:start + 2]
        require(sheet[y * 3072:(y + 1) * 3072] == b"".join(rgb[row:row+96] for rgb, _ in pair) * 16)
    for fault in ("clock", "sequence", "pixel", "cancel"):
        device = Readback(fault)
        try:
            lab_gpu.render_turn(device, plans, lambda: fault == "cancel" and device.count == 10,
                                lambda: None)
        except ValueError as error:
            require(device.count == 10 and ("pose 2 tile 1" in str(error) or "cancelled" in str(error)))
        else:
            raise RuntimeError("Faulty GPU readback accepted")
    link.screen_enabled = True
    with patch.object(deadctl, "plan_turn", return_value=(plans, info, {})):
        link.request = Readback("pixel").request
        require(run() == 1 and not list(session.directory.glob("*.png")))
        replay, = session.directory.glob("*.tile.json")
        failure, = session.directory.glob("*.failed.json")
        require(lab_gpu.load_tile(replay) == plans[9][0])
        error = json.loads(failure.read_bytes())
        require(error["pose"] == 2 and error["tile"] == 1)
        require("pixel 0x106, expected 1b72ae, got 2d94c2" in error["error"])
        link.request = Readback().request
        require(run() == 0)
        image, = session.directory.glob("*.png")
        require(image.read_bytes() == deadctl.png(1024, 512, sheet))
    print("Gen6 rotation, last-mask rejection, cancellation and synthetic readbacks passed")


def check_compare():
    valid = b"gen6-compare-v1 128 120 21 660 2000000000 525 875 799 527 1935 1800\r\n"
    report = lab_gpu.compare_report(valid)
    require(report["first"] == 21 and report["median_us"]["visible"]["driver"] == 1800)
    for invalid in [valid[:-3], valid * 2, valid.replace(b" 660 ", b" 661 "),
                    valid.replace(b" 120 ", b" 121 "), valid.replace(b" 875 ", b" 0 ")]:
        try:
            lab_gpu.compare_report(invalid)
        except ValueError:
            continue
        raise RuntimeError("Accepted invalid comparison result")
    samples = b"".join(b'debug A pid=44 "coverage D3D9 ' + name + b' Gen6 readback"\n'
                       for name in (b"texture", b"texture alpha", b"multi", b"pixel"))
    proof = b'debug A pid=44 "gen6-shaders matched=4032 requests=66 last=60958"\n'
    require(lab_gpu.shader_report(samples + proof) == 60958)
    for invalid in [samples, proof, samples + proof * 2, samples + proof.replace(b"44", b"45"),
                    samples + proof.replace(b"60958", b"65"), samples + proof.replace(b"4032", b"1"),
                    samples.replace(b"pixel Gen6 readback", b"pixel software fallback") + proof,
                    samples.replace(b"multi", b"texture") + proof]:
        try:
            lab_gpu.shader_report(invalid)
        except ValueError:
            continue
        raise RuntimeError("Accepted invalid shader result")

    paths = b"".join(b'debug A pid=45 "coverage D3D ' + kind + b' Gen6 readback"\n'
                     for kind in (b"words", b"pair", b"raw", b"float"))
    results = b"".join(f'debug A pid=45 "gen6-compute {name} matched requests={n}"\n'.encode()
                       for name, n in lab_gpu.COMPUTE_CASES.items())
    direct = results
    for name in lab_gpu.LINKED_COMPUTE:
        results = results.replace(f" {name} ".encode(), f" linked-{name} ".encode())
    require(lab_gpu.compute_report(paths + results) == (38, 142))
    reference = paths.replace(b"Gen6 readback", b"reference tile") + b"".join(
        f'debug A pid=45 "gen6-compute {name} matched requests=0"\n'.encode() for name in lab_gpu.COMPUTE_CASES)
    require(lab_gpu.compute_report(reference, reference=True) == (0, 0))
    for invalid in [paths, results, reference, paths + direct, paths + results * 2,
                    paths + results.replace(b"linked-rawmix41", b"rawmix41"),
                    paths + results.replace(b"linked-matrix40", b"linked-matrix41"),
                    paths + results.replace(b"linked-clip41", b"linked-inside40"),
                    paths + results.replace(b"linked-pack40", b"linked-pack41"),
                    paths + results.replace(b"linked-groupcolor41", b"groupcolor41"),
                    paths + results.replace(b"linked-broadcast41", b"linked-sharedrow40"),
                    paths + results.replace(b"linked-rawtile41 matched requests=4", b"linked-rawtile41 matched requests=2"),
                    paths + results.replace(b"requests=16", b"requests=8", 1), paths + results.replace(b"45", b"46", 1),
                    paths + results.replace(b"requests=8", b"requests=4", 1),
                    paths.replace(b"float Gen6 readback", b"float software fallback") + results,
                    paths.replace(b"pair", b"raw") + results]:
        try:
            lab_gpu.compute_report(invalid)
        except ValueError:
            continue
        raise RuntimeError("Accepted invalid compute result")

    paths = b"".join(b'debug A pid=45 "coverage ' + kind + b' raster Gen6 readback"\n'
                     for kind in (b"D3D9", b"D3D", b"GL"))

    def views(name, n):
        return f'debug A pid=45 "gen6-api {name} matched front={n} back={n}"\n'.encode()

    expected = dict.fromkeys(lab_gpu.API_CASES, 88)
    expected["gl31"] = 176
    results = b"".join(views(name, n // 2) for name, n in expected.items())
    reference = paths.replace(b"Gen6 readback", b"reference tile") + b"".join(
        views(name, 0) for name in expected)
    require(lab_gpu.api_report(paths + results) == expected)
    require(lab_gpu.api_report(reference, reference=True) == dict.fromkeys(lab_gpu.API_CASES, 0))
    fallback = b"".join(views(name, 0) for name in expected)
    require(lab_gpu.api_report(results, paired=True) == expected)
    require(lab_gpu.api_report(fallback, standard=True) == dict.fromkeys(expected, 0))
    modern = ("d3d10", "d3d101", "d3d11")
    retained = b"".join(views(name, 44) if name in modern else
                        views(name, 1).replace(b"matched", b"matched frames") for name in expected)
    require(lab_gpu.api_report(retained, paired=True) ==
            {name: 88 if name in modern else 2 for name in expected})
    virgl = retained.replace(b"gen6-api", b"virgl-api").replace(b"=44", b"=1")
    require(lab_gpu.api_report(virgl, virgl=True) == dict.fromkeys(expected, 2))
    for invalid in [virgl.replace(b"frames front=1", b"front=0", 1),
                    virgl.replace(b"frames front=1", b"front=1", 1),
                    virgl.replace(b"d3d11 matched", b"d3d11 matched frames"),
                    virgl.replace(b"gl31 matched frames front=1 back=1", b"gl31 matched frames front=1 back=0"),
                    virgl.replace(b"45", b"46", 1)]:
        try:
            lab_gpu.api_report(invalid, virgl=True)
        except ValueError:
            continue
        raise RuntimeError("Accepted invalid VirGL frame comparison")
    for invalid in [fallback, reference, paths + results, results + results,
                    results.replace(views("d3d11", 44), b""),
                    results.replace(b"45", b"46", 1), results.replace(b"front=88", b"front=44"),
                    results.replace(b"back=44", b"back=0", 1)]:
        try:
            lab_gpu.api_report(invalid, paired=True)
        except ValueError:
            continue
        raise RuntimeError("Accepted invalid standard hardware comparison")
    for invalid in [reference, paths, results, paths + results * 2,
                    paths + results.replace(b"45", b"46", 1),
                    paths + results.replace(b"front=44", b"front=0", 1),
                    paths + results.replace(b"front=44", b"front=43", 1),
                    paths + results.replace(b"front=88", b"front=44", 1),
                    paths + results.replace(b"back=44", b"back=0", 1),
                    paths.replace(b"Gen6 readback", b"software fallback", 1) + results,
                    paths.replace(b"GL", b"D3D9") + results]:
        try:
            lab_gpu.api_report(invalid)
        except ValueError:
            continue
        raise RuntimeError("Accepted invalid graphics comparison")

    def coverage(names, suffix=b" Gen6 readback"):
        return b"".join(b'debug A pid=45 "coverage ' + name + suffix + b'"\n' for name in names)

    window = [b"GL texture", b"GL texture alpha", b"GL linear", b"GL linear alpha"]
    paths = [b"D3D9 texture", b"D3D9 texture alpha", b"D3D9 multi", b"D3D9 pixel",
             b"D3D texture", b"D3D texture alpha", b"D3D multi", b"D3D pixel",
             b"GL texture", b"GL multi", b"GL pixel", b"GL texture alpha",
             b"GL depth fetch", b"GL shadow fetch"]
    filters = b"".join(f'debug A pid=45 "gen6-texture {name} pixels=4096 requests=2"\n'.encode()
                       for name in ("nearest", "linear"))
    linked = b'debug A pid=45 "gen6-texture linked programs=13 requests=406 last=512"\n'
    reference = coverage(window, b" reference tile") + filters.replace(b"requests=2", b"requests=0")
    proof = coverage(window) + filters + coverage(paths) + linked
    require(lab_gpu.texture_report(reference, reference=True) == 0)
    require(lab_gpu.texture_report(proof) == 512)
    for invalid in [reference, proof + linked, proof.replace(linked, b""),
                    proof.replace(b"programs=13 requests=406", b"programs=5 requests=160"),
                    proof.replace(coverage([b"GL depth fetch"]), b""),
                    proof.replace(coverage([b"GL shadow fetch"]), b""),
                    proof.replace(b"GL linear alpha", b"GL texture alpha"),
                    proof.replace(b"45", b"46", 1), proof.replace(b"last=512", b"last=125"),
                    proof.replace(b"requests=2", b"requests=1", 1),
                    proof.replace(b"Gen6 readback", b"software fallback", 1)]:
        try:
            lab_gpu.texture_report(invalid)
        except ValueError:
            continue
        raise RuntimeError("Accepted invalid texture comparison")


def check_reconnect(root):
    # Exercise the actual listener and guest framing on two loopback connections.
    # Replace only the interactive local command loop.
    with socket.create_server(("127.0.0.1", 0)) as local:
        address = local.getsockname()
    host = struct.pack(">H", address[1]) + socket.inet_aton(address[0]) + secrets.token_bytes(64)
    paths = []
    errors = []

    def control(session, key):
        require(key == host[38:] and session.sequence == 0)
        paths.append(session.kernel)
        session.link.request(b"Q")
        session.done = True

    def serve():
        try:
            deadctl.serve(host, keep_listening=True)
        except Exception as error:
            errors.append(error)

    session = deadctl.Session
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    ctx.minimum_version = ctx.maximum_version = ssl.TLSVersion.TLSv1_3
    ctx.check_hostname = False
    ctx.verify_mode = ssl.CERT_NONE
    ctx.set_psk_client_callback(lambda hint: ("deados", host[6:38]))
    with patch.object(deadctl, "Session", lambda link: session(link, root)), patch.object(deadctl, "control", control):
        thread = threading.Thread(target=serve, daemon=True)
        thread.start()
        for attempt in range(2):
            for _ in range(50):
                try:
                    sock = socket.create_connection(address, timeout=5)
                    break
                except ConnectionRefusedError:
                    time.sleep(.05)
            else:
                raise RuntimeError("Reconnect listener unavailable")
            with sock, ctx.wrap_socket(sock) as guest:
                guest.sendall(b"\x00\x04VDL1")
                require(exact(guest, 3) == b"\x00\x01Q")
                if attempt:
                    guest.sendall(b"\x00\x01K")
                    guest.unwrap().close()
        thread.join(5)
        require(not thread.is_alive() and not errors)
    require(len(set(paths)) == 2 and all(path.with_suffix(".closed").exists() for path in paths))
    print("Disconnected guest, fresh session and explicit stop passed")


def check_boot():
    with tempfile.TemporaryDirectory() as directory:
        log = Path(directory) / "kernel.log"
        line = b"deados: boot regions=18 modules=172 command=verbose-boot dev-lab"
        label = "0123456789abcdef"
        token = b" lab-kernel=" + label.encode()
        for suffix in (b"", token[:-1], token + b"0", token + token):
            log.write_bytes(line + suffix + b"\ndeados: debug A pid=7 " + token + b"\n")
            require(deadctl.boot_kernel(log) is None)
        log.write_bytes(line + token + b"\r\n")
        require(deadctl.check_boot(log, label) == 0)
        require(deadctl.check_boot(log, "f" * 16) == 1)
        with log.open("ab") as stream:
            stream.write(b"deados: Gen6 BLT retired after 15 frames: RCS pixel or completion mismatch\n")
        require(deadctl.check_boot(log, label) == 1)
        print("Boot identity, stale kernel and retired GPU checks passed")


def main():
    check_tile()
    check_gen6()
    check_boot()
    check_compare()
    check_wpa2()
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as directory:
        root = Path(directory)
        check_reconnect(root)
        medium = root / "volume"
        medium.mkdir()
        config = root / "host.bin"
        command = [sys.executable, "-B", "scripts/deadctl.py", "--config", config,
                   "pair", "--bind", "192.168.1.10", "--media", medium]
        subprocess.run(command, check=True)
        host = config.read_bytes()
        seed = (medium / "LAB.SEED").read_bytes()
        require(len(host) == 70 and host[:38] == (medium / "LAB.PSK").read_bytes())
        require(len(seed) == 88 and seed[:8] == b"DLSEED01" and
                seed[56:] == hmac.digest(seed[8:56], seed[:8], "sha256"))
        require(subprocess.run(command, capture_output=True).returncode != 0)
        require(config.read_bytes() == host and (medium / "LAB.SEED").read_bytes() == seed)
        print("Pairing and overwrite denial passed")
        for path in ["../bad", "src/CON.txt", "a\\b", "D:/LAB.PSK", "dir/.", "dir/x "]:
            try:
                relative(path)
            except ValueError:
                continue
            raise RuntimeError(f"Bad path accepted {path}")
        sources = snapshot(ROOT, selection(ROOT, ["kernel/src/drivers/wlan/iwl6300/beacon.rs"]))
        require(sources["iwl6300/beacon.rs"] == sources["kernel/src/drivers/wlan/iwl6300/beacon.rs"])

        sample = root / "example.rs"
        sample.write_bytes(b"first")
        receipt = root / "build.json"
        files = {"example.rs": sha(sample.read_bytes())}
        receipt.write_bytes(encoded({"exit": 0, "job": "build example.rs", "manifest": {
            "files": files, "snapshot": sha(encoded(files)), "format": 1,
            "sources": {"example.rs": "example.rs"}}}))
        verify_receipt(root, receipt)
        sample.write_bytes(b"second")
        try:
            verify_receipt(root, receipt)
        except ValueError as exc:
            require("Changed since" in str(exc))
        else:
            raise RuntimeError("Stale receipt accepted")
        print("Working file match and post-test change detection passed")

        class Session:
            done = False

            def collect(self):
                pass

            def execute(self, args, emit, cancel):
                require(args == ["diag", "net"] and not cancel())
                emit(b"local output\n")
                self.done = True
                return 42

        with socket.create_server(("127.0.0.1", 0)) as local:
            address = local.getsockname()
        thread = threading.Thread(target=deadctl.control, args=(Session(), host[38:], address), daemon=True)
        thread.start()
        for attempt in range(50):
            try:
                deadctl.client(secrets.token_bytes(32), ["diag", "net"], address)
            except ConnectionRefusedError:
                time.sleep(.05)
                continue
            except (ssl.SSLError, ConnectionError):
                break
            raise RuntimeError("Wrong pairing accepted")
        else:
            raise RuntimeError("Loopback server unavailable")
        out = io.BytesIO()
        require(deadctl.client(host[38:], ["diag", "net"], address, out) == 42)
        require(out.getvalue() == b"local output\n")
        thread.join(5)
        require(not thread.is_alive())
        print("Separate local key, streamed output and exit propagation passed")
        with socket.create_server(("127.0.0.1", 0)) as local:
            address = local.getsockname()
        check_follow(config, host, address)


if __name__ == "__main__":
    main()
