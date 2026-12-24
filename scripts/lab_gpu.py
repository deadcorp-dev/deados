"""Gen6 diagnostics. Inputs are geometry, never device commands."""
import hashlib
import json
import os
from pathlib import Path
import re
import statistics
import struct
import subprocess

from lab_link import GuestError

TURN_INPUT = 8 + 128 * 320
TURN_TILES = 128 * 4
RGB_BYTES = 32 * 32 * 3
BENCH_TARGET = Path("target/devlink/bench-target")
BENCH_EXE = BENCH_TARGET / "x86_64-pc-windows-msvc/release/triangle.exe"
BENCH_GUEST = "exchange/gen6/bench.exe"


COMPUTE_CASES = {"scalar40": 2, "bits41": 2, "pair41": 8, "fields41": 4,
                 "raw41": 4, "float40": 8, "float41": 8, "scale41": 2}
LINKED_COMPUTE = {"magnitude41": 8, "weighted40": 16, "weighted41": 16,
                  "mixbits41": 16, "rawmix41": 8, "matrix40": 8, "matrix41": 8,
                  "rawtile41": 4, "rowid41": 2, "clip41": 2, "inside40": 2,
                  "pack40": 2, "pack41": 2, "unpack41": 4, "groupcolor41": 8, "grouprow41": 2,
                  "sharedtile41": 16, "broadcast41": 2, "sharedrow40": 16}
COMPUTE_CASES.update(LINKED_COMPUTE)


def compile_shader(root, fxc, profile, entry, source, blob):
    # Avoid touching unchanged include_bytes! inputs on repeated comparisons.
    staged = blob.with_suffix(".new")
    subprocess.run([fxc, "/nologo", "/T", profile, "/E", entry,
                    *([] if profile == "ps_2_0" else ["/Qstrip_reflect"]),
                    "/Fo", staged, source], cwd=root, stdout=subprocess.DEVNULL, check=True)
    if blob.is_file() and staged.read_bytes() == blob.read_bytes():
        staged.unlink()
    else:
        staged.replace(blob)


def compute_reference(root, env, linker, fxc):
    """Compile the exact DXBC and compare each public dispatch against WARP."""
    folder = root / BENCH_TARGET / "compute"
    folder.mkdir(parents=True, exist_ok=True)
    env["DEADOS_COMPUTE_DIR"] = str(folder)
    for name in ("compute40", "bits", "pair", "fields", "rawmap", "floats40", "floats", "scale", "magnitude",
                 "weightedSum40", "weightedSum", "mixbits", "rawmix",
                 "matrixTile40", "matrixTile", "rawTile", "rowId", "clipRows", "insideRows40",
                 "packTiles40", "packTiles", "unpackTiles", "groupColor", "groupRow",
                 "sharedTile", "broadcast", "sharedRow40"):
        profile = "cs_4_0" if name.endswith("40") else "cs_4_1"
        function = name.removesuffix("40")
        source = root / "user/tests/modules" / f"d3d11_{function}.hlsl"
        compile_shader(root, fxc, profile, function, source, folder / f"{name}.dxbc")
    exe = folder / "warp.exe"
    subprocess.run(["rustc", "--edition", "2024", "-O", f"-Clinker={linker}",
                    "-Clink-arg=/Brepro", "-Clink-arg=/DEBUG:NONE",
                    "scripts/fixtures/compute_reference.rs", "-o", exe], cwd=root, env=env, check=True)
    digest = hashlib.sha256(exe.read_bytes()).hexdigest()
    version = subprocess.check_output(["cmd.exe", "/d", "/c", "ver"], text=True).strip()
    key = hashlib.sha256((digest + version).encode()).hexdigest()[:20]
    path = folder / f"windows-{key}.txt"
    data = path.read_bytes() if path.exists() else subprocess.check_output([exe], cwd=folder, timeout=60)
    if data.decode().splitlines() != [f"{name} matched" for name in COMPUTE_CASES]:
        raise ValueError("Incomplete WARP comparison")
    if not path.exists():
        path.write_bytes(data)
    print(version, "x64 WARP", digest, len(COMPUTE_CASES), "dispatches matched", flush=True)


def texture_shaders(root, env, fxc):
    """Use the same SDK programs as the Windows and packet comparisons."""
    folder = root / BENCH_TARGET / "textures"
    folder.mkdir(parents=True, exist_ok=True)
    for version, profile, entry, name in [
        (9, "ps_2_0", "weighted", "WEIGHTED9"),
        (11, "ps_4_0", "weighted", "WEIGHTED40"),
        (11, "ps_4_1", "weighted", "WEIGHTED41"),
        (9, "ps_2_0", "reorder", "REORDER9"),
        (11, "ps_4_0", "reorder", "REORDER40"),
        (11, "ps_4_1", "reorder", "REORDER41"),
        (11, "ps_4_1", "splitChannels", "SPLIT_CHANNELS"),
    ]:
        source = root / "user/tests/modules" / f"d3d{version}.hlsl"
        blob = folder / f"{name.lower()}.bin"
        compile_shader(root, fxc, profile, entry, source, blob)
        env[f"DEADOS_{name}"] = str(blob)


PROFILES = ("standard", "apis", "shaders", "compute", "textures")


def build_compare(root, profile=None):
    """Build only the window's benchmark executable in a private Cargo target."""
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], cwd=root, text=True).strip()
    linker = Path(sysroot) / "lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe"
    flags = [f"-Clinker={linker}", "-Clink-arg=/entry:start", "-Clink-arg=/nodefaultlib",
             "-Clink-arg=/subsystem:windows", "-Clink-arg=/base:0x140000000",
             "-Clink-arg=/stack:524288,65536"]
    env = {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags)}
    if profile is not None and profile not in PROFILES:
        raise ValueError("Unknown graphics profile")
    variant = {"standard": "api_compare", "apis": "api_compare", "compute": "compute_compare",
               "textures": "texture_compare"}.get(profile)
    if profile in ("textures", "compute"):
        from verify_d3d11 import sdk_tools
        _, kit, sdk = sdk_tools()
        fxc = kit / "bin" / sdk.name / "x64/fxc.exe"
        if profile == "compute":
            compute_reference(root, env, linker, fxc)
        else:
            texture_shaders(root, env, fxc)
    subprocess.run(["cargo", "rustc" if variant else "build", "--manifest-path", "user/Cargo.toml",
                    "-p", "deados-triangle", "--release", "--locked", "--offline",
                    *(["--features", "gen6-coverage"] if profile in ("shaders", "compute", "textures") else []),
                    "--target", "x86_64-pc-windows-msvc", "--target-dir", BENCH_TARGET,
                    *(["--bin", "triangle", "--", "--cfg", variant] if variant else []),
                    *(["--cfg", "paired_compare"] if profile == "standard" else [])],
                   env=env,
                   cwd=root, check=True)


def compare_report(output):
    line = re.fullmatch(rb"gen6-compare-v1 128 120((?: [0-9]{1,20}){9})\r?\n", output)
    if not line:
        raise ValueError("Missing or malformed Gen6 comparison report")
    first, last, hz, *times = map(int, line[1].split())
    if not (0 < first and last == first + 639 and last < 1 << 28
            and 0 < hz < 1 << 64 and all(0 < t < 1 << 64 for t in times)):
        raise ValueError("Invalid Gen6 comparison sequence or timings")
    keys = ("softgl", "gpu", "driver")
    return {"poses": 128, "samples": 120, "first": first, "last": last, "frequency": hz,
            "median_us": {"canvas": dict(zip(keys, times[:3])), "visible": dict(zip(keys, times[3:]))}}


def shader_report(events):
    # Reject stale or interleaved markers. Both samples and the pixel
    # expression must have completed on the same hardware-backed provider.
    proof = re.findall(rb'debug A pid=(\d+) "gen6-shaders matched=4032 requests=66 last=(\d+)"', events)
    if len(proof) != 1 or not 66 <= int(proof[0][1]) < 1 << 28:
        raise ValueError("Missing or invalid Gen6 shader comparison result")
    pid, last = proof[0]
    markers = re.findall(rb'debug A pid=' + pid + rb' "coverage D3D9 ([^"]+)"', events)
    expected = [name + b" Gen6 readback" for name in (b"texture", b"texture alpha", b"multi", b"pixel")]
    if markers != expected:
        raise ValueError("Incomplete Gen6 texture or arithmetic readback")
    return int(last)


API_CASES = ("d3d9", "indexed9", "d3d10", "d3d101", "d3d11", "gl", "gl20", "gl30", "gl31")


def api_report(events, *, reference=False, standard=False, paired=False, virgl=False):
    """Match both views and distinguish CPU reference tiles from GPU requests."""
    tag = b"virgl-api" if virgl else b"gen6-api"
    records = re.findall(rb'debug A pid=(\d+) "' + tag + rb' ([^"]+)"', events)
    if sum((reference, standard, paired, virgl)) > 1:
        raise ValueError("Conflicting API comparison modes")
    cases = API_CASES
    if len(records) != len(cases):
        raise ValueError("Incomplete API comparison")
    pid = records[0][0]
    counts = {}
    for name, (process, record) in zip(cases, records):
        match = re.fullmatch(name.encode() + rb" matched( frames)? front=(\d+) back=(\d+)", record)
        if pid != process or not match:
            raise ValueError(f"Invalid comparison for {name}")
        frames = bool(match[1])
        front, back = int(match[2]), int(match[3])
        # DxDiag's chevron contains 44 triangles. GL 3.1 draws two
        # instances. Retained surfaces count one completed color read
        # per view. Direct3D 10 and 11 count VirGL batches or Gen6 tiles.
        per_view = 0 if reference or standard else 88 if name == "gl31" else 44
        modern = name in ("d3d10", "d3d101", "d3d11")
        if frames and (modern or not (paired or virgl)):
            raise ValueError(f"Unexpected retained frame path for {name}")
        if virgl and not modern and not frames:
            raise ValueError(f"Missing retained frame readback for {name}")
        if virgl or frames:
            per_view = 1
        if front != per_view or back != per_view:
            raise ValueError(f"Unexpected per-view readback count for {name}")
        counts[name] = front + back
    markers = re.findall(rb'debug A pid=' + pid + rb' "coverage ([^"]+)"', events)
    suffix = b" reference tile" if reference else b" Gen6 readback"
    expected = [] if standard or paired or virgl else [kind + b" raster" + suffix for kind in (b"D3D9", b"D3D", b"GL")]
    if markers != expected:
        raise ValueError("Missing or mixed graphics paths")
    return counts


def texture_report(events, reference=False):
    """Require both hardware sample filters, including varying-alpha markers."""
    records = re.findall(rb'debug A pid=(\d+) "gen6-texture ([^"]+)"', events)
    if len(records) != (2 if reference else 3):
        raise ValueError("Incomplete texture comparison")
    pid = records[0][0]
    count = 0 if reference else 2
    expected = [(pid, f"{kind} pixels=4096 requests={count}".encode()) for kind in ("nearest", "linear")]
    if records[:2] != expected:
        raise ValueError("Missing or incorrect texture draw results")
    markers = re.findall(rb'debug A pid=' + pid + rb' "coverage ([^"]+)"', events)
    suffix = b" reference tile" if reference else b" Gen6 readback"
    kinds = [b"GL " + op for op in (b"texture", b"texture alpha", b"linear", b"linear alpha")]
    last = 0
    if not reference:
        proof = re.fullmatch(rb"linked programs=13 requests=406 last=(\d+)", records[2][1])
        if records[2][0] != pid or not proof or not 406 <= int(proof[1]) < 1 << 28:
            raise ValueError("Missing linked shader completions")
        last = int(proof[1])
        kinds.extend(api + b" " + op for api in (b"D3D9", b"D3D")
                     for op in (b"texture", b"texture alpha", b"multi", b"pixel"))
        # Only the linked depth inputs vary the high byte. Their markers
        # come from the benchmark, independently of the installed runtime.
        kinds.extend([b"GL texture", b"GL multi", b"GL pixel", b"GL texture alpha",
                      b"GL depth fetch", b"GL shadow fetch"])
    if markers != [kind + suffix for kind in kinds]:
        raise ValueError("Missing or mixed texture paths")
    return last


def compute_report(events, reference=False):
    # The runtime reports each path once per process. Counter deltas in
    # the application additionally cover every dispatch and short tail.
    records = re.findall(rb'debug A pid=(\d+) "gen6-compute ([^"]+)"', events)
    if not records:
        raise ValueError("Missing Gen6 compute comparison")
    pid = records[0][0]
    expected = []
    for name, count in COMPUTE_CASES.items():
        path = "linked-" if not reference and name in LINKED_COMPUTE else ""
        if reference:
            count = 0
        expected.append((pid, f"{path}{name} matched requests={count}".encode()))
    if records != expected:
        raise ValueError("Incomplete compute results or wrong hardware readback count")
    markers = re.findall(rb'debug A pid=' + pid + rb' "coverage D3D ([^"]+)"', events)
    suffix = b" reference tile" if reference else b" Gen6 readback"
    if markers != [kind + suffix for kind in (b"words", b"pair", b"raw", b"float")]:
        raise ValueError("Missing hardware compute path or software fallback")
    if reference:
        return 0, 0
    linked = sum(LINKED_COMPUTE.values())
    return sum(COMPUTE_CASES.values()) - linked, linked


def load_tile(path):
    if path.is_symlink() or not path.is_file() or path.stat().st_size > 4096:
        raise ValueError("Select an ordinary tile JSON file up to 4096 bytes")
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except RecursionError as exc:
        raise ValueError("Invalid tile JSON") from exc
    if not isinstance(data, dict) or set(data) != {"tile", "faces"}:
        raise ValueError("Expected tile and faces")
    tile, faces = data["tile"], data["faces"]
    if type(tile) is not int or not 0 <= tile < 4 or not isinstance(faces, list) or not 1 <= len(faces) <= 20:
        raise ValueError("Expected a tile 0..3 and 1..20 faces")
    check_faces(faces)
    return data


def check_faces(faces):
    for face in faces:
        if (not isinstance(face, list) or len(face) != 8 or any(type(v) is not int for v in face)
                or not all(1 <= v <= 511 for v in face[:6])
                or not 0 <= face[6] <= 65535 or not 0 <= face[7] <= 511):
            raise ValueError("Invalid coordinates, color or layer")
        a, b, c = vertices(face)
        if edge(a, b, c) <= 0 or any(edge(p, q, (4, 4)) % 8 == 0 for p, q in sides(face)):
            raise ValueError("Invalid winding or sample-center tie")


def vertices(face):
    return face[0:2], face[2:4], face[4:6]


def sides(face):
    a, b, c = vertices(face)
    return (a, b), (b, c), (c, a)


def edge(a, b, p):
    return (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])


def samples(tile, faces):
    # Stable nearest-first traversal implements opaque LESS, including ties.
    ordered = sorted(enumerate(faces), key=lambda item: item[1][7] >> 8)
    triangles = [(index, vertices(face)) for index, face in ordered]
    for y in range(32):
        for x in range(32):
            point = (256 * (tile & 1) + 8*x + 4, 256 * (tile >> 1) + 8*y + 4)
            for index, (a, b, c) in triangles:
                if edge(a, b, point) > 0 and edge(b, c, point) > 0 and edge(c, a, point) > 0:
                    yield index
                    break
            else:
                yield None


def raster(tile, faces):
    rgb = bytearray()
    winners = 0
    for index in samples(tile, faces):
        if index is None:
            rgb.extend(b"\x11\x22\x33")
        else:
            winners |= 1 << index
            face = faces[index]
            rgb.extend((face[6] >> 8, face[6] & 255, face[7] & 255))
    return bytes(rgb), winners


def reference(tile, faces):
    return raster(tile, faces)[0]


def packed_tile(data):
    return bytes([data["tile"]]) + b"".join(struct.pack("<8H", *f) for f in data["faces"])


def run_worker(workspace, geometry, cancel):
    if cancel():
        raise ValueError("Tile test cancelled")
    out = bytearray()
    def collect(block):
        # Drain the job even on malformed output. One result line suffices.
        out.extend(block[:2580 - len(out)])

    code, manifest = workspace.job("test gen6", collect, cancel, tile=geometry)
    if code:
        raise ValueError(f"Gen6 worker exited {code}")
    return out, manifest


def plan_tile(workspace, data, cancel):
    """Run a new user process for each tile. Only a subset mask comes back."""
    out, manifest = run_worker(workspace, packed_tile(data), cancel)
    line = re.fullmatch(rb"gen6 mask=([0-9a-f]{8})\r?\n", out)
    if not line:
        raise ValueError("Missing or invalid Gen6 worker output")
    mask = int(line[1], 16)
    # Check face identity, even where two candidates have identical colors.
    # Keeping extra faces is valid. Removing a winning face is never valid.
    if mask >> len(data["faces"]) or any(i is not None and not (mask & (1 << i))
                                         for i in samples(**data)):
        raise ValueError("Invalid Gen6 visibility mask")
    kept = [face for i, face in enumerate(data["faces"]) if mask & (1 << i)]
    plan = {"tile": data["tile"], "faces": kept}
    info = {"input": data, "mask": mask, "dll_sha256": workspace.gen6[1].hex(),
            "snapshot": manifest["snapshot"]}
    return plan, info, manifest


def plan_turn(workspace, path, cancel):
    """Verify every winning face and SoftGL sample before any device request."""
    if path.stat().st_size != TURN_INPUT + TURN_TILES * RGB_BYTES:
        raise ValueError("Invalid Gen6 turn fixture size")
    data = path.read_bytes()
    if not data.startswith(b"GEN6TRN1") or len(data) != TURN_INPUT + TURN_TILES * RGB_BYTES:
        raise ValueError("Invalid Gen6 turn fixture")
    geometry, rgb = data[:TURN_INPUT], data[TURN_INPUT:]
    frames = []
    for start in range(8, TURN_INPUT, 320):
        faces = [list(f) for f in struct.iter_unpack("<8H", geometry[start:start + 320])]
        check_faces(faces)
        frames.append(faces)
    out, manifest = run_worker(workspace, geometry, cancel)
    line = re.fullmatch(rb"gen6 turn=([0-9a-f]{2560})\r?\n", out)
    if not line:
        raise ValueError("Missing or invalid Gen6 turn output")
    masks = [int(line[1][i:i + 5], 16) for i in range(0, 2560, 5)]
    plans = []
    for n, mask in enumerate(masks):
        if cancel():
            raise ValueError("Gen6 turn cancelled")
        pose, tile = divmod(n, 4)
        faces = frames[pose]
        expected, winners = raster(tile, faces)
        if not mask or winners & ~mask:
            raise ValueError(f"Invalid visibility at pose {pose} tile {tile}")
        if expected != rgb[n * RGB_BYTES:(n + 1) * RGB_BYTES]:
            raise ValueError(f"SoftGL mismatch at pose {pose} tile {tile}")
        kept = [face for i, face in enumerate(faces) if mask & (1 << i)]
        plans.append(({"tile": tile, "faces": kept}, expected))
    info = {"masks": masks, "kept": sum(m.bit_count() for m in masks),
            "geometry_sha256": hashlib.sha256(geometry).hexdigest(),
            "rgb_sha256": hashlib.sha256(rgb).hexdigest(),
            "dll_sha256": workspace.gen6[1].hex(), "snapshot": manifest["snapshot"]}
    return plans, info, manifest


def render_tile(link, data, expected=None):
    tile, faces = data["tile"], data["faces"]
    if not faces:
        raise ValueError("Empty tile. No GPU submission.")
    raw = link.request(b"T", packed_tile(data))
    if len(raw) != 3096:
        raise ValueError("Incomplete tile")
    hz, ticks, sequence, scene = struct.unpack_from("<QQII", raw)
    if not hz or not ticks or not 0 < sequence < (1 << 28) or scene != 4:
        raise ValueError("Invalid tile metadata")
    rgb = raw[24:]
    if expected is None:
        expected = reference(tile, faces)
    if rgb != expected:
        pixel = next(i for i, pair in enumerate(zip(rgb, expected)) if pair[0] != pair[1]) // 3
        pos = pixel * 3
        raise ValueError(f"Tile {tile} differs at pixel {pixel:#x}, "
                         f"expected {expected[pos:pos+3].hex()}, got {rgb[pos:pos+3].hex()}")
    return dict(data, frequency=hz, ticks=ticks, sequence=sequence,
                sha256=hashlib.sha256(rgb).hexdigest()), rgb


class TurnError(ValueError):
    """Keep the original compacted input for an isolated follow-up test."""
    def __init__(self, pose, data, error):
        reason = "unavailable" if isinstance(error, GuestError) and error.code in (50, 87) else "failed"
        super().__init__(f"GPU {reason} at pose {pose} tile {data['tile']} ({error})")
        self.data = data
        self.pose = pose


def render_turn(link, plans, cancel, collect):
    if len(plans) != TURN_TILES:
        raise ValueError("Incomplete Gen6 turn")
    sheet = bytearray(1024 * 512 * 3)
    timings = []
    hz = None
    for n, (data, expected) in enumerate(plans):
        pose, tile = divmod(n, 4)
        if cancel():
            raise ValueError("Gen6 turn cancelled")
        collect()
        try:
            report, rgb = render_tile(link, data, expected)
            if timings and (hz != report["frequency"] or report["sequence"] <= timings[-1][0]):
                raise ValueError("Invalid GPU clock or sequence")
        except (ValueError, GuestError) as error:
            raise TurnError(pose, data, error) from error
        hz = report["frequency"]
        timings.append([report["sequence"], report["ticks"]])
        x = (pose % 16) * 64 + (tile % 2) * 32
        y = (pose // 16) * 64 + (tile // 2) * 32
        for row in range(32):
            offset = ((y + row) * 1024 + x) * 3
            sheet[offset:offset + 96] = rgb[row * 96:row * 96 + 96]
    median = statistics.median(ticks for _, ticks in timings) * 1000 / hz
    return {"frequency": hz, "sequence_ticks": timings, "median_tile_ms": median}, bytes(sheet)
