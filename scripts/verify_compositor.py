"""Measure a 1024x768 desktop ISO with QEMU on Linux, WSL or Windows."""
import argparse
from contextlib import ExitStack
import difflib
import json
import os
from pathlib import Path
import re
import socket
import statistics
import subprocess
import sys
import tempfile
import time


def desktop_header(image):
    """Validate the QEMU P6 header and leave the file at the first pixel."""
    header = b"P6\n1024 768\n255\n"
    size = 1024 * 768 * 3
    if (image.read(len(header)) != header or
            os.fstat(image.fileno()).st_size != len(header) + size):
        raise RuntimeError("Expected a complete 1024x768 RGB scanout")
    return size


def desktop_rgb(screen):
    with screen.open("rb") as image:
        size = desktop_header(image)
        data = image.read()
    if len(data) != size:
        raise RuntimeError("Unexpected RGB screenshot length")
    return data


def request(stream, command, **arguments):
    stream.write(json.dumps({"execute": command, "arguments": arguments}).encode() + b"\n")
    while True:
        reply = json.loads(stream.readline())
        if "error" in reply:
            raise RuntimeError(reply["error"])
        if "return" in reply:
            return reply["return"]


def measure_cpu(pid, name, action):
    def sample():
        fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        return int(fields[11]) + int(fields[12]), time.monotonic()

    before, start = sample()
    action()
    after, end = sample()
    seconds = (after - before) / os.sysconf("SC_CLK_TCK")
    print(f"{name} {100 * seconds / (end - start):.1f}% of one core", flush=True)


def resize(vm, stream, directory):
    """Measure visible catch-up after a USB corner drag, independent of tracing."""
    serial = directory / "serial.log"
    screen = directory / "resize.ppm"

    def send(command, delay=0):
        result = request(stream, "human-monitor-command", **{"command-line": command})
        if result:
            raise RuntimeError(result)
        if delay:
            time.sleep(delay)

    def edge():
        request(stream, "screendump", filename=str(screen))
        # Read the right and bottom borders away from the mouse cursor.
        data = desktop_rgb(screen)
        border = bytes.fromhex("808080 404040 3a6ea5")
        row = data[300*3072:301*3072]
        column = b"".join(data[y*3072+1200:y*3072+1203] for y in range(768))
        right, bottom = row.rfind(border), column.rfind(border)
        # A partial redraw can hide a border. Only accept whole RGB pixels.
        if right < 0 or bottom < 0 or right % 3 or bottom % 3:
            return None
        return (right // 3 + 2, bottom // 3 + 2)

    def settle(target):
        start = time.monotonic()
        while True:
            position = edge()
            if position == target:
                return (time.monotonic() - start) * 1000
            if time.monotonic() - start > 20:
                raise RuntimeError(f"Expected border {target}, got {position}")
            time.sleep(0.01)

    deadline = time.monotonic() + 90
    while "compositor present pid=" not in serial.read_text(errors="replace"):
        if vm.poll() is not None or time.monotonic() > deadline:
            raise RuntimeError("Desktop did not start")
        time.sleep(0.1)
    time.sleep(1)
    # From center to My Computer. Large USB deltas use 2x pointer gain.
    for dx, dy in [(-75, -75), (-75, -75), (-75, -25), (-8, 0)]:
        send(f"mouse_move {dx} {dy}", 0.1)
    for _ in range(2):
        send("mouse_button 1", 0.055)
        send("mouse_button 0", 0.075)
    settle((735, 520))
    time.sleep(0.5)
    for dx, dy in [(75, 75)] * 3 + [(75, 17), (43, 0)]:
        send(f"mouse_move {dx} {dy}", 0.1)

    for sign, target in [(1, (825, 610)), (-1, (735, 520))]:
        send("mouse_button 1", 0.15)
        start = time.monotonic()
        for step in range(90):
            send(f"mouse_move {sign} {sign}", 0.008)
            if step == 44:
                middle = edge()
                if middle is None:
                    raise RuntimeError("Missing window border in mid-drag screenshot")
        send("mouse_button 0")
        duration = time.monotonic() - start
        lag = settle(target)
        print(f"Resize to {target}, mid-drag {middle}, input {duration:.3f}s, "
              f"release to visible border {lag:.1f} ms", flush=True)
        time.sleep(0.4)

    # Measure sustained live sizing with one outstanding input at a time.
    # This includes the cost of checking both visible edges via QMP.
    send("mouse_button 1", 0.15)
    started = time.monotonic()
    delta = 0
    for step in [1] * 16 + [-1] * 16:
        send(f"mouse_move {step} {step}")
        delta += step
        settle((735 + delta, 520 + delta))
    print(f"32 live border updates in {time.monotonic() - started:.3f}s", flush=True)
    send("mouse_move 25 25")
    settle((785, 570))
    send("sendkey esc 75", 0.12)
    send("mouse_button 0")
    settle((735, 520))
    time.sleep(0.3)
    log = serial.read_text(errors="replace")
    if edge() != (735, 520) or any(t in log for t in ("input refused", "compositor detached", "panic")):
        raise RuntimeError("Resize did not finish cleanly")
    print("Escape restored the original window", flush=True)


def exercise(vm, stream, directory):
    serial = directory / "serial.log"
    screen = directory / "screen.ppm"

    def wait_for(marker):
        deadline = time.monotonic() + 90
        while vm.poll() is None and time.monotonic() < deadline:
            if marker in serial.read_text(errors="replace"):
                return
            time.sleep(0.1)
        raise RuntimeError(f"guest failed to reach {marker}")

    def send(command, delay=0):
        result = request(stream, "human-monitor-command", **{"command-line": command})
        if result:
            raise RuntimeError(result)
        if delay:
            time.sleep(delay)

    def edge(x):
        request(stream, "screendump", filename=str(screen))
        with screen.open("rb") as image:
            # Keep full-frame reads out of the repaint timing loop.
            desktop_header(image)
            image.seek((558 * 1024 + x) * 3, 1)
            return image.read(12)

    def typing():
        for _ in range(12):
            send("sendkey a 90", 0.21)
            send("sendkey backspace 90", 0.21)

    def drag(sign):
        for _ in range(20):
            send(f"mouse_move {sign * 10} {-sign * 6}", 0.1)

    wait_for("desktop process ready; handing off display")
    time.sleep(3)
    measure_cpu(vm.pid, "idle", lambda: time.sleep(20))
    send("sendkey meta_l-r 90", 0.35)
    wait_for("desktop PE role=1")
    time.sleep(3)
    measure_cpu(vm.pid, "typing", typing)
    # From the center of the initial desktop to the Run title bar.
    for dx, dy in [(-100, 50)] * 4 + [(-12, -19)]:
        send(f"mouse_move {dx} {dy}", 0.23)
    send("mouse_button 1", 0.25)
    measure_cpu(vm.pid, "drag out", lambda: drag(1))
    time.sleep(1)
    measure_cpu(vm.pid, "drag back", lambda: drag(-1))
    time.sleep(1)
    send("mouse_button 0", 0.8)
    send("mouse_button 1", 0.25)

    border = bytes.fromhex("ffffff d4d0c8 d4d0c8 0a246a")
    x = 10
    samples = []
    for step in [10] * 20 + [-10] * 20:
        if edge(x) != border or edge(x + step) == border:
            raise RuntimeError(f"unexpected Run window border at x={x}")
        start = time.monotonic()
        send(f"mouse_move {step} 0")
        x += step
        while edge(x) != border:
            if time.monotonic() - start > 2:
                raise RuntimeError(f"missing repaint at x={x}")
        samples.append(1000 * (time.monotonic() - start))
        time.sleep(0.07)
    send("mouse_button 0", 0.25)
    send("sendkey esc 90", 1)
    log = serial.read_text(errors="replace")
    found = re.search(r"compositor present pid=(\d+)", log)
    if not found or "compositor detached" in log or "panic" in log:
        raise RuntimeError("compositor did not survive the workload")
    if "VM allocated pid=" in log:
        allocations = re.findall(
            rf"VM allocated pid={found[1]} base=\S+ bytes=(\d+) reserve=\w+ commit=true", log
        )
        if not allocations:
            raise RuntimeError("missing private allocation records")
        print(f"private buffer commits {sum(map(int, allocations))} bytes")
    else:
        print("private buffer commits not recorded, image built without --trace-vm")
    print(f"40 input-to-capture samples, median {statistics.median(samples):.2f} ms, "
          f"nearest-rank p95 {sorted(samples)[37]:.2f} ms")


def filtered_tile(col, line):
    # Wrapped half-LOD draw. Each fine tap contributes its parent texel
    # at the coarse level, including repeated taps at coarse centers.
    red = green = blue = 0
    for x in (col-2, col-1):
        for y in (line, line+1):
            u, v = x % 8, y % 4
            red += 32+24*u + 224-48*(u//2)
            green += 32+48*v + 224-64*(v//2)
            blue += 32+24*(u^v) + 224-48*((u//2) ^ (v//2))
    return bytes((red//16, green//8, blue//8))


def draw_capture(path, name):
    return path.with_name(f"{path.stem}-{name}.png")


def check_virgl_draw(log, vertices):
    draw = re.search(r"VirGL application draw vertices=(\d+) color and depth fenced", log)
    if not draw or int(draw[1]) != vertices:
        raise RuntimeError(f"Unexpected first VirGL draw: {draw}")
    print("Verified fenced VirGL readback, vertices", int(draw[1]))


# Serial records use positional fields for the highest-rate events.
# Keep the raw file intact for byte-offset correlation with host samples.
PIPELINE_V1 = """
ms queued displayed batches deferred chains peak_words waits allocated parked reused trimmed
cached peak_cached uploads restores retries blocked resident peak_resident peak_sealed
desktop_transfers desktop_overlaps desktop_waits desktop_async async_reads earlier_reads paired
vertex_pairs paired_retired reversed shared_flushes saved_flushes scene_reads scene_batches
flush_batches flush_reads idle_hints writes clears after_display protected_swaps pending_swaps
auxiliary free_pages peak_streams peak_stream_bytes stream_hits stream_zeroed stream_denied
""".split()
PIPELINE_V2 = PIPELINE_V1 + ["dispatches", "grouped"]
STREAM_V1 = {
    "queued": "pid={} id={} source={} words={}",
    "read": "pid={} id={} words={}",
    "draw": "pid={} id={} vertices={} surface={} positions={} indices={} width={} storage={} texture={} reads={}",
    "image": ("pid={} id={} first={} size={}x{} target={} texture={} queue={} reads={} "
              "at={},{} pitch={} bgra={}"),
}


def packed_fields(body):
    """Printable five-bit groups, low bits first. Check each line independently."""
    if len(body) < 3 or body[-1] != "!":
        raise RuntimeError("Truncated packed VirGL event")
    values = []
    total = shift = value = 0
    for char in body[:-2]:
        digit = ord(char) - 48
        if not 0 <= digit < 64 or (shift == 60 and digit >= 16):
            raise RuntimeError("Invalid packed VirGL digit")
        total += digit + 1
        value |= (digit & 31) << shift
        if digit & 32:
            shift += 5
        else:
            if shift and digit == 0:
                raise RuntimeError("Redundant packed VirGL digit")
            values.append(value)
            shift = value = 0
    if shift or ord(body[-2]) != 34 + total % 89:
        raise RuntimeError("Damaged packed VirGL event")
    return values


def packed_event(match):
    kind, body = match.groups()
    values = packed_fields(body)
    if kind == "s" and len(values) == 6:
        return "deados: VirGL surface draw pid={} source={} surface={} size={}x{} queued reads={}".format(*values)
    if kind == "f" and len(values) == 7:
        return "deados: VirGL frame client={}x{} at {},{} fenced pid={} surface={} reads={}".format(*values)
    names = {"q": "queued", "d": "draw", "i": "image", "r": "read"}
    if kind not in names:
        raise RuntimeError("Malformed packed VirGL event")
    if kind == "i":
        modes = ("deferred", "idle", "drained")
        if len(values) < 8 or values[7] >= len(modes):
            raise RuntimeError("Invalid scheduling field in packed image")
        values[7] = modes[values[7]]
    # Let the shared stream parser enforce the exact field counts.
    return f"deados: VirGL stream1 {names[kind]} " + " ".join(map(str, values))


def expand_graphics_trace(data):
    """Expand before comparing event positions. Never mix raw and expanded offsets."""
    # Keep every event on its own line. Preserve field order and the
    # raw serial offsets used for host sampling. A terminator catches
    # loss of even the last digits of the final field.
    if "@vg3" in data:
        data = re.sub(r"^@vg3([qdirsf])([^\r\n]*)", packed_event, data, flags=re.MULTILINE)
    if "@vg" in data:
        names = {"q": "queued", "d": "draw", "i": "image", "r": "read"}
        data = re.sub(r"^@vg2([qdir]) ([^\r\n!]*)!(?=\r?$)",
                      lambda m: f"deados: VirGL stream1 {names[m[1]]} {m[2]}", data, flags=re.MULTILINE)
        if "@vg" in data:
            raise RuntimeError("Unknown or incomplete short VirGL event")

    def expand(match):
        prefix, body = match.groups()
        if prefix == "stream1":
            kind, *values = body.split(" ")
            template = STREAM_V1.get(kind)
            if not template or len(values) != template.count("{}"):
                raise RuntimeError("Unknown or incomplete stream1 event")
            for i, value in enumerate(values):
                if kind == "image" and i == 7:
                    if value not in ("deferred", "idle", "drained"):
                        raise RuntimeError("Unknown image scheduling mode")
                elif not re.fullmatch(r"[0-9]+", value):
                    raise RuntimeError("Malformed stream1 event")
            return f"deados: VirGL stream {kind} " + template.format(*values)
        if body.startswith("ms="):
            return match[0]  # Legacy named counters.
        if body.startswith("v3 "):
            if len(values := packed_fields(body[3:])) != len(PIPELINE_V2):
                raise RuntimeError("Wrong packed pipeline field count")
            return f"deados: VirGL {prefix} " + " ".join(f"{k}={v}" for k, v in zip(PIPELINE_V2, values))
        version, *values = body.split(" ")
        keys = {"v1": PIPELINE_V1, "v2": PIPELINE_V2}.get(version)
        if (not keys or len(values) != len(keys)
                or not all(re.fullmatch(r"[0-9]+", v) for v in values)):
            raise RuntimeError("Unknown or incomplete pipeline counters")
        fields = " ".join(f"{k}={v}" for k, v in zip(keys, values))
        return f"deados: VirGL {prefix} {fields}"

    expanded = re.sub(r"^deados: VirGL (stream1|pipeline pid=[0-9]+) ([^\r\n]*)", expand, data, flags=re.MULTILINE)
    # A truncated prefix must not hide a read from the legacy verifier.
    if re.search(r"VirGL stream[0-9]", expanded):
        raise RuntimeError("Unknown or incomplete compact stream record")
    return expanded


def stream_events(data, pid):
    return list(re.finditer(
        rf"VirGL stream (queued|draw|read) pid={pid} id=(\d+) "
        r"([^\r\n]+?)(?: surface=(\d+) positions=(\d+) indices=(\d+) width=(\d+) storage=(\d+) texture=(\d+) reads=(\d+))?\r?$",
        data, re.MULTILINE))


def verify_rectangle_stream(data, pid, virgl, *, generations=False):
    events = stream_events(data, pid)
    marker = f"VirGL stream image pid={pid} "
    if not virgl:
        if events or marker in data:
            raise RuntimeError("Unexpected rectangle stream on standard VGA")
        return
    jobs = 3 if generations else 1
    ids = [e[2] for e in events]
    if (len(events) != jobs or "0" in ids or len(set(ids)) != jobs
            or any(e[1] != "queued" for e in events)):
        raise RuntimeError(f"Expected {jobs} distinct dispatches and no stream reads")
    sources = ["0", ids[0], "0"] if generations else ["0"]
    for event, src in zip(events, sources):
        if event[3] != f"source={src} words=512":
            raise RuntimeError("Incorrect rectangle dispatch dependency")
    writes = list(re.finditer(
        rf"{marker}id=(\d+) first=(\d+) size=(\d+x\d+) target=(\d+) texture=(\d+) "
        r"queue=(?:deferred|idle) reads=0 at=(\d+,\d+) pitch=(\d+) bgra=([01])\r?$",
        data, re.MULTILINE))
    if len(writes) != jobs + 1 or data.count(marker) != jobs + 1:
        raise RuntimeError("Missing or blocking rectangle texture write")
    texture = writes[0][5]
    expected = [
        (ids[0], "257", "4x2", "0", texture, "0,0", "4", "0"),
        (ids[0], "13", "4x1", texture, texture, "0,1", "4", "0")]
    if generations:
        expected += [
            (ids[1], "30", "2x1", texture, texture, "0,1", "2", "1"),
            (ids[2], "23", "1x1", texture, texture, "3,1", "1", "0")]
    actual = [w.groups() for w in writes]
    if not 0 < int(texture) < 1 << 31 or actual != expected:
        raise RuntimeError(f"Unexpected rectangle texture generations {actual}")
    if events[0].end() > writes[0].start() or any(
            not writes[i].end() <= events[i].start() < writes[i + 1].start()
            for i in range(1, jobs)):
        raise RuntimeError("Unordered rectangle dispatch and image writes")
    print("Verified resident rectangle definition and row update without intermediate reads")


def verify_worker(data, pid, primary):
    workers = re.findall(r'debug A pid=(\d+) "GPU worker ready"', data)
    retired = list(re.finditer(rf'debug A pid={pid} "worker_retired=1\\n"', data))
    active = 1 + int(f'debug A pid={pid} "second_worker_words=1\\n"' in data)
    if (len(workers) != active + len(retired) or str(pid) in workers
            or len(set(workers)) != len(workers)):
        raise RuntimeError("Missing or repeated independent compute worker")
    displays = list(re.finditer(rf"VirGL frame client=64x64 at 200,200 fenced pid={pid} ", data))
    if len(displays) < 2:
        raise RuntimeError("Missing display interval")
    seen = {"0", *(e[2] for e in primary)}
    previous = 0
    progress = {}
    for i, worker in enumerate(workers):
        jobs = stream_events(data, worker)
        exited = data.find(f"desktop process exited pid={worker} status=0 mappings_retired=true")
        if (not jobs or len(jobs) % 4 or exited < jobs[-1].end() or jobs[0].start() < previous):
            raise RuntimeError("Missing worker output or clean worker teardown")
        if i < len(retired):
            if not exited < retired[i].start() < displays[0].start():
                raise RuntimeError("Worker teardown did not precede the next launch")
            previous = retired[i].end()
        elif (exited <= displays[-1].end() or
              not any(displays[0].start() < e.start() < displays[-1].start()
                      for e in jobs if e[1] == "queued")):
            raise RuntimeError("Missing overlapping GPU work")
        for start in range(0, len(jobs), 4):
            source = "0"
            for e in jobs[start:start + 3]:
                if e[1] != "queued" or e[2] in seen or e[3] != f"source={source} words=2048":
                    raise RuntimeError("Invalid compute worker dependency or shared generation")
                source = e[2]
                seen.add(source)
            e = jobs[start + 3]
            if (e[1], e[2], e[3]) != ("read", source, "words=2048"):
                raise RuntimeError("Invalid compute worker readback")
        print(f"Verified worker PID {worker}, {len(jobs) // 4} chains and clean process exit")
        if i >= len(retired):
            progress[worker] = worker_progress(displays, [e.start() for e in jobs[3::4]])
    return progress, len(workers)


def worker_progress(displays, reads):
    # Count completed reads separately for each active process. A busy
    # peer must not hide a starved worker. Exclude setup and teardown.
    i = completed = gap = longest = 0
    for before, after in zip(displays, displays[1:]):
        while i < len(reads) and reads[i] < before.end():
            i += 1
        start = i
        while i < len(reads) and reads[i] < after.start():
            i += 1
        completed += i - start
        gap = gap + 1 if i == start else 0
        longest = max(longest, gap)
    return dict(chains=len(reads), interval_reads=completed, max_empty_intervals=longest)


def packet_counters(metrics):
    keys = ("paired", "paired_retired", "reversed")
    if any("vertex_pairs" in m for m in metrics):
        keys += ("vertex_pairs",)
    if not any(k in m for m in metrics for k in keys):
        if any("dispatches" in m or "grouped" in m for m in metrics):
            raise RuntimeError("Missing simultaneous 3D counters")
        return ()  # Pre-pairing kernels.
    for m in metrics:
        if (any(k not in m for k in keys)
                or not 0 <= m["reversed"] <= m["paired_retired"] <= m["paired"] <= m["batches"] // 2
                or m["paired"] - m["paired_retired"] > 1
                or m.get("vertex_pairs", 0) > m["paired"]
                or m["paired"] and m["chains"] != 2):
            raise RuntimeError("Invalid simultaneous 3D packet counts")
    for a, b in zip(metrics, metrics[1:]):
        if (b["reversed"] - a["reversed"] > b["paired_retired"] - a["paired_retired"]
                or b.get("vertex_pairs", 0) - a.get("vertex_pairs", 0) > b["paired"] - a["paired"]
                or b["paired"] - a["paired"] > b["batches"] - a["batches"]):
            raise RuntimeError("Unaccounted simultaneous 3D packets")
    if any("dispatches" in m or "grouped" in m for m in metrics):
        keys += ("dispatches", "grouped")
        for m in metrics:
            if ("grouped" not in m or "dispatches" not in m
                    or not 0 <= m["grouped"] <= min(m["deferred"], max(0, m["dispatches"] - 1))):
                raise RuntimeError("Invalid grouped dispatch counters")
        for a, b in zip(metrics, metrics[1:]):
            if b["grouped"] - a["grouped"] > min(b[k] - a[k] for k in ("deferred", "dispatches")):
                raise RuntimeError("Grouped dispatches exceed newly deferred work")
    return keys


def frame_timings(data, pid, frames):
    times = {}
    kinds = ("frame", "swap")
    if re.search(rf'debug A pid={pid} "(?:GL (?:gap|draw) |phase_timing=)', data):
        if data.count(f'debug A pid={pid} "phase_timing=1\\n"') != 1:
            raise RuntimeError("Missing or repeated phase timing confirmation")
        kinds += ("draw", "gap")
    for kind in kinds:
        reports = re.findall(rf'debug A pid={pid} "GL {kind} +us ((?:[0-9a-f]{{8}} ){{4}})"', data)
        if len(reports) != 1:
            raise RuntimeError(f"Missing or repeated {kind} timing")
        n, median, high, peak = (int(value, 16) for value in reports[0].split())
        if n != frames - 1 or not median <= high <= peak:
            raise RuntimeError(f"Invalid {kind} timing {reports}")
        times[kind + "_us"] = dict(p50=median, p95=high, p100=peak)
    if times["frame_us"]["p100"] == 0:
        raise RuntimeError("No elapsed frame time")
    for phase in ("swap_us", "draw_us"):
        if any(value > times["frame_us"][key] for key, value in times.get(phase, {}).items()):
            raise RuntimeError(f"{phase} exceeds total frame time")
    print("Guest timings in microseconds", times)
    return times


def verify_stream_overwrites(events):
    if len(events) != 50:
        raise RuntimeError(f"Expected 49 resident generations and one final read, got {len(events)} events")
    original = events[0][1]
    if events[0] != ("queued", original, "source=0 words=2048") or original == "0":
        raise RuntimeError("Missing initial overwrite dispatch")
    seen = {original, "0"}
    for i, row in enumerate(events[1:-1], 1):
        previous = events[i-1][1]
        edit = "patch=23+3" if i % 2 else f"copy=1001+3 donor={previous}+23"
        if row[1] in seen or row != ("queued", row[1], f"source={previous} words=2048 first=0 {edit}"):
            raise RuntimeError(f"Unexpected repeated edit {i} {row}")
        seen.add(row[1])
    if events[-1] != ("read", events[-2][1], "words=2048"):
        raise RuntimeError("Missing final overwrite consumer")


def verify_stream_growth(events):
    sizes = [2048 * n for n in (1, 2, 4, 8, 12, 16, 24, 32)]
    if len(events) != 2 * len(sizes):
        raise RuntimeError("Missing growing dispatches or unexpected transfers")
    seen = {"0"}
    for size, queued, read in zip(sizes, events[::2], events[1::2]):
        generation = queued[1]
        if (generation in seen or queued != ("queued", generation, f"source=0 words={size}")
                or read != ("read", generation, f"words={size}")):
            raise RuntimeError(f"Incorrect growing dispatch dependency {queued}, {read}")
        seen.add(generation)


def verify_resident(data, pid, events, gl, textured=False, frames=6):
    """Match all transfers between the probe markers, including unrelated early reads."""
    def between(begin, end):
        start = data.find(f'debug A pid={pid} "{begin}=1\\n"')
        stop = data.find(f'debug A pid={pid} "{end}=1\\n"', start)
        if start < 0 or stop <= start:
            raise RuntimeError(f"Missing resident test markers {begin} and {end}")
        return [e for e in events if start < e.start() < stop]

    def sequence(items):
        return [(e[1], e[2], e[3]) for e in items]

    if not textured:
        tests = ([("variable_shift_program", "variable_shift_words", 512),
                  ("subtract_program", "subtract_words", 512),
                  ("select_program", "select_words", 512),
                  ("choose_program", "choose_words", 512),
                  ("invert_program", "invert_words", 512),
                  ("compare_program", "compare_words", 512)] if gl else
                 [("chain_shift", "chain_shift_words", 504), ("chain_signed", "chain_signed_words", 504),
                  ("chain_subtract", "chain_subtract_words", 504),
                  ("chain_invert", "chain_invert_words", 504),
                  ("chain_select", "chain_select_words", 504),
                  ("chain_choose", "chain_choose_words", 504),
                  ("chain_less", "chain_less_words", 504), ("chain_ge", "chain_ge_words", 504)])
        for begin, end, size in tests:
            if f'debug A pid={pid} "{begin}=' not in data and f'debug A pid={pid} "{end}=' not in data:
                continue
            pair = sequence(between(begin, end))
            if len(pair) != 3:
                raise RuntimeError(f"Missing paired dispatches for {begin} {pair}")
            first, final = pair[0][1], pair[1][1]
            # FXC places the negated t1 first for subtraction.
            a, b = ("0", first) if begin == "chain_subtract" else (first, "0")
            if len({"0", first, final}) != 3 or pair != [
                    ("queued", first, f"source=0 words={size} first=0 second=0+0"),
                    ("queued", final, f"source={a} words={size} first=0 second={b}+0"),
                    ("read", final, f"words={size}")]:
                raise RuntimeError(f"Unexpected dependency for {begin} {pair}")
            print(f"Verified {begin}, two {size}-word paired dispatches with one final read")

    if not gl and not textured:
        chain = sequence(between("chain_resources", "chain_words"))
        if (len(between("chain_resources", "chain_event")) != 5
                or len(between("chain_event", "chain_words")) != 2 or len(chain) != 7):
            raise RuntimeError(f"Missing structured compute chain {chain}")
        a, edit, merged, b, c = [job[1] for job in chain[:5]]
        if len({"0", a, edit, merged, b, c}) != 6 or chain != [
                ("queued", a, "source=0 words=528"),
                ("queued", edit, f"source={a} words=504 first=17 patch=490+5"),
                ("queued", merged, f"source={edit} words=504 first=0 copy=493+5 donor={a}+12"),
                ("queued", b, f"source={a} words=528"),
                ("queued", c, f"source={merged} words=504"),
                ("read", b, "words=528"),
                ("read", c, "words=17 first=487")]:
            raise RuntimeError(f"Unexpected structured compute chain {chain}")
        print("Verified VirGL shared generation, whole and patched slice dispatches, zero intermediate reads")
        if f'debug A pid={pid} "chain_views=' in data or f'debug A pid={pid} "chain_view_words=' in data:
            views = sequence(between("chain_views", "chain_view_words"))
            if len(views) != 2:
                raise RuntimeError(f"Missing structured view operations {views}")
            y = views[0][1]
            if len({"0", a, edit, merged, b, c, y}) != 7 or views != [
                    ("queued", y, f"source={a} words=528 first=0 copy=11+504 donor={a}+17 transformed"),
                    ("read", y, "words=528")]:
                raise RuntimeError(f"Unexpected structured view dependency {views}")
            print("Verified nonzero structured input and output offsets, no intermediate reads")
            if f'debug A pid={pid} "chain_guard' in data:
                guard = sequence(between("chain_guard", "chain_guard_words"))
                if len(guard) != 2:
                    raise RuntimeError(f"Missing guarded structured view operations {guard}")
                z = guard[0][1]
                if z in {"0", a, edit, merged, b, c, y} or guard != [
                        ("queued", z, f"source={a} words=528 first=0 copy=11+481 donor={a}+17 transformed"),
                        ("read", z, "words=528")]:
                    raise RuntimeError(f"Unexpected guarded structured view dependency {guard}")
                print("Verified 37 by 13 active lanes in one resident transform")
                if f'debug A pid={pid} "chain_pair' in data:
                    pair = sequence(between("chain_pair", "chain_pair_words"))
                    if len(pair) != 2:
                        raise RuntimeError(f"Missing paired structured view operations {pair}")
                    joined = pair[0][1]
                    if joined in {"0", a, edit, merged, b, c, y, z} or pair != [
                            ("queued", joined, f"source={merged} words=504 first=0 second={a}+17"),
                            ("read", joined, "words=504")]:
                        raise RuntimeError(f"Unexpected paired structured view dependency {pair}")
                    print("Verified 504 paired structured words with one final read")
                    seen = {"0", a, edit, merged, b, c, y, z, joined}
                    previous = "chain_pair_words"
                    if f'debug A pid={pid} "chain_pair_view_words=' in data:
                        partial = sequence(between(previous, "chain_pair_view_words"))
                        if len(partial) != 2:
                            raise RuntimeError(f"Missing paired UAV transform {partial}")
                        new = partial[0][1]
                        if new in seen or partial != [
                                ("queued", new, f"source={a} words=528 first=0 copy=11+504 donor={merged}+0 second={a}+17 transformed"),
                                ("read", new, "words=528")]:
                            raise RuntimeError(f"Unexpected paired UAV dependency {partial}")
                        seen.add(new)
                        previous = "chain_pair_view_words"
                        print("Verified 504 paired words in a 528-word UAV with one final read")
                    if f'debug A pid={pid} "chain_upload_words=' in data:
                        mixed = sequence(between(previous, "chain_upload_words"))
                        if len(mixed) != 6:
                            raise RuntimeError(f"Missing mixed structured operations {mixed}")
                        j, k, l, m = (item[1] for item in mixed[:4])
                        if len({j, k, l, m} - seen) != 4 or mixed != [
                                ("queued", j, "source=0 words=504 first=0 second=0+1"),
                                ("queued", k, f"source={j} words=504 first=0 second=0+0"),
                                ("queued", l, f"source=0 words=504 first=0 second={k}+0"),
                                ("queued", m, "source=0 words=504 first=0 second=0+0"),
                                ("read", m, "words=504"),
                                ("read", l, "words=504")]:
                            raise RuntimeError(f"Unexpected mixed structured dependency {mixed}")
                        print("Verified four mixed structured dispatches and two final branches")

    if gl:
        if f'debug A pid={pid} "pair_edit' in data:
            partial = sequence(between("pair_edit", "pair_edit_words"))
            if len(partial) != 5:
                raise RuntimeError(f"Missing paired SSBO transform {partial}")
            left, right, old, new = (item[1] for item in partial[:4])
            if len({"0", left, right, old, new}) != 5 or partial != [
                    ("queued", left, "source=0 words=512"),
                    ("queued", right, "source=0 words=512"),
                    ("queued", old, "source=0 words=512"),
                    ("queued", new, f"source={old} words=512 first=0 copy=11+448 donor={left}+8 second={right}+24 transformed"),
                    ("read", new, "words=512")]:
                raise RuntimeError(f"Unexpected paired SSBO dependency {partial}")
            print("Verified 448 paired words in a 512-word SSBO with one final read")
        if f'debug A pid={pid} "view_programs=' in data or f'debug A pid={pid} "view_words=' in data:
            view = sequence(between("view_programs", "view_words"))
            if len(view) != 3:
                raise RuntimeError(f"Missing guarded compute transform {view}")
            old, new = view[0][1], view[1][1]
            if len({"0", old, new}) != 3 or view != [
                    ("queued", old, "source=0 words=512"),
                    ("queued", new, f"source={old} words=512 transform=67+277"),
                    ("read", new, "words=512")]:
                raise RuntimeError(f"Unexpected guarded compute dependency {view}")
            print("Verified 277 guarded lanes in one resident transform")
        if f'debug A pid={pid} "shift_program=' in data or f'debug A pid={pid} "shift_words=' in data:
            shift = sequence(between("shift_program", "shift_words"))
            if len(shift) != 3:
                raise RuntimeError(f"Missing disjoint buffer transform {shift}")
            old, new = shift[0][1], shift[1][1]
            if len({"0", old, new}) != 3 or shift != [
                    ("queued", old, "source=0 words=512"),
                    ("queued", new, f"source={old} words=512 first=0 copy=291+192 donor={old}+17 transformed"),
                    ("read", new, "words=512")]:
                raise RuntimeError(f"Unexpected disjoint buffer dependency {shift}")
            print("Verified disjoint in-buffer transform with no temporary result")
        if f'debug A pid={pid} "pair_views=' in data or f'debug A pid={pid} "pair_view_words=' in data:
            pair = sequence(between("pair_views", "pair_view_words"))
            if len(pair) != 4:
                raise RuntimeError(f"Missing paired storage operations {pair}")
            a, b, joined = (e[1] for e in pair[:3])
            if len({"0", a, b, joined}) != 4 or pair != [
                    ("queued", a, "source=0 words=512"),
                    ("queued", b, "source=0 words=512"),
                    ("queued", joined, f"source={a} words=443 first=17 second={b}+69"),
                    ("read", joined, "words=443")]:
                raise RuntimeError(f"Unexpected paired storage dependency {pair}")
            print("Verified 443 paired storage words with one final read")
        if f'debug A pid={pid} "pair_upload' in data:
            uploads = sequence(between("pair_uploads", "pair_upload_words"))
            if len(uploads) != 6:
                raise RuntimeError(f"Missing mixed storage operations {uploads}")
            a, b, c, d, joined = (e[1] for e in uploads[:5])
            if len({"0", a, b, c, d, joined}) != 6 or uploads != [
                    ("queued", a, "source=0 words=512 first=0 second=0+1"),
                    ("queued", b, f"source={a} words=512 first=0 second=0+0"),
                    ("queued", c, f"source=0 words=512 first=0 second={b}+0"),
                    ("queued", d, "source=0 words=512 first=0 second=0+0"),
                    ("queued", joined, f"source={d} words=512 first=0 second={c}+0"),
                    ("read", joined, "words=512")]:
                raise RuntimeError(f"Unexpected mixed storage dependency {uploads}")
            print("Verified five mixed storage dispatches with one final read")
        start = "stream_link"
        if f'debug A pid={pid} "growth_stress=1\\n"' in data:
            verify_stream_growth(sequence(between(start, "growth_stress")))
            start = "growth_stress"
            print("Verified eight growing streams with one final read each")
        if f'debug A pid={pid} "overwrite_stress=1\\n"' in data:
            verify_stream_overwrites(sequence(between(start, "overwrite_stress")))
            start = "overwrite_stress"
            print("Verified 24 repeated in-buffer edits and copies with one final read")
        if f'debug A pid={pid} "range_stress=1\\n"' in data:
            checks = between(start, "range_stress")
            if len(checks) != 64 * 5:
                raise RuntimeError(f"Incomplete compute range stress ({len(checks)} events)")
            seen = {"0"}
            for i in range(0, len(checks), 5):
                group = checks[i:i+5]
                a, b, c, d = (item[2] for item in group[:4])
                if len({a,b,c,d} - seen) != 4 or sequence(group) != [
                        ("queued", a, "source=0 words=65536"),
                        ("queued", b, f"source={a} words=65536 first=0 patch=544+3"),
                        ("queued", c, f"source={b} words=65536 first=0 copy=65533+3 donor={b}+544"),
                        ("queued", d, f"source={c} words=65536"),
                        ("read", d, "words=65536")]:
                    raise RuntimeError(f"Incorrect dependency in compute range stress {sequence(group)}")
                seen.update((a,b,c,d))
            print("Verified 64 compute range chains with one final CPU transfer each")
            start = "range_stress"
        items = between(start, "stream_indices")
        colors, positions, indices, width = 65536, 2048, 4096, "4"
        draws = [12, 6, 6, 6, 12] * frames
    else:
        prefix = "uv" if textured else "packed"
        items = between(prefix + "_resources", prefix + "_indices")
        colors, positions, indices, width = 16384, 128, 64, "2"
        draws = ([6, 12] if textured else []) + [6, 12, 3] * (2 if textured else 5)
    inputs = 6 if gl else 4
    if len(items) != inputs + 3 + len(draws):
        raise RuntimeError(f"Unexpected vertex submissions or CPU transfers {sequence(items)}")
    handles = [item[2] for item in items[:inputs]]
    a, b, p, index = handles[-4:]
    expected = [("queued", handles[0], f"source=0 words={colors}")]
    if gl:
        original, patch = handles[:2]
        expected.extend([
            ("queued", patch, f"source={original} words={colors} first=0 patch=544+3"),
            ("queued", a, f"source={patch} words={colors} first=0 copy=65533+3 donor={patch}+544")])
    expected.extend([("queued", b, f"source={a} words={colors}"),
                     ("queued", p, f"source=0 words={positions}"),
                     ("queued", index, f"source=0 words={indices}")])
    expected.extend(("draw", b, f"vertices={n}") for n in draws)
    expected.extend([("read", b, f"words={colors}"), ("read", p, f"words={positions}"),
                     ("read", index, f"words={indices}")])
    if len({"0", *handles}) != inputs + 1 or sequence(items) != expected:
        raise RuntimeError(f"Unexpected vertex data dependencies {sequence(items)}")
    commands = items[inputs:-3]
    for i, (draw, count) in enumerate(zip(commands, draws)):
        # A nonindexed culled triangle after each D3D pair also checks
        # switching back from the indexed shader on the retained target.
        source = ("0", "0") if count == 3 else (index, width)
        if not draw[4] or draw[5] != p or (draw[6], draw[7]) != source or draw[8] != "1":
            raise RuntimeError("Draw did not fetch its inputs directly from shader storage")
        if (draw[9] != "0") != (textured or (gl and i % 5 != 0)):
            raise RuntimeError("Unexpected texture binding on a resident draw")
    reads = commands[0][10]
    if any(draw[10] != reads for draw in commands):
        raise RuntimeError("Unexpected surface read between resident draws")
    path = data[items[0].start():items[-3].start()]
    if f"VirGL snapshot pid={pid} " in path:
        raise RuntimeError("Unexpected device snapshot during the resident pass")
    view = 1 << 31
    measurement = None
    if gl:
        metrics = []
        images, captures = set(), set()
        if path.count(f"VirGL stream image pid={pid} ") != 3 * frames:
            raise RuntimeError("Expected two full writes and one subimage per frame")
        if path.count(f"VirGL surface draw pid={pid} ") != frames:
            raise RuntimeError("Expected one capture pass per frame")
        for frame in range(frames):
            start = frame * 5
            group = commands[start:start + 5]
            target, image = group[0][4], group[1][9]
            if any(draw[4] != target for draw in group):
                raise RuntimeError("Texture draw lost the first draw's target")
            if image != group[2][9] or image != group[3][9] or image in images or not 0 < int(image) < view:
                raise RuntimeError("Expected a fresh texture name and one in-place overwrite")
            images.add(image)
            offsets = (257, 2001) if frame % 2 else (2001, 257)
            for i, offset in enumerate((*offsets, offsets[0] + 285)):
                stores = re.findall(
                    rf"VirGL stream image pid={pid} id=(\d+) first=(\d+) size=(\d+x\d+) "
                    r"target=(\d+) texture=(\d+) queue=(deferred|idle|drained) reads=(\d+) at=(\d+,\d+) pitch=(\d+) bgra=(\d+)",
                    data[group[i].end():group[i + 1].start()])
                old = image if i else "0"
                size, at = ("3x3", "23,7") if i == 2 else ("33x33", "0,0")
                pitch, bgra = ("5", "1") if i == 2 else ("33", "0")
                if (len(stores) != 1 or stores[0][:5] != (b, str(offset), size, old, image)
                        or stores[0][6:] != (reads, at, pitch, bgra) or stores[0][5] == "drained"):
                    raise RuntimeError(f"Unexpected compute-to-texture write {stores}")
            source = str(int(group[4][9]) ^ view)
            if not 0 < int(source) < view or source == target or source in captures:
                raise RuntimeError("Expected a fresh, distinct live surface view")
            captures.add(source)
            flips = re.findall(
                rf"VirGL surface draw pid={pid} source=(\d+) surface=(\d+) size=(\d+x\d+) queued reads=(\d+)",
                data[group[3].end():group[4].start()])
            if flips != [(target, source, "2x2", reads)]:
                raise RuntimeError(f"Unexpected GL capture pass {flips}")
            end = commands[start + 5].start() if frame + 1 < frames else items[-3].start()
            presented = data[group[4].end():end].replace("\r\n", "\n")
            fence = f"VirGL frame client=64x64 at 200,200 fenced pid={pid} surface={target} reads={reads}\n"
            if presented.count(fence) != 1:
                raise RuntimeError(f"Missing direct frame {frame + 1}")
            reports = re.findall(rf"VirGL pipeline pid={pid} ([^\n]+)", presented)
            if len(reports) != 1:
                raise RuntimeError("Missing pipeline counters")
            metrics.append({k: int(v) for k, v in re.findall(r"(\w+)=(\d+)", reports[0])})
        for marker in ("present", "front", "neighbor_pixels"):
            if f'debug A pid={pid} "{marker}=1\\n"' not in presented:
                raise RuntimeError(f"Missing {marker} check after the last swap")
        first, last = metrics[0], metrics[-1]
        if any(m["queued"] != m["displayed"] or m["displayed"] != first["displayed"] + i
               or m["displayed"] == 0 for i, m in enumerate(metrics)):
            raise RuntimeError(f"Unconfirmed display fence: {metrics}")
        if f"VirGL pool exit pid={pid} reclaimed=3 cached=0 resident=0" not in data:
            raise RuntimeError("The process did not return its retained surface and texture pool")
        for key in ("uploads", "writes", "allocated", "restores", "blocked", "resident", "peak_resident"):
            if any(m[key] != first[key] for m in metrics):
                raise RuntimeError(f"Unexpected {key} during steady state: {metrics}")
        if any(not (0 <= m["cached"] <= m["resident"] <= m["peak_resident"] <= 1 << 30)
               or m["resident"] == 0 for m in metrics):
            raise RuntimeError(f"Invalid frame budget {metrics}")
        if last["reused"] - first["reused"] != 2 * (frames - 1) or last["peak_cached"] > 16 << 20:
            raise RuntimeError(f"Unexpected image or surface reuse: {metrics}")
        intervals = sorted(b["ms"] - a["ms"] for a, b in zip(metrics, metrics[1:]))
        if intervals[0] < 0:
            raise RuntimeError("Display completion time went backwards")
        print(f"Verified {frames} direct frames, {2*frames} full compute writes, {frames} subimages, zero snapshots")
        percentiles = {f"p{p}": intervals[(p*len(intervals)-1)//100] for p in (50, 95, 100)}
        print("Guest display intervals in ms", percentiles)
        keys = ("ms", "batches", "deferred", "waits", "displayed", "allocated", "reused", "uploads", "restores",
                "retries", "desktop_transfers", "desktop_overlaps", "desktop_waits", "desktop_async", "async_reads",
                "writes", "clears", "after_display")
        if any("peak_streams" in m for m in metrics):
            keys += ("stream_hits", "stream_zeroed", "stream_denied")
            if any(not 1 <= m["peak_streams"] <= 12 or not 0 < m["peak_stream_bytes"] <= 4 << 20
                   or m["peak_stream_bytes"] % 2048 or m["stream_denied"] for m in metrics):
                raise RuntimeError("Invalid stream arena usage or refused allocation")
        if any("scene_batches" in m for m in metrics):
            keys += ("scene_batches",)
            if any(m["scene_batches"] > m["batches"] for m in metrics):
                raise RuntimeError("Overlapping batches exceed total batches")
        if any("earlier_reads" in m for m in metrics):
            keys += ("earlier_reads",)
            # At most one producer can be waiting at a frame boundary.
            if any(m["earlier_reads"] > m["async_reads"] + 1 for m in metrics):
                raise RuntimeError("Too many reads ahead of unrelated batches")
        if any("scene_reads" in m for m in metrics):
            keys += ("scene_reads",)
            if any(m["scene_reads"] > m["async_reads"] for m in metrics):
                raise RuntimeError("Overlapping reads exceed total reads")
        if any("flush_batches" in m or "flush_reads" in m for m in metrics):
            keys += ("flush_batches", "flush_reads")
            if any(m["flush_batches"] > m["batches"] or m["flush_reads"] > m["async_reads"] for m in metrics):
                raise RuntimeError("Flush overlap exceeds total transfers or batches")
        if any("idle_hints" in m for m in metrics):
            keys += ("idle_hints",)
        if any("protected_swaps" in m for m in metrics):
            keys += ("protected_swaps",)
            if any(m["protected_swaps"] > m["displayed"] for m in metrics):
                raise RuntimeError("Protected swaps exceed completed presentations")
        keys += packet_counters(metrics)
        if any("shared_flushes" in m or "saved_flushes" in m for m in metrics):
            keys += ("shared_flushes", "saved_flushes")
            if any(not 0 <= m["shared_flushes"] <= m["displayed"]
                   or not m["shared_flushes"] <= m["saved_flushes"] <= m["desktop_async"]
                   or bool(m["shared_flushes"]) != bool(m["saved_flushes"]) for m in metrics):
                raise RuntimeError("Invalid shared visibility counters")
        if any("pending_swaps" in m for m in metrics):
            keys += ("pending_swaps",)
            if any(m["protected_swaps"] + m["pending_swaps"] > m["displayed"] for m in metrics):
                raise RuntimeError("Simultaneous swaps exceed completed presentations")
        delta = {k: last[k] - first[k] for k in keys}
        if any(m["desktop_async"] > m["desktop_transfers"] for m in metrics):
            raise RuntimeError("Asynchronous transfers exceed all desktop transfers")
        if any(a[k] > b[k] for a, b in zip(metrics, metrics[1:]) for k in keys):
            raise RuntimeError("Pipeline counter went backwards")
        if delta["desktop_async"] == 0:
            raise RuntimeError("No asynchronous desktop publication between frames")
        fps = 1000 * (frames - 1) / delta["ms"] if delta["ms"] else None
        if fps is not None:
            print(f"Guest display throughput {fps:.2f} frames/s")
        peaks = {k: last[k] for k in ("chains", "peak_words", "peak_cached", "peak_resident", "peak_sealed")}
        if "peak_streams" in last:
            peaks.update(peak_streams=last["peak_streams"], peak_stream_bytes=last["peak_stream_bytes"])
        if any("auxiliary" in m for m in metrics):
            if any(m["auxiliary"] <= 0 or m["auxiliary"] % 4096 for m in metrics):
                raise RuntimeError("Invalid auxiliary graphics storage")
            peaks["auxiliary_bytes"] = max(m["auxiliary"] for m in metrics)
            peaks["minimum_free_pages"] = min(m["free_pages"] for m in metrics)
        print(f"VirGL steady state ({frames-1} frames)", delta, "peaks", peaks)
        measurement = dict(direct_frames=frames, guest_interval_ms=percentiles, guest_fps=fps,
                           steady_state=delta, peaks=peaks, initial=first, final=last)
        if f'debug A pid={pid} "frame_timing=1\\n"' in presented:
            measurement.update(frame_timings(presented, pid, frames))
        elif re.search(r'GL (?:frame|swap|gap|draw) +us |phase_timing=', data):
            raise RuntimeError("Unconfirmed timing results")
    else:
        if textured:
            target = commands[1][4]
            if (not 0 < int(commands[1][9]) < view or int(commands[2][9]) != view + int(target)
                    or commands[0][4] != target or commands[0][9] != commands[1][9]
                    or any(draw[4] == target for draw in commands[2:])):
                raise RuntimeError("Unexpected D3D11 render-to-texture pass")
            print("Verified live surface sampling with zero intermediate texture snapshots")
        if textured:
            commands = commands[-6:]
            if len({draw[9] for draw in commands}) != 1:
                raise RuntimeError("The redraw replaced an unchanged resident texture")
        groups = [commands[i:i + 3] for i in range(0, len(commands), 3)]
        targets = [group[0][4] for group in groups]
        if not textured:
            if len(set(targets)) != 2 or targets != [targets[i % 2] for i in range(5)]:
                raise RuntimeError(f"Expected two rotating DXGI backings, got {targets}")
            print("Verified four DXGI discard presents and alternating resident backings")
        reports = []
        initialization = []
        for i, group in enumerate(groups):
            if len({draw[4] for draw in group}) != 1:
                raise RuntimeError("Adjacent draws did not retain the same GPU surface")
            if i + 1 == len(groups):
                break
            presented = data[group[2].end():groups[i + 1][0].start()]
            fence = f"VirGL frame client=64x48 at 120,120 fenced pid={pid} surface={targets[i]} reads={reads}\n"
            if presented.replace("\r\n", "\n").count(fence) != 1:
                raise RuntimeError("Missing or repeated DXGI display fence")
            if i == 0:
                marker = "uv_stream_present" if textured else "packed_present"
                if (f'debug A pid={pid} "{marker}=1\\n"' not in presented
                        or f'debug A pid={pid} "{prefix}_event=1\\n"' not in presented):
                    raise RuntimeError("Expected direct DXGI presentation and event completion before the redraw")
            if i == 3 and f'debug A pid={pid} "packed_rotation=1\\n"' not in presented:
                raise RuntimeError("Missing DXGI discard rotation check")
            report = re.findall(rf"VirGL pipeline pid={pid} ms=\d+ queued=(\d+) displayed=(\d+) ", presented)
            if len(report) != 1 or report[0][0] != report[0][1] or int(report[0][1]) == 0:
                raise RuntimeError(f"Unconfirmed DXGI display fence {report}")
            reports.append(int(report[0][1]))
            if not textured:
                transfer = re.findall(rf"VirGL pipeline pid={pid} [^\n]*? writes=(\d+) clears=(\d+) ", presented)
                if len(transfer) != 1:
                    raise RuntimeError("Missing surface transfer counters")
                initialization.append(tuple(map(int, transfer[0])))
        if initialization:
            writes, clears = initialization[0]
            if clears == 0 or initialization != [(writes, clears + i) for i in range(4)]:
                raise RuntimeError(f"Expected direct clears without intermediate plane uploads {initialization}")
            print("Verified GPU clear on each DXGI backing without a steady-state CPU upload")
            if between("packed_array", "packed_copies") or between("packed_copies", "packed_mips"):
                raise RuntimeError("Unexpected compute transfer during subresource copies")
            pattern = re.compile(
                rf"VirGL surface copy pid={pid} source=(\d+) from=(\d+,\d+) size=(\d+x\d+) "
                r"surface=(\d+) at=(\d+,\d+) reads=(\d+) writes=(\d+)\r?$", re.MULTILINE)
            split = data.index(f'debug A pid={pid} "packed_copies=1\\n"')
            copies = pattern.findall(data, commands[-1].end(), split)
            if len(copies) != 4:
                raise RuntimeError(f"Expected four resident subresource copies {copies}")
            high, low, crop = (copies[j][3] for j in (0, 1, 3))
            if len({"0", *targets, high, low, crop}) != 6 or copies != [
                    (targets[-1], "0,0", "64x48", high, "0,0", reads, str(writes)),
                    (high, "0,0", "64x48", low, "0,0", reads, str(writes)),
                    (high, "26,7", "17x11", low, "12,21", reads, str(writes)),
                    (low, "7,9", "32x24", crop, "0,0", reads, str(writes))]:
                raise RuntimeError(f"Unexpected resident subresource dependencies {copies}")
            print("Verified four GPU copies across array slices and mip levels with no CPU transfers")
            if f'debug A pid={pid} "packed_clone' in data:
                if between("packed_copies", "packed_clone") or between("packed_clone", "packed_clone_pixels"):
                    raise RuntimeError("Unexpected compute transfer during array duplication")
                end = data.index(f'debug A pid={pid} "packed_clone=1\\n"', split)
                edits = pattern.findall(data, split, end)
                if len(edits) != 3:
                    raise RuntimeError(f"Expected three resident clone operations {edits}")
                patch, full = edits[0][3], edits[2][3]
                if len({"0", *targets, high, low, crop, patch, full}) != 8 or edits != [
                        (low, "0,0", "64x48", patch, "0,0", reads, str(writes)),
                        (high, "0,0", "9x7", patch, "40,3", reads, str(writes)),
                        (low, "0,0", "64x48", full, "0,0", reads, str(writes))]:
                    raise RuntimeError(f"Unexpected clone dependencies {edits}")
                print("Verified resident array clone, partial and whole-level edits with no CPU transfers")
        if any(a + 1 != b for a, b in zip(reports, reports[1:])):
            raise RuntimeError(f"Missing consecutive DXGI presents {reports}")
        if not re.search(rf"VirGL pool exit pid={pid} reclaimed=[1-9]\d* cached=0 resident=0\r?$",
                         data, re.MULTILINE):
            raise RuntimeError("DXGI frame resources survived process teardown")
    varying = "UVs" if textured else "colors and UVs" if gl else "colors"
    print(f"Verified VirGL {int(width)*8}-bit indices, positions ({positions} words), {varying} ({colors} words), "
          f"{len(draws)} draw{'s' if len(draws) != 1 else ''}, direct presentation, zero intermediate reads")
    return measurement


def graphics(vm, stream, directory, mesh=False, reference=None, program="gl", capture_path=None,
             frames=None, coverage=None, virgl=False, readback_only=False, gl_arch="x64",
             require_compute=False, stream_frames=6):
    """Launch a graphics probe on the guest desktop."""
    serial = directory / "serial.log"
    screen = directory / "triangle.ppm"
    scene = "mesh" if mesh else "triangle"
    scale = 4 if mesh else 11
    serial_start = 0

    def wait(pattern, timeout=20, interval=.2, *, start=0):
        deadline = time.monotonic() + timeout
        regex = re.compile(pattern)
        while vm.poll() is None and time.monotonic() < deadline:
            match = regex.search(serial.read_bytes()[serial_start:].decode(errors="replace"), start)
            if match:
                return match
            time.sleep(interval)
        status = vm.poll()
        if status is not None:
            code = f"0x{status & 0xffffffff:08x}" if os.name == "nt" else str(status)
            raise RuntimeError(f"QEMU PID {vm.pid} exited with status {code} before guest event {pattern}")
        raise RuntimeError(f"Missing guest event {pattern}")

    def input_command(command, delay=.25):
        result = request(stream, "human-monitor-command", **{"command-line": command})
        if result:
            raise RuntimeError(result)
        time.sleep(delay)

    def key(name):
        input_command(f"sendkey {name} 75")

    def launch(arguments, program="triangle"):
        # Under host load, Windows TCG can take longer than a quarter
        # second to deliver the release for a 75 ms guest keypress.
        delay = .55 if os.name == "nt" else .25
        input_command("sendkey meta_l-r 75", delay)
        time.sleep(4 if os.name == "nt" else 1.7)
        path = "spc ctrl-a c shift-semicolon backslash " + " ".join(program) + " dot e x e"
        for name in (path + " " + arguments + " ret").split():
            input_command(f"sendkey {name} 75", delay)

    wait("compositor present pid=", 300)
    time.sleep(2)
    if program == "dxgi":
        from verify_deadboot import shutdown_desktop
        from verify_dxgi import TRIALS
        for _ in range(TRIALS):
            serial_start = serial.stat().st_size
            key("meta_l-r")
            time.sleep(1.7)
            for name in "spc ctrl-a d x d i a g spc slash b e n c h m a r k spc slash a p i spc d 3 d 1 1 ret".split():
                key(name)
            # Independent wall time for the visible trial, including
            # warm-up, timer waits and teardown of the preview window.
            hwnd = wait(r"window show role=4 hwnd=(\d+) mode=5", 60, .01)[1]
            start = time.monotonic()
            wait(rf"window destroyed role=4 pid=\d+ hwnd={hwnd}\b", 90, .01)
            print(f"Preview {hwnd} host_ms={(time.monotonic() - start) * 1000:.1f}", flush=True)
            event = wait(r'debug A pid=(\d+) "dxdiag exit flags (\d+)', 90)
            if event[2] != "0":
                raise RuntimeError(f"DxDiag exit flags {event[2]}")
            wait(rf"desktop process exited pid={event[1]} status=0 mappings_retired=true")
            time.sleep(1)
        shutdown_desktop(input_command)
        return
    if program in ("virgl", "apis", "textures", "compute", "standard", "paired"):
        from lab_gpu import api_report, compute_report, texture_report
        if program in ("standard", "paired", "virgl"):
            log = serial.read_bytes()
            flags = re.search(rb"deados: boot regions=\d+ modules=\d+ command=([^\r\n]+)", log)
            required = {b"dev-lab"} if program == "paired" else set()
            options = {b"dev-lab", b"intel-blt", b"intel-rcs", b"intel-graphics"}
            if not flags or options.intersection(flags[1].split()) != required:
                raise RuntimeError(f"Unexpected standard image flags: {flags}")
            for engine in (b"BLT", b"RCS"):
                if b"Gen6 " + engine + b" skipped (no Intel panel owner)" not in log:
                    raise RuntimeError("Missing automatic graphics fallback on VGA")
            print("Verified boot options", flags[1].decode())
        serial_start = serial.stat().st_size
        mode = "standard" if program == "paired" else program
        launch("spc slash " + " ".join(mode), "api")
        tag = {"virgl": "virgl-api", "standard": "gen6-api", "textures": "gen6-texture", "apis": "gen6-api", "compute": "gen6-compute"}[mode]
        pid = wait(rf'debug A pid=(\d+) "{tag} ', 60)[1]
        status = wait(rf"desktop process exited pid={pid} status=(\d+) mappings_retired=true", 120)[1]
        events = serial.read_bytes()[serial_start:]
        for line in events.splitlines():
            if tag.encode() in line or b"coverage " in line or b"d3d11-split " in line or b"d3d-retained " in line or b"d3d-swap " in line:
                print(line.decode(errors="replace"))
        if status != "0":
            raise RuntimeError(f"API comparison exited with status {status}")
        if program in ("virgl", "standard"):
            trials = re.findall(rb'debug A pid=' + pid.encode() +
                                rb' "d3d11-split frames=60 draws=44 readbacks=(\d+) rejected=0 median_us=\d+ p95_us=\d+"', events)
            if trials != [b"60" if virgl else b"0"]:
                raise RuntimeError(f"Unexpected D3D11 split draw results: {trials}")
            if b'debug A pid=' + pid.encode() + b' "d3d-retained flush and eviction passed"' not in events:
                raise RuntimeError("Missing Direct3D target lifetime check")
            if b'debug A pid=' + pid.encode() + b' "d3d-swap restored adjacent, inline and flushed views and hidden fallback"' not in events:
                raise RuntimeError("Missing DXGI window restoration check")
            if (b"VirGL DXGI client=128x128 " in events) != virgl:
                raise RuntimeError("Unexpected DXGI scanout path")
            continued = b"VirGL continued vertices=33 color and depth retained" in events
            if continued != virgl:
                raise RuntimeError("Unexpected VirGL target continuation")
        if mode == "virgl":
            api_report(events, virgl=True)
            print("Verified six VirGL batches, twelve retained color readbacks and process cleanup")
        elif mode == "standard":
            api_report(events, standard=True)
            lab = "lab dimensions" if program == "paired" else "lab refusal"
            print(f"Verified nine standard software profiles, {lab} and process cleanup")
        elif program == "compute":
            compute_report(events, reference=True)
            print("Verified DirectCompute dispatches and process cleanup")
        elif program == "textures":
            texture_report(events, reference=True)
            print("Verified both texture filters and process cleanup")
        else:
            api_report(events, reference=True)
            print("Verified both views for all nine profiles and process cleanup")
        return
    if program == "gpu":
        serial_start = serial.stat().st_size
        launch("", program)
        pid = wait(r'debug A pid=(\d+) "GPU suite started"', 60)[1]
        event = wait(rf'debug A pid={pid} "(?!GPU suite started")([^"]+)"|desktop process exited pid={pid} ', 300)
        if not event[1] or "passed using software fallback" not in event[1]:
            # The guest groups missing and mixed paths in one dialog.
            # Preserve the individual child markers before QEMU teardown.
            data = serial.read_bytes()[serial_start:].decode(errors="replace")
            markers = re.findall(r'debug A pid=(\d+) "coverage ([^"]+)"', data)
            paths = "\n".join(f"pid={child} {path}" for child, path in markers)
            raise RuntimeError(f"GPU suite failed: {event[0]}\n{paths}")
        print(event[1])
        # The debug marker precedes MessageBoxA. Wait for a painted report
        # and the default button before capturing or sending Enter.
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            request(stream, "screendump", filename=str(screen))
            data = desktop_rgb(screen)
            def center(y):
                return data[(y*1024+388)*3:(y*1024+636)*3]
            ink = bytes(3)
            body = sum(center(y).count(ink) > 10 for y in range(90, 650, 2))
            # The button can appear before the text renderer reaches the
            # final line. Require text in the footer as well.
            footer = sum(center(y).count(ink) > 10 for y in range(665, 680))
            if body > 90 and footer >= 5 and any(ink*70 in center(y) for y in range(674, 729)):
                break
            time.sleep(.15)
        else:
            raise RuntimeError("Graphics report or default button did not appear")
        if capture_path:
            request(stream, "screendump", filename=str(capture_path.resolve()), format="png")
        key("ret")
        wait(rf"desktop process exited pid={pid} status=2 mappings_retired=true", 30)
        print("Verified suite dialog dismissal and process cleanup")
        return
    if reference is not None:
        expected = reference.read_text(encoding="ascii").splitlines()
        # Leave room for slow TCG guests on the opt-in sustained probe.
        stream_timeout = 60 + (stream_frames - 6) // 2 if "stream_words=1" in expected else 60
        if not expected or any(not re.fullmatch(r"\w+=1", line) for line in expected):
            raise RuntimeError("Check failing or malformed Windows graphics reference results")
        if program == "d3d" and "dxgi_occluded=1" in expected:
            hidden = expected.count("dxgi_occluded=1")
            print(f"Windows reported DXGI_STATUS_OCCLUDED on {hidden} frames. Requiring S_OK in guest.")
            expected = [line for line in expected if line != "dxgi_occluded=1"]
        serial_start = serial.stat().st_size
        launch("", program)
        pid = wait(r'debug A pid=(\d+) "\w+=[01]\\n"', 60)[1]
        displayed = False

        def wait_for_poses(captures=None):
            # A full software-rendered sequence can take several minutes
            # under TCG. Bound the wait for each pose independently.
            if captures:
                captures.mkdir()
            for i, marker in enumerate(line for line in expected if line.startswith("pose_")):
                event = wait(rf'debug A pid={pid} "{marker}\\n"|desktop process exited pid={pid} ',
                             timeout=30, interval=.01 if captures else .2)
                if marker not in event[0]:
                    if captures:
                        raise RuntimeError(f"Missed cube pose {i}")
                    break  # The result comparison will report the failed case.
                if captures:
                    time.sleep(.025)
                    path = captures.resolve() / f"{i:02d}.png"
                    request(stream, "screendump", filename=str(path), format="png")

        def presented(rows, anchor):
            stride = 1024 * 3
            try:
                data = desktop_rgb(screen)
            except RuntimeError:
                return False
            # Anchor on a nonuniform row. A solid strip elsewhere on
            # the desktop must not hide a second, complete match.
            hit = data.find(rows[anchor])
            while hit >= 0:
                start = hit - anchor * stride
                if (start >= 0 and start % 3 == 0 and start % stride <= stride - len(rows[0])
                        and all(data.startswith(row, start + y * stride)
                                for y, row in enumerate(rows))):
                    return True
                hit = data.find(rows[anchor], hit + 1)
            return False

        blend = program == "d3d" and "om11_present=1" in expected
        sampled = blend and "tex11_present=1" in expected
        resized = blend and "large11_present=1" in expected
        twelve = program == "d12" and "twelve_present=1" in expected
        twelve_draw = twelve and "twelve_draw_present=1" in expected
        twelve_sample = twelve_draw and "twelve_sample_present=1" in expected
        twelve_depth = twelve_sample and "twelve_depth_present=1" in expected
        large_twelve = twelve_depth and "twelve_large_present=1" in expected
        if virgl and program == "d12" and not twelve:
            raise RuntimeError("The VirGL Direct3D 12 comparison requires the flip-chain probe")
        one = program == "d1"
        two = program == "d2"
        three = program == "d3"
        legacy = one or two or three or program == "d7"
        seven = program == "d7"
        eight = program == "d8"
        ex = program == "d9" and "ex_present=1" in expected
        large_ex = ex and "ex_large_present=1" in expected
        nine = program == "d9" and not ex
        if virgl and nine and "nine_535=1" not in expected:
            raise RuntimeError("The VirGL Direct3D 9 comparison requires the two-stage or Ex probe")
        large_gl = program == "gl" and "large_present=1" in expected
        sampler_gl = program == "gl" and "mip_last_only=1" in expected
        split_gl = program == "gl" and any(
            key in expected for key in (
                "stencil_colors=1", "blend_window=1", "storage_names=1", "compute_colors=1", "replay_colors=1", "pixel_colors=1",
                "texture_colors=1", "list_colors=1", "interleaved_colors=1", "location_colors=1",
                "binding_colors=1", "multi_colors=1", "immediate_colors=1", "transform_colors=1",
                "lighting_colors=1", "bitmap_colors=1", "rectangle_colors=1", "copy_colors=1", "line_colors=1", "recttex_colors=1", "texbuffer_colors=1", "intattrib_colors=1",
            )
        )
        capture_present = (twelve or ex or eight or legacy or split_gl or sampler_gl or large_gl) and not virgl
        if capture_present or large_gl:
            marker = ("large_present=1" if large_gl else "twelve_depth_present=1" if twelve_depth
                      else "twelve_sample_present=1" if twelve_sample
                      else "twelve_draw_present=1" if twelve_draw else "twelve_present=1" if twelve
                      else "present=1" if split_gl or sampler_gl else "one_present=1" if one
                      else "two_present=1" if two
                      else "three_present=1" if three
                      else "seven_present=1" if seven
                      else "eight_present=1" if eight else "ex_present=1")
            # The D3D12 depth frame follows the texture and mip tests.
            # TCG may need several minutes to reach it under load.
            event = wait(rf'debug A pid={pid} "{marker}\\n"|desktop process exited pid={pid} ',
                         300 if large_twelve else stream_timeout)
            if marker in event[0] and large_gl:
                # Erase inside the client, then move off the left edge so
                # that the VGA capture can compare every pixel.
                input_command("mouse_move -200 10")
                input_command("mouse_move -450 0")
            if marker in event[0] and capture_present:
                if twelve_depth:
                    # Near red hides green except for the blue depth-clear
                    # rectangle. The last draw writes only the blue channel.
                    red, blue, mix, purple, light = (
                        bytes.fromhex(c) for c in ("ff0000", "0000ff", "807f00", "ff00ff", "807fff")
                    )
                    rows = ([red * 48 + mix * 32] * 16
                            + [red * 16 + blue * 16 + red * 16 + mix * 32] * 32
                            + [purple * 48 + light * 32] * 16)
                elif twelve_sample:
                    # Two adjacent 2x2 textures. The last upload changes
                    # the red and blue blocks in the first column.
                    rows = []
                    for colors in (("ff0000", "00ff00", "00ffff", "ffffff"),
                                   ("0000ff", "ffff00", "ff00ff", "000000")):
                        rows.extend([b"".join(bytes.fromhex(c) * 20 for c in colors)] * 32)
                elif twelve_draw:
                    blue, red, green = (bytes.fromhex(c) for c in ("0000ff", "ff0000", "00ff00"))
                    # Top-left triangle covers pixel centers above the
                    # diagonal from (64,8) to (16,40), inside the scissor.
                    def sample(x, y):
                        if not (20 <= x < 60 and 12 <= y < 37):
                            return blue
                        return red if (x + .5 - 16) / 48 + (y + .5 - 8) / 32 < 1 else green

                    rows = [b"".join(sample(x, y) for x in range(80)) for y in range(64)]
                elif twelve:
                    blue, green = bytes.fromhex("0000ff"), bytes.fromhex("00ff00")
                    rows = [blue * 80] * 64
                    rows[8:40] = [blue * 16 + green * 48 + blue * 16] * 32
                elif large_gl:
                    red, blue = bytes.fromhex("ff0000"), bytes.fromhex("0000ff")
                    rows = [red * 400 + blue * 401] * 300 + [blue * 801] * 301
                elif sampler_gl:
                    # GL draws from the bottom. Check all four bands in
                    # scanout order, including the fractional LOD limits.
                    def strips(colors):
                        return b"".join(bytes.fromhex(c) * 16 for c in colors.split())
                    rows = ([strips("00ff00 ff0000 008080 00bf40")] * 8 +
                            [strips("0000ff 00ff00 000000 0000ff")] * 24 +
                            [strips("ff0000 00ff00 808000 00ff00")] * 24 +
                            [strips("0040bf 00bf40 00ff00 0000ff")] * 8)
                    if "mixed_nearest=1" in expected:
                        rows[32:40] = [strips("00e000 2d7e40 00e000 2d7e40")] * 8
                        rows[48:56] = [strips("3ca800 00e000 00a840 3ca800")] * 8
                    if "color_filtered=1" in expected:
                        rows[24:32] = [strips("208048 b03264 208048 884024")] * 8
                    if "once_gradient=1" in expected:
                        rows[16:20] = [strips("884024 588932 10b024 884024")] * 4
                        rows[20:24] = [strips("00e000 00e000 3ca800 0000ff")] * 4
                elif split_gl and "stream_words=1" in expected:
                    rows = [bytes.fromhex("ff00ff") * 32 + bytes.fromhex("116633") * 32] * 64
                elif split_gl:
                    rows = [bytes.fromhex("ff0000") * 32 + bytes.fromhex("00ff00") * 32] * 64
                else:
                    background = bytes.fromhex("102f58")
                    foreground = bytes.fromhex("e83416")
                    rows = [background * 80] * 64
                    rows[8:32] = [background * 8 + foreground * 32 + background * 40] * 24

                def check_rows():
                    for _ in range(12):
                        request(stream, "screendump", filename=str(screen))
                        if presented(rows, 8):
                            return True
                        time.sleep(.075)
                    return False

                displayed = check_rows()
                if split_gl and "list_eight_swap=1" in expected and displayed:
                    # The eight-light frame stays visible for 100 ms before
                    # the probe continues with its normal and point tests.
                    marker = "list_eight_swap=1"
                    event = wait(rf'debug A pid={pid} "{marker}\\n"|desktop process exited pid={pid} ',
                                 60, interval=.01)
                    rows = [bytes.fromhex("cc0000") * 32 + bytes.fromhex("009900") * 32] * 64
                    displayed = marker in event[0] and check_rows()
                    if displayed:
                        print("Verified all 64x64 displayed pixels with eight directional lights")
                if (large_ex or large_twelve) and displayed:
                    input_command("mouse_move -440 0")
                    marker = "ex_large_present=1" if large_ex else "twelve_large_present=1"
                    event = wait(rf'debug A pid={pid} "{marker}\\n"|desktop process exited pid={pid} ', 60)
                    if large_ex:
                        rows = [background * 536] * 520
                        rows[8:32] = [background * 8 + foreground * 32 + background * 496] * 24
                    else:
                        blue, green = bytes.fromhex("0000ff"), bytes.fromhex("00ff00")
                        rows = [blue * 640] * 360
                        rows[8:40] = [blue * 16 + green * 48 + blue * 576] * 32
                    displayed = marker in event[0] and check_rows()
        if program == "d3d" and not readback_only:
            # At (192,184) the pointer covers the corner of the blend window.
            input_command("mouse_move 320 -200" if blend else "mouse_move -320 -200")
            # The SDK probe briefly holds its window open after Present.
            # Check the final screen independently of the staging readback.
            patch = ((0xcc4411, 0x2277cc), (0x990044, 0x660033))
            rows = []
            for y in range(48):
                row = [0x115500 | y] * 64
                if y in (5, 6):
                    row[3:5] = patch[y - 5]
                rows.append(b"".join(pixel.to_bytes(3, "big") for pixel in row))

            def capture_screen():
                if virgl:
                    from verify_deadboot import gl_screenshot
                    gl_screenshot(screen, 1024, 768)
                else:
                    request(stream, "screendump", filename=str(screen))

            # Keep each screen comparison after the preceding frame.
            frame_start = 0

            def check_frame(label):
                nonlocal frame_start
                # The resized suite runs the complete draw sequence for
                # each API. Under TCG even the next small frame can take
                # over a minute after checking the preceding large one.
                timeout = 300 if resized else 60
                event = wait(rf'debug A pid={pid} "{label}=1\\n"|desktop process exited pid={pid} ',
                             timeout, start=frame_start)
                frame_start = event.end()
                if f"{label}=1" in event[0]:
                    for _ in range(12):
                        capture_screen()
                        if presented(rows, {"present": 5, "address_present": 18}.get(label, 10)):
                            return True
                        time.sleep(.075)
                return False

            if blend:
                # The white half-height strip is blended over the surviving
                # red and green samples of the two depth-tested draws.
                upper = bytes.fromhex("c080bf") * 32 + bytes.fromhex("80c0bf") * 32
                lower = bytes.fromhex("80007f") * 32 + bytes.fromhex("00807f") * 32
                for api in ("10", "101", "11"):
                    if sampled:
                        rows = [lower] * 48
                        if not check_frame(f"tex{api}_present"):
                            break
                    rows = [upper] * 24 + [lower] * 24
                    if not check_frame(f"om{api}_present"):
                        break
                    if resized:
                        rows = [bytes.fromhex("ff0000") * 300 + bytes.fromhex("00ff00") * 300] * 400
                        if not check_frame(f"large{api}_present"):
                            break
                else:
                    displayed = True
                    print("Verified 64x48 D3D10, D3D10.1 and D3D11 blend frames", 6 if sampled else 3)
                    if resized:
                        print("Verified all three resized 600x400 DXGI frames")
            else:
                displayed = check_frame("present")
            if displayed and "triangle_present=1" in expected:
                # The second Present uses the updated pixel-shader constant.
                rows = []
                for y in range(48):
                    row = [0xff8000] * 64
                    for x in range(8, 47-y if y >= 8 else 8):
                        a, b = 2*x-15, 2*y-15
                        row[x] = (((255*b+64)//128) << 16 | ((255*a+32)//64) << 8 |
                                  ((64-a-b)*255+32)//64)
                    rows.append(b"".join(pixel.to_bytes(3, "big") for pixel in row))
                displayed = check_frame("triangle_present")
                for name in ("bars", "instances"):
                    label = name + "_present"
                    if not displayed or label + "=1" not in expected:
                        continue
                    # The second dispatch uses phase 5. Each instance draws
                    # just the top three rows of its original bar.
                    rows = [bytearray(64 * 3) for _ in range(48)]
                    for bar in range(8):
                        height = (bar ^ 5) + 1
                        top, x = 40 - 4 * height, 4 + 7 * bar
                        bottom = 40 if name == "bars" else top + 3
                        color = bytes((255 * v + 4) // 8 for v in (bar, height, 8 - bar))
                        for row in rows[top:bottom]:
                            row[x*3:(x+5)*3] = color * 5
                    displayed = check_frame(label)
                    if displayed and capture_path:
                        path = draw_capture(capture_path, name)
                        request(stream, "screendump", filename=str(path.resolve()), format="png")
                if displayed and "quad_present=1" in expected:
                    rows = [b"".join(b"\x00\x80\x7f" if ((x//16) ^ (y//12)) & 1 else b"\x80\x00\x7f"
                                     for x in range(64)) for y in range(48)]
                    displayed = check_frame("quad_present")
                if displayed and "combined_present=1" in expected:
                    # Add the scaled checker to the transposed detail map.
                    def combined_color(x, y):
                        i, j = y // 12, x // 16
                        odd = (i ^ j) & 1
                        return bytes((16+32*i+102*(1-odd), 16+32*j+102*odd, 32+48*(i ^ j)))

                    rows = [b"".join(combined_color(x, y) for x in range(64)) for y in range(48)]
                    displayed = check_frame("combined_present")
                    if displayed and capture_path:
                        path = draw_capture(capture_path, "combined")
                        request(stream, "screendump", filename=str(path.resolve()), format="png")
                if displayed and "uv_present=1" in expected:
                    # The coordinate texture alternates flat and varying 8x8 blocks.
                    def lookup_color(x, y):
                        if not ((x // 8) ^ (y // 8)) & 1:
                            return bytes((25, 50, 75))
                        i, j = x // 16, y // 12
                        return bytes((16+32*i, 16+32*j, 32+48*(i ^ j)))

                    rows = [b"".join(lookup_color(x, y) for x in range(64)) for y in range(48)]
                    displayed = check_frame("uv_present")
                    if displayed and capture_path:
                        path = draw_capture(capture_path, "uv")
                        request(stream, "screendump", filename=str(path.resolve()), format="png")
                if displayed and "offset_present=1" in expected:
                    # Per-pixel bias crosses the mip threshold between columns 38 and 39.
                    def offset_color(x, y):
                        if x < 39:
                            u, v = (x//4-8) % 16, (y//6+7) % 8
                            return bytes((16+8*u, 16+16*v, 32+8*(u ^ v)))
                        u, v = (x//8-8) % 8, (y//12+7) % 4
                        return bytes((224-16*u, 224-32*v, 208-16*(u ^ v)))

                    rows = [b"".join(offset_color(x, y) for x in range(64)) for y in range(48)]
                    displayed = check_frame("offset_present")
                    if displayed and capture_path:
                        path = draw_capture(capture_path, "offset")
                        request(stream, "screendump", filename=str(path.resolve()), format="png")
                if displayed and "address_present=1" in expected:
                    # Four alternating copies in U, one in-range strip in V.
                    rows = [bytes((200, 40, 152)) * 64] * 48
                    for v in range(8):
                        strip = [bytes((16+8*u, 16+16*v, 32+8*(u ^ v))) for u in range(16)]
                        row = b"".join(strip[::-1] + strip) * 2
                        rows[16+2*v:18+2*v] = [row, row]
                    displayed = check_frame("address_present")
                    if displayed and capture_path:
                        path = draw_capture(capture_path, "address")
                        request(stream, "screendump", filename=str(path.resolve()), format="png")
                if displayed and "mm_present=1" in expected:
                    # Each output pixel averages four texels of the wrapped 16x8 view.
                    rows = [b"".join(bytes((20+16*x, 24+32*y, 36+16*(x ^ y)))
                                     for x in range(8)) * 8 for y in range(4)] * 12
                    displayed = check_frame("mm_present")
                    if displayed and capture_path:
                        path = draw_capture(capture_path, "mm")
                        request(stream, "screendump", filename=str(path.resolve()), format="png")
                if displayed and "array_present=1" in expected:
                    # Each vertical strip selects a new array layer while U keeps advancing.
                    rows = [b"".join(bytes((32+40*(x//16)+4*(x//4), 16+6*(y//6), 32+24*(x//16)))
                                     for x in range(64)) for y in range(48)]
                    displayed = check_frame("array_present")
                    if displayed and capture_path:
                        path = draw_capture(capture_path, "array")
                        request(stream, "screendump", filename=str(path.resolve()), format="png")
                if displayed and "rt_present=1" in expected:
                    # An 8x4 draw samples alternate texels on mip 0. Output 1
                    # swaps red and blue and is copied into the middle slice.
                    def target_pixel(x, y):
                        u, v = x//8, y//12
                        rgb = bytes((36+40*(u//2)+8*u, 22+12*v, 32+24*(u//2)))
                        return rgb if x < 16 else rgb[::-1]

                    rows = [b"".join(target_pixel(x, y) for x in range(64)) for y in range(48)]
                    displayed = check_frame("rt_present")
                    if displayed and capture_path:
                        path = draw_capture(capture_path, "rt")
                        request(stream, "screendump", filename=str(path.resolve()), format="png")
                for name in ("ids", "texels", "filtered", "dimensions", "fetch", "create", "ten", "ten1"):
                    label = name + "_present"
                    if not displayed or label + "=1" not in expected:
                        continue
                    # Reconstruct the grids independently from cell coordinates.
                    rows = [bytearray(64 * 3) for _ in range(48)]
                    for line in range(4):
                        for col in range(8):
                            if name == "texels":
                                # Mip 1 with the pixel shader's half-red tint.
                                rgb = bytes((20+12*col, 25+48*line, 213-24*(col ^ line)))
                            elif name == "filtered":
                                rgb = filtered_tile(col, line)
                            elif name == "dimensions":
                                # Rows beyond the view still report the two visible levels.
                                w, h = (8 >> line, 4 >> line) if line < 2 else (0, 0)
                                rgb = bytes((12*w, 48*h, 64*2))
                            else:
                                channels = ((col, 8-2*line, 8-col) if name in ("ids", "create", "ten", "ten1")
                                            else (col ^ 7, 2*line, col ^ line))
                                rgb = bytes((255*v+4)//8 for v in channels)
                            x, y = 8*col+1, 8*line+9
                            for row in rows[y:y+6]:
                                row[x*3:(x+6)*3] = rgb * 6
                    displayed = check_frame(label)
                    if displayed and capture_path:
                        path = draw_capture(capture_path, name)
                        request(stream, "screendump", filename=str(path.resolve()), format="png")
                if displayed and "cube_present=1" in expected:
                    def cube_frame(label):
                        event = wait(rf'debug A pid={pid} "{label}=1\\n"|desktop process exited pid={pid} ', 100)
                        if f"{label}=1" not in event[0]:
                            return None
                        for _ in range(10):
                            capture_screen()
                            data = desktop_rgb(screen)
                            def pixel(x, y):
                                at = ((244+y)*1024+344+x)*3
                                return data[at:at+3]
                            navy = b"\x0c\x12\x22"
                            samples = tuple(pixel(x, y) for y in range(4, 240, 8)
                                            for x in range(4, 320, 8))
                            if (pixel(0, 0) == pixel(319, 239) == navy and
                                    300 < samples.count(navy) < 1100 and len(set(samples)) > 20):
                                return samples
                            time.sleep(.045)
                        return None

                    first = cube_frame("cube_first")
                    if first is not None:
                        wait_for_poses(frames)
                    last = cube_frame("cube_present")
                    displayed = first is not None and last is not None and first != last
                    if not displayed:
                        print("Cube frame visibility", first is not None, last is not None)
                if displayed and capture_path:
                    request(stream, "screendump", filename=str(capture_path.resolve()), format="png")
        if readback_only and "cube_first=1" in expected:
            event = wait(rf'debug A pid={pid} "cube_first=1\\n"|desktop process exited pid={pid} ', 300)
            if "cube_first=1" in event[0]:
                wait_for_poses()
        exit_event = wait(rf"desktop process exited pid={pid} status=(\d+) mappings_retired=true",
                          300 if readback_only or large_twelve or nine else stream_timeout)
        data = serial.read_bytes()[serial_start:].decode(errors="replace")
        data = expand_graphics_trace(data)
        actual = re.findall(rf'debug A pid={pid} "([^"\\]+)\\n"', data)
        # WARP advertises the complete optional compute profile. DeadOS only
        # executes a subset, so require a negative answer on the guest.
        limited = program == "d3d" and "compute_advertised=1" in expected
        if limited:
            expected[expected.index("compute_advertised=1")] = "compute_advertised=0"
        # Width eight permits four mip levels. Record WARP's extra
        # level separately and require rejection on DeadOS.
        extra_level = twelve and "twelve_strip_extra_level=1" in expected
        if extra_level:
            expected[expected.index("twelve_strip_extra_level=1")] = "twelve_strip_levels=1"
        # On the Intel reference some interfaces continue the penumbra
        # ramp above one. Require the documented inner cone on DeadOS,
        # and exclude that one differing frame from the Windows match count.
        extended = (seven or eight or program == "d9") and "spot_inner_extended=1" in expected
        if extended:
            expected[expected.index("spot_inner_extended=1")] = "spot_inner=1"
        # OpenGL 2.1 section 5.4 truncates floating-point list offsets.
        # The Intel reference floors -1.875. Compare the selected list
        # explicitly and report this case outside the exact matches.
        floored = program == "gl" and "list_floor=1" in expected
        if floored:
            expected[expected.index("list_floor=1")] = "list_truncate=1"
        # EXT_packed_depth_stencil requires writing both planes. The
        # Intel reference leaves the source unchanged and writes 00ffffff
        # on copy. Require the exact input pair at both guest locations.
        packed_differences = []
        if program == "gl" and "rectangle_colors=1" in expected:
            for observed, required in (("draw_packed_unchanged", "draw_packed"),
                                       ("copy_packed_shifted", "copy_packed")):
                if f"{observed}=1" in expected:
                    expected[expected.index(f"{observed}=1")] = f"{required}=1"
                    packed_differences.append(observed)
        # Section 8.9 ignores offset and size on detach. Intel 32.0.101.7088
        # validates them first, leaving the previous view installed.
        buffer_differences = []
        if program == "gl" and "texbuffer_detach_rejected=1" in expected:
            expected[expected.index("texbuffer_detach_rejected=1")] = "texbuffer_detach_range=1"
            buffer_differences.append("texbuffer_detach_range")
        # OpenGL 3.1 section 3.8.1 requires INVALID_VALUE for a nonzero
        # rectangle image level. Keep the driver's observed acceptance visible.
        rect_level = program == "gl" and "recttex_level_accepted=1" in expected
        if rect_level:
            expected[expected.index("recttex_level_accepted=1")] = "recttex_level=1"
        # ARB_texture_storage restricts rectangles to one immutable level.
        rect_storage = program == "gl" and "rectstream_two_levels=1" in expected
        if rect_storage:
            expected[expected.index("rectstream_two_levels=1")] = "rectstream_levels=1"
        # ARB_direct_state_access distinguishes an invalid target enum
        # from a named object's incompatible effective target.
        line_differences = []
        if program == "gl" and "line_colors=1" in expected:
            for name in ("line_wrong_named", "line_wrong_plane"):
                if f"{name}_enum=1" in expected:
                    expected[expected.index(f"{name}_enum=1")] = f"{name}=1"
                    line_differences.append(name)
        # Intel 32.0.101.7088 accepts a negative offset, truncates
        # wide ranges and clears the general binding on some multi-binds.
        # Require OpenGL 4.6 section 6.1 for each of those results.
        indexed_differences = []
        if program == "gl" and "storage_names=1" in expected:
            for observed, required in (("storage_unsigned", "storage_negative"),
                                       ("storage_truncated", "storage_wide"),
                                       ("multi_base_last", "multi_base_generic"),
                                       ("multi_generic_cleared", "multi_generic"),
                                       ("multi_null_cleared", "multi_null_generic")):
                if f"{observed}=1" in expected:
                    expected[expected.index(f"{observed}=1")] = f"{required}=1"
                    indexed_differences.append(required)
        # Check the Intel results that differ from OpenGL 4.6 sections
        # 4.2 and 13.3 through 13.5 against the specification separately.
        replay_differences = []
        if program == "gl" and "replay_colors=1" in expected:
            for observed, required in (("replay_dsa_changed", "replay_dsa_preserved"),
                                       ("replay_stream_alias", "replay_stream_empty"),
                                       ("query_boolean_locked", "query_boolean_reuse"),
                                       ("query_double_active", "query_active_twice"),
                                       ("query_paused_overflow", "query_paused")):
                if f"{observed}=1" in expected:
                    expected[expected.index(f"{observed}=1")] = f"{required}=1"
                    replay_differences.append(required)
        overshoot = program == "gl" and "attrib_uint_overshoot=1" in expected
        if overshoot:
            expected[expected.index("attrib_uint_overshoot=1")] = "attrib_uint_normalized=1"
        # Keep the Intel high-bit uniform readback discrepancy visible.
        high_zero = program == "gl" and "uniform_high_zero=1" in expected
        if high_zero:
            expected[expected.index("uniform_high_zero=1")] = "uniform_high_bits=1"
        # Intel can expose uint words through signed conversions on readback.
        # Keep each difference separate and require the complete guest value.
        uniform_differences = []
        if program == "gl":
            for observed, required in (("iu_high_zero", "iu_high_bits"),
                                       ("iu_float_signed", "iu_float_unsigned")):
                if f"{observed}=1" in expected:
                    expected[expected.index(f"{observed}=1")] = f"{required}=1"
                    uniform_differences.append(required)
        # Each lighting case draws a two-triangle strip and reads it back.
        spot_draws = 11 if "spot_disabled=1" in expected else 0
        # The sparse light test draws with eight active lights, then
        # again after replacing one of them with a brighter source.
        if "light_switch=1" in expected:
            spot_draws += 2
        # The scale and normalization checks read one strip apiece.
        # Each switch between lit and plain vertices reads only the
        # second of two strips submitted together.
        directional = "light_resume=1" in expected
        if directional:
            spot_draws += 4
        light_triangles = 2 * spot_draws + (4 if directional else 0)
        if actual != expected or exit_event[1] != "0":
            diff = difflib.unified_diff(expected, actual, "Windows", "DeadOS", lineterm="")
            raise RuntimeError(f"{program} probe exit {exit_event[1]}\n" + "\n".join(diff))
        if capture_present:
            if not displayed:
                raise RuntimeError("The graphics frame did not reach the 1024x768 screen")
            print(f"Verified all {len(rows[0]) // 3}x{len(rows)} displayed pixels after presentation")
        if readback_only:
            print("VirGL readback-only run. Desktop scanout was not checked.")
        elif program == "d3d" and not displayed:
            raise RuntimeError("DXGI back buffer did not reach the 1024x768 screen")
        if "rectstream_image=1" in actual:
            verify_rectangle_stream(data, pid, virgl, generations="rectstream_generation=1" in expected)
        if "stream_words=1" in actual or "chain_words=1" in actual:
            gl = "stream_words=1" in actual
            events = stream_events(data, pid)
            if not virgl and events:
                raise RuntimeError("Unexpected resident buffer on standard VGA")
            if require_compute:
                loss = "VirGL injected loss after stream retirement detached=true"
                if "recovery_words=1" in expected:
                    reset = re.search(r"VirtIO-GPU recovered virgl=true discarded_handles=(\d+) discarded_batches=(\d+)", data)
                    marker = data.find(f'debug A pid={pid} "recovery_words=1\\n"')
                    if (not gl or not reset or len(events) < 2 or data.count(loss) != 1
                            or not events[0].start() < data.index(loss) < reset.start() < marker < events[1].start()
                            or events[0][1] != "queued" or events[0][3] != "source=0 words=2048"
                            or not 0 < int(events[0][2]) <= int(reset[1]) < int(events[1][2])
                            or int(reset[2]) == 0):
                        raise RuntimeError("Missing or stale stream generation after device recovery")
                    print("Verified injected loss, CPU reconstruction and a fresh VirGL generation")
                elif loss in data or "VirtIO-GPU recovered" in data:
                    raise RuntimeError("Unexpected device loss during normal hardware verification")
                if "concurrent_words=1" in expected:
                    verify_worker(data, pid, events)
                verify_resident(data, pid, events, gl, frames=stream_frames)
                if not gl:
                    verify_resident(data, pid, events, gl, textured=True)
        if not virgl and program == "gl" and "compute_colors=1" in actual:
            if (re.search(rf'debug A pid={pid} "VirGL GL (?:compute|fused) ', data)
                    or f"VirGL compute resident pair pid={pid} " in data):
                raise RuntimeError("Unexpected device compute completion on standard VGA")
            print("Verified OpenGL compute fallback without VirGL completion markers")
        if require_compute and program == "gl":
            paths = re.findall(rf'debug A pid={pid} "VirGL GL compute ([^"]+)"', data)
            if paths != ["uint", "indirect uint", "indirect float"]:
                raise RuntimeError(f"Unexpected OpenGL compute submissions {paths}")
            fused = re.findall(rf'debug A pid={pid} "VirGL GL fused ([^"]+)"', data)
            if fused != paths:
                raise RuntimeError(f"Expected fused OpenGL compute {paths}, got {fused}")
            if not re.search(rf"VirGL compute resident pair pid={pid} sequence=[1-9]\d*", data):
                raise RuntimeError("Missing same-process VirGL result reuse for both inputs")
            print("Verified VirGL OpenGL fused compute", ", ".join(paths))
        elif require_compute:
            # Markers come from the provider only after every component
            # and tile in the dispatch has passed its sequence check.
            paths = re.findall(rf'debug A pid={pid} "VirGL compute ([^"]+)"', data)
            # Both D3D11 raw-map components combine two separate input
            # words. D3D12 has a raw transform and a 3D structured
            # exchange with a different source lane for each thread.
            required = {"raw"} if twelve else {"structured", "paired structured", "paired raw"}
            if "twelve_cs_3d=1" in actual:
                required.add("structured")
            if "twelve_cs_float_round=1" in actual:
                required.add("float raw")
            if "float40_words=1" in actual:
                required.add("float paired structured")
            if not required.issubset(paths):
                raise RuntimeError(f"Expected VirGL compute {sorted(required)}, got {paths}")
            fused = re.findall(rf'debug A pid={pid} "VirGL fused ([^"]+)"', data)
            for row, kind in (("weighted41_words", "float structured"),
                              ("mixbits_words", "uint structured"), ("raw_mix_words", "uint raw")):
                if f"{row}=1" in actual and kind not in fused:
                    raise RuntimeError(f"Missing VirGL fused {kind} for {row}")
            if fused:
                print("Verified VirGL fused compute", ", ".join(sorted(fused)))
            print("Verified VirGL compute", ", ".join(sorted(paths)))
        if coverage and twelve:
            # D3D12 dispatch uses the shared D3D raw word path. Require
            # actual submission attempts even when VGA rejects the first tile.
            paths = re.findall(rf'debug A pid={pid} "coverage D3D ([^"]+)"', data)
            path = "raw reference tile" if coverage == "reference" else "raw software fallback"
            expected = [path]
            if "twelve_cs_3d=1" in actual:
                expected.append(path.replace("raw", "words"))
            if "twelve_cs_float_round=1" in actual:
                # The reference evaluator accepts the rounded multiply
                # and rejects the underflow on the following dispatch.
                if coverage == "reference":
                    expected.append("float reference tile")
                expected.append("float software fallback")
            if paths != expected:
                raise RuntimeError(f"Expected D3D12 compute {expected}, got {paths}")
            print("Verified D3D12 compute", ", ".join(paths))
        elif coverage:
            # Standard VGA has no Intel render engine. A hardware-mode test
            # here must prove fallback and must never claim a GPU readback.
            expected_path = "reference tile" if coverage == "reference" else "software fallback"
            for api in (("D3D9", "D3D") if program == "d3d" else ("GL",)):
                paths = re.findall(rf'debug A pid={pid} "coverage {api} ([^"]+)"', data)
                expected = [expected_path, "canvas " + expected_path, "raster " + expected_path]
                if "gradient_all_pixels=1" in actual or api in ("D3D9", "D3D"):
                    expected.append("affine " + expected_path)
                    print("Checking affine RGB", api, expected_path)
                expected.append("texture " + expected_path)
                expected.append("linear " + expected_path)
                # A failed sampler retires on the first attempt, which
                # can precede the varying-alpha draw. A successful sampler
                # must reach that draw for each filter.
                for label in ("texture alpha ", "linear alpha "):
                    if coverage == "reference" or label + expected_path in paths:
                        expected.append(label + expected_path)
                expected.append("project " + expected_path)
                expected.append("project linear " + expected_path)
                expected.append("mip " + expected_path)
                expected.append("reduce " + expected_path)
                if api in ("D3D9", "D3D") or (api == "GL" and "s3tc_quad=1" in actual):
                    expected.append("blocks " + expected_path)
                    print("Checking DXT sampling", api, expected_path)
                if api in ("D3D9", "D3D") or (api == "GL" and
                        ("srgb_point=1" in actual or "srgb_second_pass=1" in actual)):
                    expected.append("srgb " + expected_path)
                    print("Checking sRGB sampling", api, expected_path)
                if api == "GL" and "z_shadow_direct=1" in actual:
                    expected.extend(["depth fetch " + expected_path, "shadow fetch " + expected_path])
                if api in ("D3D9", "D3D") or (api == "GL" and "pair_swap=1" in actual):
                    expected.append("multi " + expected_path)
                    expected.append("pixel " + expected_path)
                    print("Checking two texture reads and fragment arithmetic", api, expected_path)
                if api == "D3D":
                    expected.append("fetch " + expected_path)
                    expected.append("block fetch " + expected_path)
                    expected.append("words " + expected_path)
                    expected.append("pair " + expected_path)
                    expected.append("float " + expected_path)
                    if coverage == "reference" or "raw " + expected_path in paths:
                        expected.append("raw " + expected_path)
                    print("Checking integer and floating-point compute", expected_path)
                print("Checking affine, mipmapped and perspective RGBA sampling", api, expected_path)
                if sorted(paths) != sorted(expected):
                    raise RuntimeError(f"Expected {api} {expected}, got {paths}")
                print(f"Verified {api} 32x32, 64x64 and signed raster {expected_path}")
        if virgl and blend:
            reports = re.findall(rf'debug A pid={pid} "(Direct3D ordered [^"]+)"', data)
            # Five state/constant checks, a flushed prefix followed by
            # software replay and two three-strip depth-tested scenes.
            report = ("Direct3D ordered submits=10 triangles=24 depth=12 "
                      "reads=7 direct=1 replays=1")
            if sampled:
                # The full image, its replacement, a one-level view, the
                # restored full chain and the translucent replacement.
                report = ("Direct3D ordered submits=25 triangles=54 depth=22 reads=19 "
                          "direct=2 replays=2 textures=5 levels=13 sampled=30")
            if "tex_tint=1" in expected:
                # The translucent copy, destination-alpha draws, interpolated
                # tints and alpha-only mask now use the same five uploads.
                # The .003 tint must retain full precision in software.
                report = ("Direct3D ordered submits=34 triangles=72 depth=22 reads=27 "
                          "direct=2 replays=2 textures=5 levels=13 sampled=42")
            if "tex_bc3=1" in expected:
                # Each narrow image has two levels, two uploads, three
                # sampled quads and one render into its packed base.
                # Three decoded BC images add one sampled quad each.
                report = ("Direct3D ordered submits=49 triangles=102 depth=22 reads=42 "
                          "direct=2 replays=2 textures=14 levels=28 sampled=66")
            if "tex_linear_again=1" in expected:
                # One BC3 sRGB draw and three draws of the same pixels
                # across linear, sRGB and linear views.
                report = ("Direct3D ordered submits=53 triangles=110 depth=22 reads=46 "
                          "direct=2 replays=2 textures=18 levels=32 sampled=74")
            if "om_d16_codes=1" in expected:
                # The three D16 strips share a device submission and resolve.
                report = ("Direct3D ordered submits=54 triangles=116 depth=28 reads=47 "
                          "direct=2 replays=2 textures=18 levels=32 sampled=74")
            if "om_stencil_codes=1" in expected:
                # The masked pair resolves together, then stencil alone
                # changes the packed image with depth testing disabled.
                report = ("Direct3D ordered submits=56 triangles=122 depth=32 reads=49 "
                          "direct=2 replays=2 textures=18 levels=32 sampled=74")
            if resized:
                # Both the post-flush fractional color and the modulated
                # alpha now use float inputs. Only the clip case replays.
                report = ("Direct3D ordered submits=61 triangles=136 depth=40 reads=54 "
                          "direct=3 replays=1 textures=18 levels=32 sampled=76")
            required = [report] * 3
            if "om_outputs=1" in expected:
                # One strip in eight slices. D3D11 also routes a sparse
                # output to slot seven and reverses seven writable slots.
                ten = ("Direct3D ordered submits=69 triangles=152 depth=40 reads=62 "
                       "direct=3 replays=1 textures=18 levels=32 sampled=76")
                eleven = ("Direct3D ordered submits=77 triangles=168 depth=40 reads=70 "
                          "direct=3 replays=1 textures=18 levels=32 sampled=76")
                if "om_pair_codes=1" in expected:
                    # Two passing D24S8 outputs, then one staged output
                    # before replay when the next color exceeds one.
                    ten = ("Direct3D ordered submits=72 triangles=158 depth=46 reads=65 "
                           "direct=3 replays=2 textures=18 levels=32 sampled=76")
                    eleven = ("Direct3D ordered submits=80 triangles=174 depth=46 reads=73 "
                              "direct=3 replays=2 textures=18 levels=32 sampled=76")
                if "tex_bc5_rows=1" in expected:
                    # Each BC4/BC5 variant samples three times from one
                    # three-level image. One wide signed texture and two
                    # identically stored, differently typed images follow.
                    ten = ("Direct3D ordered submits=87 triangles=188 depth=46 reads=80 "
                           "direct=3 replays=2 textures=25 levels=47 sampled=106")
                    eleven = ("Direct3D ordered submits=95 triangles=204 depth=46 reads=88 "
                              "direct=3 replays=2 textures=25 levels=47 sampled=106")
                if "tex_r32f=1" in expected:
                    # Each odd-width image is read three times. A one-texel
                    # update invalidates its two levels for the fourth draw.
                    ten = ("Direct3D ordered submits=103 triangles=220 depth=46 reads=96 "
                           "direct=3 replays=2 textures=33 levels=63 sampled=138")
                    eleven = ("Direct3D ordered submits=111 triangles=236 depth=46 reads=104 "
                              "direct=3 replays=2 textures=33 levels=63 sampled=138")
                if "tex_rg11b10=1" in expected:
                    # Four more packed inputs, each sampled in three
                    # ways and again after replacing the final texel.
                    ten = ("Direct3D ordered submits=119 triangles=252 depth=46 reads=112 "
                           "direct=3 replays=2 textures=41 levels=79 sampled=170")
                    eleven = ("Direct3D ordered submits=127 triangles=268 depth=46 reads=120 "
                              "direct=3 replays=2 textures=41 levels=79 sampled=170")
                if "tex_max_mix=1" in expected:
                    # Four LOD clamps reuse the bound three-level view.
                    ten = ("Direct3D ordered submits=123 triangles=260 depth=46 reads=116 "
                           "direct=3 replays=2 textures=41 levels=79 sampled=178")
                    eleven = ("Direct3D ordered submits=131 triangles=276 depth=46 reads=124 "
                              "direct=3 replays=2 textures=41 levels=79 sampled=178")
                if "tex_one_min=1" in expected:
                    # Eight strips in the full view and two in the
                    # single-level view change only the sampler.
                    ten = ("Direct3D ordered submits=133 triangles=280 depth=46 reads=126 "
                           "direct=3 replays=2 textures=41 levels=79 sampled=198")
                    eleven = ("Direct3D ordered submits=141 triangles=296 depth=46 reads=134 "
                              "direct=3 replays=2 textures=41 levels=79 sampled=198")
                if "tex_border_restore=1" in expected:
                    # Three narrow views, two full-border colors, a restore
                    # and a filtered edge all reuse their current image.
                    ten = ("Direct3D ordered submits=140 triangles=294 depth=46 reads=133 "
                           "direct=3 replays=2 textures=41 levels=79 sampled=212")
                    eleven = ("Direct3D ordered submits=148 triangles=310 depth=46 reads=141 "
                              "direct=3 replays=2 textures=41 levels=79 sampled=212")
                if "tex_once_linear=1" in expected:
                    ten = ("Direct3D ordered submits=142 triangles=298 depth=46 reads=135 "
                           "direct=3 replays=2 textures=41 levels=79 sampled=216")
                    eleven = ("Direct3D ordered submits=150 triangles=314 depth=46 reads=143 "
                              "direct=3 replays=2 textures=41 levels=79 sampled=216")
                if "om_products_perspective=1" in expected:
                    # Two untextured products per API. The second has
                    # nonuniform clip W and enabled blending.
                    ten = ("Direct3D ordered submits=144 triangles=302 depth=46 reads=137 "
                           "direct=3 replays=2 textures=41 levels=79 sampled=216")
                    eleven = ("Direct3D ordered submits=152 triangles=318 depth=46 reads=145 "
                              "direct=3 replays=2 textures=41 levels=79 sampled=216")
                if "tex_dual_alias=1" in expected:
                    # Two single-level views, then the same base view
                    # in both slots. Only the second upload changes.
                    ten = ("Direct3D ordered submits=146 triangles=306 depth=46 reads=139 "
                           "direct=3 replays=2 textures=44 levels=82 sampled=220")
                    eleven = ("Direct3D ordered submits=154 triangles=322 depth=46 reads=147 "
                              "direct=3 replays=2 textures=44 levels=82 sampled=220")
                if "tex_dual_linear_a=1" in expected:
                    # Two more draws alternate the linear sampler.
                    # Both slots retain the single base view.
                    ten = ("Direct3D ordered submits=148 triangles=310 depth=46 reads=141 "
                           "direct=3 replays=2 textures=44 levels=82 sampled=224")
                    eleven = ("Direct3D ordered submits=156 triangles=326 depth=46 reads=149 "
                              "direct=3 replays=2 textures=44 levels=82 sampled=224")
                if "tex_tint_product=1" in expected:
                    # Each order of the three-factor product adds a
                    # strip and a read. Both slots still use the base view.
                    ten = ("Direct3D ordered submits=150 triangles=314 depth=46 reads=143 "
                           "direct=3 replays=2 textures=44 levels=82 sampled=228")
                    eleven = ("Direct3D ordered submits=158 triangles=330 depth=46 reads=151 "
                              "direct=3 replays=2 textures=44 levels=82 sampled=228")
                if "om_copy_border=1" in expected:
                    # One new draw and eight copies per API. The border
                    # case needs one read. The first depth round trip
                    # still has a live temporary when staging begins.
                    ten = ("Direct3D ordered submits=151 triangles=316 depth=46 reads=145 "
                           "direct=3 replays=2 textures=44 levels=82 sampled=228 copies=8")
                    eleven = ("Direct3D ordered submits=159 triangles=332 depth=46 reads=153 "
                              "direct=3 replays=2 textures=44 levels=82 sampled=228 copies=8")
                if "tex_copy_narrow=1" in expected:
                    # Three odd-width source/destination pairs, including
                    # the preserved bytes on both sides of each transfer.
                    ten = ("Direct3D ordered submits=154 triangles=322 depth=46 reads=151 "
                           "direct=3 replays=2 textures=44 levels=82 sampled=228 copies=11")
                    eleven = ("Direct3D ordered submits=162 triangles=338 depth=46 reads=159 "
                              "direct=3 replays=2 textures=44 levels=82 sampled=228 copies=11")
                if "tex_strip_mip=1" in expected:
                    # Three draws share a full 1D chain. A middle edit
                    # replaces that chain, then a one-level view replaces it.
                    ten = ("Direct3D ordered submits=159 triangles=332 depth=46 reads=156 "
                           "direct=3 replays=2 textures=47 levels=89 sampled=238 copies=11")
                    eleven = ("Direct3D ordered submits=167 triangles=348 depth=46 reads=164 "
                              "direct=3 replays=2 textures=47 levels=89 sampled=238 copies=11")
                if "tex_dual_clamp=1" in expected:
                    # Four mip draws and six addressing draws reuse
                    # two full three-level bindings.
                    edges = 6 * int("tex_dual_edges_zero=1" in expected)
                    def ordered(extra):
                        n = edges + extra
                        return (f"Direct3D ordered submits={163+n} triangles={340+2*n} depth=46 "
                                f"reads={160+n} direct=3 replays=2 textures=49 levels=95 "
                                f"sampled={246+2*edges} copies=11")
                    ten, eleven = ordered(0), ordered(8)
                required = [ten, ten, eleven]
            if (reports != required or "VirGL frame client=64x48 at 200,200 fenced" not in data
                    or "VirGL frame present failed" in data or "VirGL client restore failed" in data):
                raise RuntimeError(f"Unexpected D3D10/11 device blending: {reports}")
            print("Verified D3D10, D3D10.1 and D3D11 ordered blending", required[0])
            if "om_outputs=1" in expected:
                print("Verified D3D11 sparse and reversed targets", required[2])
        elif virgl and program == "d3d":
            check_virgl_draw(data, 6)
        elif virgl and twelve:
            reports = re.findall(rf'debug A pid={pid} "(Direct3D 12 frames [^"]+)"', data)
            if "twelve_sample_reupload_once=1" in expected:
                # The original sum has a null first SRV. The three
                # additional draws use two distinct views, a null second
                # view and an alias. All reuse the uploaded textures.
                pairs = 3 if "twelve_pair_alias=1" in expected else 0
                pairs += int("twelve_pair_mixed=1" in expected)
                pairs += int("twelve_pair_tint_first=1" in expected)
                pairs += int("twelve_pair_tint_product=1" in expected)
                # The boxed and whole surface copies each have an explicit
                # readback, with a partial clear preparing the boxed source.
                copies = 2 if "twelve_copy_whole_color=1" in expected else 0
                # Seven CBV quads include one new texture. Eight typed
                # buffer quads produce uniform colors. Each screen axis
                # lookup uses one more texture and two triangles.
                cbv = int("twelve_cb_release=1" in expected)
                buffers = int("twelve_buf_release=1" in expected)
                indexed = buffers + int("twelve_buf_vertical=1" in expected)
                # Raw and structured views add ten uniform draws
                # and one per-column lookup for each address mode.
                words = int("twelve_word_release=1" in expected)
                # A raw UAV write feeds one more SV_Position-indexed draw.
                indexed += 2 * words + int("twelve_word_compute_pixels=1" in expected)
                # Two depth-tested strips and nine rows include one
                # vertex-only lookup. Two further rows use mips on just
                # one of two units and require a second view of the plane.
                strip = int("twelve_strip_release=1" in expected)
                mip_pair = int("twelve_strip_pair_first=1" in expected)
                quads = pairs + 7 * cbv + 8 * buffers + 10 * words + indexed
                # Three blended draws restore the plane's full chain.
                # Two aliased ranges share the existing full ramp, then
                # both ranges are uploaded again after the boxed update.
                filtered = int("twelve_strip_blend_both=1" in expected)
                aliases = int("twelve_strip_alias_again=1" in expected)
                edges = int("twelve_strip_edges_sum=1" in expected)
                extra_draws = 3 * filtered + 4 * aliases + 4 * edges
                extra_uploads = filtered + 2 * aliases
                quads += 11 * strip + 2 * mip_pair + extra_draws
                # Two indirect passes clear and resolve the target. Reducing
                # the count for the second leaves just one indexed triangle.
                indirect = int("twelve_indirect_count=1" in expected)
                surfaces = pairs + copies + cbv + buffers + words + 2 * (strip + indirect)
                expected_report = (f"Direct3D 12 frames clears={384+surfaces} rectangles={7+copies//2} "
                                   f"reads={383+surfaces} direct=7 "
                                   f"draws={411+quads+3*indirect} triangles={818+2*quads+3*indirect} "
                                   f"software=0 textures={109+cbv+indexed+6*strip+mip_pair+extra_uploads} "
                                   f"textured={363+pairs+cbv+indexed+10*strip+2*mip_pair+extra_draws} "
                                   f"depth={23+2*strip} zclears={10+strip} zreads={11+strip} "
                                   "blends=5 stencil=6 sclears=2")
                if copies:
                    expected_report += f" copies={copies}"
            elif "twelve_mip_rgba_border=1" in expected:
                # Swap border colors on the same view in all 25 formats.
                expected_report = ("Direct3D 12 frames clears=382 rectangles=7 reads=384 direct=7 "
                                   "draws=401 triangles=800 software=8 textures=109 textured=361 "
                                   "depth=19 zclears=10 zreads=11 blends=2 stencil=5 sclears=2")
            elif "twelve_mip_rgba_mixed=1" in expected:
                # Two mixed-filter draws per format and four more
                # on each BC4/BC5 variant. All reuse existing uploads.
                expected_report = ("Direct3D 12 frames clears=332 rectangles=7 reads=334 direct=7 "
                                   "draws=351 triangles=700 software=8 textures=109 textured=311 "
                                   "depth=19 zclears=10 zreads=11 blends=2 stencil=5 sclears=2")
            elif "twelve_mip_rgba_limits=1" in expected:
                # Two additional sampled draws per format, using the
                # same full and restricted images as the adjacent draws.
                expected_report = ("Direct3D 12 frames clears=266 rectangles=7 reads=268 direct=7 "
                                   "draws=285 triangles=568 software=8 textures=109 textured=245 "
                                   "depth=19 zclears=10 zreads=11 blends=2 stencil=5 sclears=2")
            elif "twelve_mip_rg11b10=1" in expected:
                # The two RGBA16 formats, RGB10A2 and R11G11B10 add
                # 28 textured quads and 16 uploads across mip views.
                expected_report = ("Direct3D 12 frames clears=216 rectangles=7 reads=218 direct=7 "
                                   "draws=235 triangles=468 software=8 textures=109 textured=195 "
                                   "depth=19 zclears=10 zreads=11 blends=2 stencil=5 sclears=2")
            elif "twelve_mip_r32f=1" in expected:
                # Each of the five additional typed images is drawn seven
                # times with three view ranges and a write to level zero.
                expected_report = ("Direct3D 12 frames clears=188 rectangles=7 reads=190 direct=7 "
                                   "draws=207 triangles=412 software=8 textures=93 textured=167 "
                                   "depth=19 zclears=10 zreads=11 blends=2 stencil=5 sclears=2")
            elif "twelve_mip_bc5s=1" in expected:
                # BC4 and BC5 each add two typed chains. Each chain
                # contributes eight quads and four uploads, including
                # replacement after the level-zero block copy.
                expected_report = ("Direct3D 12 frames clears=153 rectangles=7 reads=155 direct=7 "
                                   "draws=172 triangles=342 software=8 textures=73 textured=132 "
                                   "depth=19 zclears=10 zreads=11 blends=2 stencil=5 sclears=2")
            elif large_twelve and "twelve_outputs_release=1" in expected:
                # Eight outputs, seven reversed, two pairs sharing depth
                # and one sparse write. The product needs a single CPU draw.
                # Each of the two depth surfaces starts with a clear. The
                # second pair and final detach each resolve depth once.
                # The mixed format probe also sends all eight outputs to
                # a range with just one real image in the last slot.
                draws = ("draws=140 triangles=278" if "twelve_outputs_null_writes=1" in expected
                         else "draws=139 triangles=276")
                expected_report = ("Direct3D 12 frames clears=121 rectangles=7 reads=123 direct=7 "
                                   f"{draws} software=8 textures=57 textured=100 "
                                   "depth=19 zclears=10 zreads=11 blends=2 stencil=5 sclears=2")
            elif twelve_depth and "twelve_ds_restored=1" in expected:
                # Five stencil draws include two without depth testing.
                # Switching to packed depth resolves the prior D32 image.
                # A plane copy and a nonlinear draw each read packed depth.
                # The large flip adds a full clear, a rectangle, one
                # staging copy and a direct swap on the resized chain.
                counts = ("clears=113 rectangles=7 reads=115 direct=7" if large_twelve else
                          "clears=112 rectangles=6 reads=114 direct=6")
                # The scissored fractional tint reuses the same texture.
                draws = ("draws=119 triangles=236 software=7 textures=57 textured=100 " if large_twelve
                         else "draws=118 triangles=234 software=7 textures=57 textured=99 ")
                expected_report = (f"Direct3D 12 frames {counts} {draws}"
                                   "depth=15 zclears=8 zreads=9 blends=1 stencil=5 sclears=2")
            elif twelve_depth and "twelve_d16_values=1" in expected:
                # Four more depth-tested quads and one scissored depth clear.
                # Preserve device color across both depth format changes.
                expected_report = ("Direct3D 12 frames clears=110 rectangles=6 reads=111 direct=6 "
                                   "draws=113 triangles=224 software=6 textures=57 textured=99 "
                                   "depth=12 zclears=6 zreads=6 blends=1")
            elif twelve_depth and "twelve_mip_sbc3=1" in expected:
                # Seven quads per chain. Each chain, including sRGB, uses
                # four device images across three mip ranges and a write.
                expected_report = ("Direct3D 12 frames clears=109 rectangles=6 reads=108 direct=6 "
                                   "draws=109 triangles=216 software=6 textures=57 textured=99 "
                                   "depth=8 zclears=3 zreads=4 blends=1")
            elif twelve_depth and "twelve_sample_a8=1" in expected:
                # Each narrow render target receives one sampled quad.
                # Two further quads sample it before and after a boxed copy.
                expected_report = ("Direct3D 12 frames clears=25 rectangles=6 reads=24 direct=6 "
                                   "draws=25 triangles=48 software=6 textures=9 textured=15 "
                                   "depth=8 zclears=3 zreads=4 blends=1")
            elif twelve_depth and "twelve_sample_modulate=1" in expected:
                # The translucent rectangle stays on the device. A constant
                # tint and two later draws reuse the new alpha texture.
                expected_report = ("Direct3D 12 frames clears=16 rectangles=3 reads=15 direct=6 "
                                   "draws=16 triangles=30 software=6 textures=3 textured=6 "
                                   "depth=8 zclears=3 zreads=4 blends=1")
            elif twelve_depth:
                # Three draws share depth between two device surfaces,
                # then three software draws consume the last color and Z.
                # Five more device draws include alpha and blue-only writes.
                expected_report = ("Direct3D 12 frames clears=15 rectangles=2 reads=14 direct=6 "
                                   "draws=15 triangles=28 software=6 textures=3 textured=5 "
                                   "depth=8 zclears=3 zreads=4 blends=1")
            elif twelve_sample:
                # The two-source expression uses software. The subsequent
                # direct samples reuse device images until the last upload.
                if "twelve_filter_pixels=1" in expected:
                    expected_report = ("Direct3D 12 frames clears=12 rectangles=2 reads=12 direct=5 "
                                       "draws=7 triangles=12 software=3 textures=3 textured=5")
                else:
                    expected_report = ("Direct3D 12 frames clears=11 rectangles=2 reads=11 direct=5 "
                                       "draws=6 triangles=10 software=3 textures=3 textured=4")
            elif twelve_draw:
                expected_report = ("Direct3D 12 frames clears=8 rectangles=2 reads=8 direct=4 "
                                   "draws=2 triangles=2 software=2")
            else:
                expected_report = "Direct3D 12 frames clears=6 rectangles=2 reads=6 direct=3"
                if reports != [expected_report]:
                    expected_report += " draws=0 triangles=0 software=0"
            if (reports != [expected_report]
                    or "VirGL frame client=80x64 at 200,200 fenced" not in data
                    or "VirGL client restore failed" in data or "VirGL frame present failed" in data):
                details = [line for line in data.splitlines() if "VirGL" in line or "Direct3D 12" in line]
                raise RuntimeError(f"Unexpected D3D12 execution: {details[-10:]}")
            print("Verified Direct3D 12 flip, resize and device readback", reports[0])
        elif virgl and program == "gl" and "list_colors=1" in expected:
            # Replacing the texture and changing the lights must keep the
            # original quad alive until the separate two-list draws.
            report = re.search(rf'debug A pid={pid} "(VirGL lists [^"]+)"', data)
            # Each directional draw must reuse the original range. Only
            # the positional light needs the general vertex equations.
            multi = "list_eight_again=1" in expected
            reused = 9 if multi else 5 if "list_relight_again=1" in expected else 2
            swaps = 3 if multi else 2
            # Updating the texture preserves the first swap. The normal
            # transform preserves the eight-light swap. Only the second
            # swap is overwritten by a full clear without a device read.
            reads = reused
            assembled = 1
            if "list_ranges=1" in expected:
                # The first CallLists assembles both halves. Nested replay
                # and the packed pair reuse them. One read per pair.
                assembled += 2
                reused += 4
                reads += 3
            counts = (f"VirGL lists assembled={assembled} reused={reused} skipped_vertices={6 * reused} "
                      f"resident_reads={reads} resident_swaps={swaps} object_replays=0")
            if (not report or report[1] != counts
                    or "VirGL scanout vertices=6 client=64x64 at 200,200 fenced" not in data
                    or "VirGL application draw vertices=6 color and depth fenced" not in data
                    or "VirGL client restore failed" in data or "VirGL present failed" in data):
                details = [line for line in data.splitlines() if "VirGL" in line or "Device frames" in line]
                raise RuntimeError(f"Unexpected display list execution: {details[-10:]}")
            print("Verified lit OpenGL geometry, scanout and readback", report[1])
        elif virgl and nine:
            # The ordinary D3D9 probe uses a hidden window. Its last device
            # draws the same light maps with both programmable and fixed
            # stages. Verify readback and execution independently of scanout.
            reports = re.findall(rf'debug A pid={pid} "(Direct3D 9 frames [^"]+)"', data)
            # Counters are process-wide. The second device adds one depth
            # clear, a color read per strip and one depth read. Switching
            # filters, changing the alpha operation and aliasing reuse both uploads.
            submits = 70 + spot_draws
            triangles = 133 + light_triangles
            reads, clears = submits, 60
            transfers = "nine_630=1" in expected
            if transfers:
                # The earlier autogen test switches to an offscreen clear.
                # Its CPU mip generator needs to read the new base level.
                submits += 2
                reads += 1
                clears += 1
            before = (f"Direct3D 9 frames presents=1 direct=0 submits={submits} triangles={triangles} "
                      f"clears={clears} reads={reads} promotions=7 demotions=2 textures=53 failed=false")
            strip_count = 11 if "nine_536=1" in expected else 10
            if "nine_540=1" in expected:
                strip_count += 3
            if "nine_550=1" in expected:
                strip_count += 3
            if "nine_547=1" in expected:
                # The seven ps_2_0 draws reuse both light map images.
                strip_count += 7
            if "nine_553=1" in expected:
                # Change the computed tint with both textures resident.
                strip_count += 2
            if "nine_565=1" in expected:
                # The vertex shader reconstructs both UV pairs.
                strip_count += 1
            if "nine_575=1" in expected:
                # The SM3 pair changes c223 and then uses vertex color.
                # All three strips reuse the two live texture views.
                strip_count += 3
            if "nine_596=1" in expected:
                # The same two images remain resident across uniform branches.
                strip_count += 4
            if "nine_599=1" in expected:
                strip_count += 2
            promotions = 9
            if transfers:
                # The initial depth clear now flushes before the switch.
                # The copies use no sampling view. Each scale and each
                # revision sampled by the device uses one snapshot.
                before += " copies=0 stretches=0 snapshots=0"
                submits += 16
                triangles += 27
                clears += 4
                reads += 14
                promotions += 8
            after = (f"Direct3D 9 frames presents=1 direct=0 submits={submits + strip_count} "
                     f"triangles={triangles + 2 * strip_count} clears={clears + 1} reads={reads + 1 + strip_count} "
                     f"promotions={promotions} demotions=2 textures=55 failed=false")
            if transfers:
                after += " copies=2 stretches=3 snapshots=7"
            if directional:
                before += " directional=12"
                after += " directional=12"
            elif "light_switch=1" in expected and reports and " directional=" in reports[0]:
                before += " directional=4"
                after += " directional=4"
            if reports != [before, after]:
                raise RuntimeError(f"Unexpected Direct3D 9 device reports: {reports}")
            print("Verified Direct3D 9 light map readback", *reports)
        elif virgl and (program == "gl" or ex or eight or legacy):
            # Require device submissions in addition to matching application
            # pixels. D3D8 and 9Ex also exercise a live swap-chain resize.
            if one:
                tag, label = "Direct3D 1 frames", "Direct3D execute buffers, branches and primary blit"
            elif two:
                tag, label = "Direct3D 2 frames", "Direct3D 2 materials, texture handles and typed vertices"
            elif three:
                tag, label = "Direct3D 3 frames", "Direct3D 3 viewport, texture and vertex buffer draws"
            elif seven:
                tag, label = "Direct3D 7 frames", "Direct3D 7 texture update and primary blit"
            elif eight:
                tag, label = "Direct3D 8 frames", "Direct3D 8 textured draw and resize"
            elif ex:
                tag, label = "Direct3D 9 frames", "Direct3D 9Ex resize and readback"
            elif large_gl:
                tag, label = "Device frames", "OpenGL large window and retained front"
            elif "window_d24s8=1" in expected:
                tag, label = "Device frames", "OpenGL D24S8 window clears and two-sided stencil"
            elif "blend_window=1" in expected:
                tag, label = "Device frames", "OpenGL indexed blending"
            elif "texbuffer_colors=1" in expected:
                tag, label = "Device frames", "OpenGL buffer textures"
            elif "intattrib_colors=1" in expected:
                tag, label = "Device frames", "OpenGL integer vertex inputs"
            elif "recttex_colors=1" in expected:
                tag, label = "Device frames", "OpenGL rectangle texture sampling"
            elif "line_colors=1" in expected:
                tag, label = "Device frames", "OpenGL 1D textures and shader sampling"
            elif "copy_colors=1" in expected:
                tag, label = "Device frames", "OpenGL framebuffer texture copies"
            elif "rectangle_colors=1" in expected:
                tag, label = "Device frames", "OpenGL pixel draws, zoom and framebuffer copies"
            elif "bitmap_colors=1" in expected:
                tag, label = "Device frames", "OpenGL raster positions and bitmap runs"
            elif "lighting_colors=1" in expected:
                tag, label = "Device frames", "OpenGL fixed-function lighting and materials"
            elif "transform_colors=1" in expected:
                tag, label = "Device frames", "OpenGL matrix stacks and transpose operations"
            elif "immediate_colors=1" in expected:
                tag, label = "Device frames", "OpenGL immediate vertices, rectangles and interleaved arrays"
            elif "multi_product=1" in expected:
                tag, label = "Device frames", "OpenGL fixed-function multitexturing"
            elif "binding_link=1" in expected:
                tag, label = "Device frames", "GLSL sampler and uniform block bindings"
            elif "locations_link=1" in expected:
                tag, label = "Device frames", "GLSL explicit locations and matrix array fetch"
            elif "vertex_names=1" in expected:
                tag, label = "Device frames", "OpenGL shared vertex bindings and packed formats"
            elif "replay_colors=1" in expected:
                tag, label = "Device frames", "OpenGL transform feedback replay"
            elif "compute_colors=1" in expected:
                tag, label = "Device frames", "OpenGL shader storage as vertex colors and texture coordinates"
            elif "storage_names=1" in expected:
                tag, label = "Device frames", "OpenGL persistent vertex, index and pixel buffers"
            elif "affine_pixels=1" in expected:
                tag, label = "Device frames", "OpenGL rectangular vertex transforms"
            elif "rgtc_formats=1" in expected:
                tag, label = "Device frames", "OpenGL RGTC filtering, block updates and mip tails"
            elif "rg_colors=1" in expected:
                tag, label = "Device frames", "OpenGL R8, RG8 and named texture replacement"
            elif "texture_names=1" in expected:
                tag, label = "Device frames", "OpenGL named immutable texture replacement"
            elif "pixel_buffers=1" in expected:
                tag, label = "Device frames", "OpenGL pixel buffer upload, update and readback"
            elif "context_attribs=1" in expected:
                tag, label = "Device frames", "OpenGL shared texture generations and context teardown"
            elif "indirect_bindings=1" in expected:
                tag, label = "Device frames", "OpenGL base offsets and indirect batches"
            elif "sampler_names=1" in expected:
                tag, label = "Device frames", "OpenGL sampler changes on a single texture"
            else:
                tag, label = "Device frames", "OpenGL flush, fence, finish and readback"
            reports = list(re.finditer(rf'debug A pid={pid} "({tag} [^"]+)"', data))
            if not reports:
                details = [line for line in data.splitlines() if "VirGL" in line or tag in line]
                raise RuntimeError(f"Missing {tag} report: {details[-10:]}")
            report = reports[-1] if seven else reports[0]
            counters = dict(re.findall(r"(\w+)=(\w+)", report[1]))
            size = "80x64" if (legacy or eight or ex) else "64x64"
            region = "801x601 at 64,64" if large_gl else f"{size} at 200,200"
            if (f"VirGL frame client={region} fenced" not in data
                    or "VirGL client restore failed" in data
                    or "VirGL frame present failed" in data):
                details = [line for line in data.splitlines() if "VirGL" in line or tag in line]
                raise RuntimeError(f"Missing or failed frame presentation: {details[-10:]}")
            expected_counts = dict(direct="1", demotions="0", failed="false")
            # With the list renderer installed, the first clear stays on
            # the CPU until a draw selects the retained frame transport.
            if one:
                # The taken branch skips one pair. Matrix tests add two
                # clears and three full readbacks of transformed quads.
                matrices = "one_matrix_retained=1" in expected
                submits = "9" if matrices else "4"
                expected_counts.update(presents="1", submits=submits, triangles="12" if matrices else "6",
                                       clears="3" if matrices else "1", reads=submits, promotions="1", textures="0")
            elif two:
                # Readback flushes the command stream, including when a
                # material clear is its only command. Two clears and seven
                # draws each have their own read.
                expected_counts.update(presents="1", submits="9", triangles="14", clears="2",
                                       reads="9", promotions="1", textures="2")
            elif three:
                # The inset clear submits one scissored triangle. Each
                # pair of textured, immediate, strided and buffer draws adds four.
                # The material clear adds one independent read and flush.
                material = "three_material_clear=1" in expected
                submits = "10" if material else "9"
                expected_counts.update(presents="1", submits=submits, triangles="17", clears="4" if material else "3",
                                       reads=submits, promotions="1", textures="2")
            elif seven and "seven_z_near=1" in expected:
                # The process totals are cumulative. Check D16 and D24S8
                # independently before the final textured primary blit.
                if len(reports) != 3:
                    raise RuntimeError(f"Expected three Direct3D 7 device reports: {[r[1] for r in reports]}")
                # Four D24S8 strips and two clears at 0.75 use six
                # submissions. Both clears rasterize the odd depth code.
                for r, counts in zip(reports, [(6, 8, 2, 7, 1), (12, 18, 2, 15, 2)]):
                    stage = dict(re.findall(r"(\w+)=(\w+)", r[1]))
                    wanted = dict(zip(("submits", "triangles", "clears", "reads", "promotions"), map(str, counts)))
                    wanted.update(presents="0", direct="0", textures="0", demotions="0", failed="false")
                    if not wanted.items() <= stage.items():
                        raise RuntimeError(f"Unexpected depth submissions: {[item[1] for item in reports]}")
                    print("Verified depth and color transfers", r[1])
                if "seven_vb_final_draw=1" in expected:
                    # Four color draws, one textured buffer draw and the
                    # final indexed buffer draw each have a separate read.
                    expected_counts.update(presents="1", submits="21", triangles="36", clears="5",
                                           reads="24", promotions="3", textures="3")
                    label = "Direct3D 7 vertex buffers, strided input and primary blit"
                else:
                    expected_counts.update(presents="1", submits="15", triangles="24", clears="4",
                                           reads="18", promotions="3", textures="2")
            elif seven:
                expected_counts.update(presents="1", submits="3", triangles="6", clears="2",
                                       reads="3", promotions="1", textures="2")
            elif large_ex and "ex_534=1" in expected:
                # The two light map uploads serve the sum, product,
                # coordinate and filter changes, restoration and aliased draw.
                expected_counts.update(presents="2", direct="2", submits="34", triangles="74",
                                       clears="8", reads="37", promotions="5", textures="6")
            elif large_ex and "ex_once_restore=1" in expected:
                expected_counts.update(presents="2", direct="2", submits="26", triangles="58",
                                       clears="8", reads="29", promotions="4", textures="4")
            elif large_ex and "ex_border_srgb=1" in expected:
                # The first border draw shares the sRGB image and
                # the last two share the linear one.
                expected_counts.update(presents="2", direct="2", submits="23", triangles="52",
                                       clears="8", reads="26", promotions="4", textures="4")
            elif large_ex and "ex_mip_floor=1" in expected:
                # Enabling mip filtering uploads the second level. The
                # next two filter changes reuse the same texture.
                expected_counts.update(presents="2", direct="2", submits="20", triangles="46",
                                       clears="8", reads="23", promotions="4", textures="4")
            elif large_ex:
                # ResetEx replaces the small surface with a fresh one.
                # A clear and a solid quad precede readback and PresentEx.
                expected_counts.update(presents="2", direct="2", submits="17", triangles="40",
                                       clears="8", reads="20", promotions="4", textures="3")
            elif ex and "ex_d24_odd=1" in expected:
                # Seven strips, one rectangular stencil clear and three
                # full clears of odd D24 codes add eighteen triangles.
                expected_counts.update(presents="1", submits="16", triangles="38", clears="7",
                                       reads="19", promotions="3", textures="3")
            elif ex and "ex_d16_restore=1" in expected:
                # The two nearly equal draws share a submission, then
                # rebinding uploads the previously resolved D16 codes.
                expected_counts.update(presents="1", submits="10", triangles="20", clears="5",
                                       reads="11", promotions="2", textures="3")
            elif ex and "ex_linear_again=1" in expected:
                # The sampler toggles sRGB twice with the texture bound.
                expected_counts.update(presents="1", submits="8", triangles="14", clears="4",
                                       reads="8", promotions="2", textures="3")
            elif ex and "ex_z_reject=1" in expected:
                # The same textured quad must fail and then pass the depth
                # test without a second texture upload after a Z-only clear.
                expected_counts.update(presents="1", submits="6", triangles="10", clears="4",
                                       reads="6", promotions="2", textures="1")
            elif eight and "eight_534=1" in expected:
                expected_counts.update(presents="1", submits="19", triangles="36", clears="2",
                                       reads="19", promotions="3", textures="4")
            elif eight and "eight_once=1" in expected:
                expected_counts.update(presents="1", submits="11", triangles="20", clears="2",
                                       reads="11", promotions="2", textures="2")
            elif eight and "eight_border_color=1" in expected:
                expected_counts.update(presents="1", submits="10", triangles="18", clears="2",
                                       reads="10", promotions="2", textures="2")
            elif eight and "eight_managed_floor=1" in expected:
                # The managed level and sampler clamp share one chain.
                expected_counts.update(presents="1", submits="9", triangles="16", clears="2",
                                       reads="9", promotions="2", textures="2")
            elif eight or ex:
                # A single upload serves both address modes. The D3D8
                # probe also reads back the initial solid clear.
                expected_counts.update(presents="1", submits="5", triangles="8", clears="2",
                                       reads="5" if eight else "4", promotions="2", textures="1")
            elif "vertex_names=1" in expected:
                # Each of two indexed draws instances a quad twice.
                # Reading both halves together submits one device stream.
                expected_counts.update(presents="1", submits="1", triangles="8", clears="0",
                                       reads="1", promotions="1", textures="0")
            elif large_gl and "tint_precision=1" in expected:
                # The float and packed quads share one stream and texture.
                expected_counts.update(presents="3", direct="3", submits="3", triangles="6",
                                       clears="2", reads="1", promotions="1", textures="1")
            elif large_gl:
                expected_counts.update(presents="2", direct="2", submits="2", triangles="2",
                                       clears="1", reads="0", promotions="1", textures="0")
            elif "window_d24s8=1" in expected:
                # Four strips, two odd D24 clears and one masked clear
                # each use two triangles. Two full stencil clears use
                # the clear command. Six packed reads and one color read.
                expected_counts.update(presents="1", submits="6", triangles="14", clears="2",
                                       reads="7", promotions="1", textures="0")
            elif "blend_window=1" in expected:
                # Two immediate quads, each with two triangles routed to
                # two targets. One more submission draws both window quads.
                expected_counts.update(presents="1", submits="9", triangles="12", clears="0",
                                       reads="9", promotions="1", textures="0")
            elif "locations_link=1" in expected:
                # Two passes per offscreen strip and one window submission.
                # The packed strip also reads back depth/stencil once.
                packed = "array_depth_stencil=1" in expected
                expected_counts.update(presents="1", submits="5" if packed else "3",
                                       triangles="12" if packed else "8", clears="0",
                                       reads="6" if packed else "3", promotions="1", textures="0")
            elif "texbuffer_colors=1" in expected:
                # The word checks add two strips around a live update
                # and one more strip after deletion of the buffer name.
                words = "texbuffer_words=1" in expected
                expected_counts.update(presents="1", submits="5" if words else "3",
                                       triangles="14" if words else "8", clears="0",
                                       reads="5" if words else "3", promotions="1", textures="0")
            elif "intattrib_colors=1" in expected:
                # Each readback finishes two instanced triangle strips.
                # Clipping the tall strips adds one triangle per instance.
                passes = 5 if "iu_changed=1" in expected else 3
                clipped = int("flat_integer_clip=1" in expected)
                reads = str(passes + clipped)
                expected_counts.update(presents="1", submits=reads, triangles=str(4*passes + 6*clipped),
                                       clears="0", reads=reads, promotions="1", textures="0")
            elif "stream_words=1" in expected:
                expected_counts.update(presents=str(stream_frames), direct=str(stream_frames),
                                       submits=str(6*stream_frames+1), triangles=str(15*stream_frames+4), clears="0",
                                       reads="1", promotions="1", textures="0", snapshots="0")
            elif any(key in expected for key in ("storage_names=1", "compute_colors=1", "replay_colors=1")):
                # One read submits all four triangles.
                expected_counts.update(presents="1", submits="1", triangles="4", clears="0",
                                       reads="1", promotions="1", textures="0")
            elif "affine_pixels=1" in expected:
                # The first window presents two transformed quads. The
                # second window exercises fragment derivatives on the CPU.
                expected_counts.update(presents="1", submits="1", triangles="4", clears="0",
                                       reads="1", promotions="1", textures="0")
            elif "rg_colors=1" in expected:
                # Four immediate triangles write green into RG8. R8 has
                # no writable channel under the same mask. The two window
                # reads cover those textures and both RGBA versions.
                submits, triangles, textures = "6", "12", "4"
                if "offscreen_update=1" in expected:
                    # Each array draw batches two triangles. The offscreen
                    # sample and window draw share the same RG8 upload.
                    submits, triangles = "10", "20"
                if "offscreen_sbc3=1" in expected:
                    # An sRGB pair and a decoded DXT5 block are filtered
                    # into the same linear RGBA attachment.
                    submits, triangles, textures = "12", "24", "6"
                reads = submits
                if "d32f_depth=1" in expected:
                    # Three draws per depth format. Only the first two
                    # write depth and require a second plane readback.
                    submits, triangles, reads = "18", "36", "22"
                if "packed_faces=1" in expected:
                    # Three packed draws, including two-sided stencil.
                    submits, triangles, reads = "21", "42", "28"
                clears = "0"
                if "rgtc_formats=1" in expected:
                    # The RGTC draws promote the window before the
                    # existing clear, so that clear now runs on VirGL.
                    clears = "1"
                    # Each of four formats has four quads and readbacks.
                    # The first two share one image. The block replacement
                    # and the immutable mip tail each need a new upload.
                    submits, triangles, reads, textures = "37", "74", "44", "18"
                expected_counts.update(presents="1", submits=submits, triangles=triangles, clears=clears,
                                       reads=reads, promotions="1", textures=textures)
            elif "rectstream_image=1" in expected:
                expected_counts.update(presents="1", submits="2", triangles="4", clears="0",
                                       reads="1", promotions="1", textures="0", snapshots="0")
            elif "recttex_colors=1" in expected:
                expected_counts.update(presents="1", submits="2", triangles="4", clears="0",
                                       reads="2", promotions="1", textures="2", snapshots="0")
            elif "line_colors=1" in expected:
                # The second clear now batches with the sampling quad.
                expected_counts.update(presents="1", submits="7", triangles="13", clears="2",
                                       reads="5", promotions="1", textures="3", snapshots="0")
            elif "copy_colors=1" in expected:
                # Ten full copies and one patch each reverse rows with
                # one triangle. Each of three sampling draws can batch
                # with earlier window commands now that binding a view
                # no longer flushes the recorder to create a snapshot.
                expected_counts.update(presents="1", submits="19", triangles="35", clears="4",
                                       reads="13", promotions="1", textures="0", snapshots="0")
            elif "rectangle_colors=1" in expected:
                # The two repeated color images share their uploads.
                # Replaying the copy list must observe two different device
                # snapshots without reading or uploading either color image.
                expected_counts.update(presents="1", submits="12", triangles="66", clears="3",
                                       reads="9", promotions="1", textures="5", snapshots="2")
            elif "bitmap_colors=1" in expected:
                # Two five-run masks, two scissored runs and two 64-row
                # rectangles. Each run produces two triangles. Painting
                # reads the color back, then the ordinary swap goes direct.
                expected_counts.update(presents="2", submits="3", triangles="280", clears="2",
                                       reads="2", promotions="1", textures="0")
            elif "lighting_colors=1" in expected:
                # Rectangles for alpha, two sources, ambient and scaled
                # normals plus the array gradient use the vertex program.
                # A mid-strip material change requires CPU vertex lighting.
                expected_counts.update(presents="1", submits="12", triangles="32", clears="0",
                                       reads="12", promotions="1", textures="0", directional="16")
            elif "transform_colors=1" in expected:
                # Two rectangles per read. First reverse them with
                # projection, then undo the reflection in modelview.
                expected_counts.update(presents="1", submits="3", triangles="12", clears="0",
                                       reads="3", promotions="1", textures="0")
            elif "immediate_colors=1" in expected:
                # Four numeric types each draw two pairs of quads. One
                # homogeneous quad, two list-test rectangles and two
                # interleaved draws of two quads each follow.
                expected_counts.update(presents="1", submits="12", triangles="46", clears="0",
                                       reads="12", promotions="1", textures="0")
            elif "multi_product=1" in expected:
                # The mixed RGB sum and alpha product draw two extra
                # quads with two coordinates on one additional image.
                mixed = "multi_add_product=1" in expected
                reads = (9 if mixed else 7) + (2 if "multi_tinted_alpha=1" in expected else 0)
                # Defining mip one replaces each image once. The last
                # draw switches filters while keeping both uploads.
                mips = int("multi_mip_first=1" in expected)
                reads += 4 * mips + 3 * int("multi_blend_both=1" in expected)
                reads += 6 * int("multi_edge_zero=1" in expected)
                textures = (3 if mixed else 2) + 2 * mips
                expected_counts.update(presents="1", submits=str(reads), triangles=str(2 * reads + 4),
                                       clears="0", reads=str(reads), promotions="1", textures=str(textures))
            elif "binding_link=1" in expected:
                # The location probe draws and reads a blue strip before
                # the two textured strips share their submission.
                # Two RGTC quads replace one image between shader
                # draws. The last two strips use the original formats.
                extra = 2 if "binding_signed_rgtc2=1" in expected else 0
                batches = 1 + int("uniform_blue=1" in expected) + extra
                # One more untextured gradient and a full client read.
                batches += int("binding_products=1" in expected)
                batches += int("binding_product_rgba=1" in expected)
                pair = "binding_tex_mul=1" in expected
                if pair:
                    batches += 2
                    # Sampler edits reuse the two existing uploads.
                    batches += int("binding_linear_b=1" in expected)
                    batches += int("binding_linear_a=1" in expected)
                    batches += int("binding_tint_first=1" in expected)
                    batches += int("binding_tint_product=1" in expected)
                    extra += 2
                expected_counts.update(presents="1", submits=str(batches), clears="0",
                                       triangles=str(2 * (batches + 1)), reads=str(batches),
                                       promotions="1", textures=str(2 + extra))
            elif "pixel_buffers=1" in expected or "texture_names=1" in expected:
                # The recorder keeps the old device texture alive while
                # uploading its replacement. One read submits both quads.
                expected_counts.update(presents="1", submits="1", triangles="4", clears="0",
                                       reads="1", promotions="1", textures="2")
            elif "context_attribs=1" in expected:
                # Two contexts draw different generations of one texture
                # name. Both halves must survive deletion of their creators.
                expected_counts.update(presents="1", submits="2", triangles="4", clears="0",
                                       reads="1", promotions="1", textures="2")
            elif "indirect_bindings=1" in expected:
                # The seven nonempty rows contain 6, 8, 6, 4, 4, 3 and 3
                # triangles.
                expected_counts.update(presents="1", submits="1", triangles="34", clears="0",
                                       reads="1", promotions="1", textures="0")
            elif "sampler_names=1" in expected:
                # Only changes to the image need fresh uploads. Each
                # set of draws shares one color readback.
                triangles = "24" if "mip_quarter=1" in expected else "20"
                if "mip_last_only=1" in expected:
                    triangles = "32"
                mixed = "mixed_nearest=1" in expected
                if mixed:
                    triangles = "56" if "color_filtered=1" in expected else "48"
                if "once_gradient=1" in expected:
                    triangles = "72"
                expected_counts.update(presents="1", submits="2", triangles=triangles,
                                       clears="0", reads="2", promotions="1", textures="3" if mixed else "2")
            else:
                # The hidden window falls back to readback for the second swap.
                expected_counts.update(presents="2", submits="5", triangles="3", clears="3",
                                       reads="2", promotions="1")
            if (eight and "eight_536=1" in expected) or (ex and "ex_536=1" in expected):
                # RGB addition with multiplied alpha, then diffuse
                # modulation of both channels, RGB alone and alpha alone.
                quads = 4 if "eight_540=1" in expected or "ex_540=1" in expected else 1
                if "eight_550=1" in expected or "ex_550=1" in expected:
                    quads += 3
                if ex and "ex_pair_both=1" in expected:
                    # Three aliased draws bring forward the existing mip
                    # upload. Both stages share the full texture handle.
                    quads += 3 + 2 * int("ex_pair_clamp=1" in expected)
                    quads += 4 * int("ex_pair_edge_zero=1" in expected)
                if ex and "ex_547=1" in expected:
                    # 9Ex now runs the same product and sum shaders as
                    # the ordinary device, then all seven tinted draws.
                    quads += 9
                if ex and "ex_553=1" in expected:
                    quads += 2
                if ex and "ex_565=1" in expected:
                    quads += 1
                if ex and "ex_575=1" in expected:
                    quads += 3
                if ex and "ex_596=1" in expected:
                    quads += 4
                if ex and "ex_599=1" in expected:
                    quads += 2
                for field, extra in (("submits", quads), ("triangles", 2 * quads), ("reads", quads)):
                    expected_counts[field] = str(int(expected_counts[field]) + extra)
            if ex and "ex_630=1" in expected:
                # Same transfers as classic 9, plus ColorFill on the
                # retained target and the resized back buffer around ResetEx.
                for field, extra in (("submits", 17), ("triangles", 27), ("clears", 6),
                                     ("reads", 16), ("promotions", 10)):
                    expected_counts[field] = str(int(expected_counts[field]) + extra)
                expected_counts.update(copies="2", stretches="3", snapshots="7")
                label += " with render-target copies and filtering"
            # Each viewport lighting check reads the whole target after
            # one independent quad, including both Execute calls on 1.
            light_draws = 0
            if (one and "one_light_transform=1" in expected) or (two and "two_light_cyan=1" in expected):
                light_draws = 2
            elif three and "three_light_parallel=1" in expected:
                light_draws = 12 + int("three_light_legacy_range=1" in expected)
                light_draws += int("three_light_gradient=1" in expected)
            if light_draws:
                for field, extra in (("submits", light_draws), ("triangles", 2 * light_draws), ("reads", light_draws)):
                    expected_counts[field] = str(int(expected_counts[field]) + extra)
                label += " with viewport lighting"
            if ((three and "three_pair_wrap=1" in expected)
                    or (seven and "seven_pair_wrap=1" in expected)):
                # Each indexed quad is followed by a full read. Only
                # the light map and its revision add uploads. The alias
                # draw uses the original image with two sampler bindings.
                quads = 9 if "three_pair_mixed=1" in expected or "seven_pair_mixed=1" in expected else 8
                quads += int("three_pair_tinted=1" in expected or "seven_pair_tinted=1" in expected)
                if "three_pair_zero=1" in expected or "seven_pair_zero=1" in expected:
                    quads += 2
                for field, extra in (("submits", quads), ("triangles", 2 * quads), ("reads", quads), ("textures", 2)):
                    expected_counts[field] = str(int(expected_counts[field]) + extra)
                label += " with two-stage light maps"
            if spot_draws:
                for field, extra in (("submits", spot_draws), ("triangles", light_triangles), ("reads", spot_draws)):
                    expected_counts[field] = str(int(expected_counts[field]) + extra)
                if ex:
                    # The spotlights promote the original back buffer
                    # before the occlusion queries resume CPU writes.
                    expected_counts["promotions"] = str(int(expected_counts["promotions"]) + 1)
                label += " with spotlights"
            if directional:
                # Two eight-light strips and four one-light strips.
                expected_counts["directional"] = "12"
            elif two and "two_light_cyan=1" in expected:
                expected_counts["directional"] = "2"
            elif three and "three_light_parallel=1" in expected:
                # Red, pair, restored pair, green and parallel point.
                expected_counts["directional"] = "12" if "three_light_gradient=1" in expected else "10"
            if not expected_counts.items() <= counters.items():
                raise RuntimeError(f"Unexpected retained submissions: {report[1]}")
            print("Verified", label, report[1])
        label = f"{program} {gl_arch}" if program == "gl" else program
        matched = (len(actual) - int(limited) - int(extended) - int(floored) - int(extra_level)
                   - len(packed_differences) - len(line_differences) - int(rect_level) - int(rect_storage) - len(indexed_differences)
                   - len(replay_differences) - len(buffer_differences) - int(high_zero)
                   - len(uniform_differences) - int(overshoot))
        print(f"Matched {matched} Windows {label} results and verified process cleanup")
        if extra_level:
            print("WARP accepted a fifth mip at width eight. Verified E_INVALIDARG on DeadOS.")
        if overshoot:
            print("Windows exceeded 1.0 for UINT_MAX. Verified normalized uint vertex attributes on DeadOS.")
        if high_zero:
            print("Windows returned zero for 0xff000000. Verified all 32 uniform bits on DeadOS.")
        if uniform_differences:
            print("Verified unsigned uniform readback separately for", ", ".join(uniform_differences))
        if replay_differences:
            print("Verified OpenGL transform feedback rules separately for", ", ".join(replay_differences))
        if buffer_differences:
            print("Verified OpenGL buffer texture detachment separately for", ", ".join(buffer_differences))
        if indexed_differences:
            print("Verified OpenGL indexed buffer rules separately for", ", ".join(indexed_differences))
        if rect_storage:
            print("Windows accepted two immutable rectangle levels. Verified INVALID_OPERATION on DeadOS.")
        if rect_level:
            print("Windows accepted rectangle level one. Verified INVALID_VALUE on DeadOS.")
        if line_differences:
            print("Windows returned INVALID_ENUM on", ", ".join(line_differences),
                  "and DeadOS returned INVALID_OPERATION for the incompatible named targets.")
        if packed_differences:
            print("Windows differed on", ", ".join(packed_differences),
                  "and DeadOS preserved both D24S8 words on draw and copy.")
        if floored:
            print("Windows rounded the -1.875 list offset to -2. Verified OpenGL truncation to -1 on DeadOS.")
        if extended:
            print("Spotlight inner cone differed from Windows (RGB 116,255,51). "
                  "Verified the documented limit on DeadOS (RGB 80,192,51).")
        if limited:
            print("Verified optional compute support is advertised by WARP and not advertised by DeadOS")
        if large_gl and virgl:
            # Exercise the lazy snapshot's device and backing teardown.
            input_command("system_powerdown", 1.5)
            key("ret")
            if vm.wait(timeout=30) != 0:
                raise RuntimeError(f"QEMU exited with status {vm.returncode}")
            log = serial.read_text(errors="replace")
            cursor = re.search(r"VirGL cursor masked=\d+ .*moves=(\d+) .*erased=(\d+)", log)
            if (not cursor or not int(cursor[1]) or not int(cursor[2])
                    or "VirtIO-GPU detached=true reset, backing released" not in log):
                details = [line for line in log.splitlines() if "VirGL" in line or "VirtIO-GPU" in line]
                raise RuntimeError(f"Missing cursor erase or device teardown: {details[-10:]}")
            print("Verified desktop shutdown and backing release", cursor[0])
            return True
        return

    def capture():
        request(stream, "screendump", filename=str(screen))
        data = desktop_rgb(screen)
        # Check each enlarged sample in the centered client.
        rows = [data[(y*1024+336)*3:(y*1024+688)*3] for y in range(190, 542)]
        colors = {b"\x11\x22\x33", b"\xff\0\0", b"\0\xff\0"}
        pixels = []
        for y in range(0, 352, scale):
            if any(row != rows[y] for row in rows[y:y+scale]):
                raise RuntimeError(f"Incomplete triangle row {y}")
            for x in range(0, 352*3, scale*3):
                pixel = rows[y][x:x+3]
                if rows[y][x:x+scale*3] != pixel * scale:
                    raise RuntimeError(f"Unexpected triangle tile at {x//3}, {y}")
                pixels.append(pixel)
        if mesh:
            if pixels[0] != bytes([10, 20, 37]) or not 4 <= len(set(pixels)) <= 21:
                raise RuntimeError("Unexpected mesh shading or background")
        elif set(pixels) != colors:
            raise RuntimeError("Missing foreground or background")
        return pixels

    for _ in range(3):
        input_command("mouse_move -110 0")
    prefix = "spc slash m e s h minus " if mesh else "spc slash "
    launch(prefix + "r e f e r e n c e")
    pid = wait(rf'debug A pid=(\d+) "{scene} reference frames=1 ')[1]
    wait(rf'debug A pid={pid} "{scene} reference frames=128 sequence=0 step=127 unique=128', 60)
    first = capture()
    time.sleep(.7)
    if first == capture():
        raise RuntimeError("Triangle did not rotate")
    key("spc")
    time.sleep(.5)
    paused = capture()
    time.sleep(.7)
    if paused != capture():
        raise RuntimeError("Pause failed")
    key("r")
    reset = capture()
    key("right")
    if reset == capture():
        raise RuntimeError("Step failed")
    key("left")
    if reset != capture():
        raise RuntimeError("Reverse step failed")
    key("spc")
    time.sleep(.7)
    if reset == capture():
        raise RuntimeError("Resume failed")
    key("esc")
    wait(rf"desktop process exited pid={pid} status=0 mappings_retired=true")
    for mode in (["mesh", "batch", "culled", "visible", "canvas"] if mesh else [""]):
        serial_start = serial.stat().st_size
        launch("spc slash " + " ".join(mode) if mode else "")
        pid = wait(r'debug A pid=(\d+) "triangle render unavailable')[1]
        if mode in ("visible", "canvas"):
            wait(rf'debug A pid={pid} "{mode} rejected step=0 tile=0 result=')
        time.sleep(1)
        key("ret")
        wait(rf"desktop process exited pid={pid} status=3 mappings_retired=true")
    print(scene, "rotation, controls, GPU unavailability and cleanup passed")


def verifier(distro, qemu, virgl=False):
    """Keep ISO assembly in WSL even when the emulator runs on Windows."""
    if qemu:
        command = [sys.executable, "-B", "scripts/verify_compositor.py", "--qemu", qemu.resolve(strict=True)]
        if virgl:
            command.append("--virgl")
        return command
    if virgl:
        return [*distro, "sh", "scripts/virgl.sh", "--compare"]
    return [*distro, "python3", "-B", "scripts/verify_compositor.py"]


def monitor_gpu(pid, output, serial):
    # Correlate guest fences with the QEMU process. A busy 3D engine
    # alone cannot distinguish SDL presentation from shader execution.
    script = r"""
$vm = Get-Process -Id __PID__ -ErrorAction Stop
$null = $vm.Handle
$last = ''
$serial = '__SERIAL__'
"Counters pid___PID__ include-zero-3d"
while (!$vm.HasExited) {
    $vm.Refresh()
    $modules = ($vm.Modules.ModuleName | Where-Object {
        $_ -match '^(ig.*icd|libvirgl|opengl32|nvoglv|atio|.*warp|mesa|gallium|.*llvmpipe|.*softpipe|.*swrast|.*swiftshader)'
    }) -join ' '
    if ($modules -ne $last) {
        "Modules pid___PID__ $modules"
        $last = $modules
    }
    # Bound the entire sampling call with serial byte offsets. This
    # excludes boot, shutdown and interval-boundary samples offline.
    $before = (Get-Item -LiteralPath $serial -ErrorAction SilentlyContinue).Length
    # Record CPU and memory for this QEMU process at a known position
    # in the trace. Keep idle 3D readings for the per-engine mean.
    $vm.Refresh()
    $stamp = [DateTime]::UtcNow.Ticks
    $cpu = $vm.TotalProcessorTime.Ticks
    $resident = $vm.WorkingSet64
    $end = (Get-Item -LiteralPath $serial -ErrorAction SilentlyContinue).Length
    if ($cpu -ne $null -and $resident -gt 0) {
        "Host pid___PID__ $before $end $stamp $cpu $resident"
    }
    # Sample total host load in the same interval. Keep it separate
    # from process CPU time and from the proof of QEMU GPU activity.
    $paths = '\GPU Engine(*)\Utilization Percentage', '\Processor(_Total)\% Processor Time'
    $samples = Get-Counter -Counter $paths -ErrorAction SilentlyContinue |
        ForEach-Object { $_.CounterSamples | ForEach-Object {
            if ($_.Status -in 0,1) {
                if ($_.InstanceName -eq '_total') {
                    "Load pid___PID__ $($_.CookedValue)"
                } elseif ($_.InstanceName -like 'pid___PID___*' -and
                          ($_.CookedValue -gt 0 -or ($_.CookedValue -eq 0 -and $_.InstanceName -like '*_engtype_3d'))) {
                    "$($_.TimeStamp.ToUniversalTime().ToString('o')) $($_.InstanceName) $($_.CookedValue)"
                }
            }
        } }
    $after = (Get-Item -LiteralPath $serial -ErrorAction SilentlyContinue).Length
    if ($samples) {
        "Window pid___PID__ $before $after"
        $samples
    }
    Start-Sleep -Milliseconds 500
}
"""
    script = script.replace("__SERIAL__", str(serial.resolve()).replace("'", "''"))
    return subprocess.Popen(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
                             script.replace("__PID__", str(pid))],
                            creationflags=subprocess.CREATE_NO_WINDOW,
                            stdout=output, stderr=subprocess.STDOUT)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("--qemu", type=Path, help="Local QEMU system executable")
    workload = parser.add_mutually_exclusive_group()
    workload.add_argument("--resize", action="store_true", help="Exercise Explorer corner sizing with USB input")
    workload.add_argument("--triangle", action="store_true", help="Exercise triangle.exe on a Gen6 development ISO")
    workload.add_argument("--paired-compare", action="store_true", help="Check standard runtime on a DevLink image")
    parser.add_argument("--memory-mib", type=int, choices=(512, 768, 1024, 2048), default=2048,
                        help="Guest RAM for graphics runs")
    parser.add_argument("--stream-frames", type=int, default=6, choices=range(6, 3601, 2), metavar="N")
    parser.add_argument("--require-compute", action="store_true",
                        help="Require committed compute results from the VirGL2 device")
    parser.add_argument("--virgl", action="store_true", help="Use VirtIO VGA GL and require a fenced triangle readback")
    parser.add_argument("--trace-dir", type=Path,
                        help="Save a private serial trace per VM and sample Windows VirGL host counters")
    parser.add_argument("--readback-only", action="store_true",
                        help="Check VirGL D3D results and fences without capturing the SDL window")
    parser.add_argument("--require-direct", action="store_true",
                        help="Require every timed DxDiag D3D11 frame to present without readback")
    workload.add_argument("--dxgi-benchmark", action="store_true",
                          help="Run three visible D3D11 trials with VirGL and a temporary report disk")
    workload.add_argument("--standard-compare", action="store_true", help="Check standard runtime fallback")
    workload.add_argument("--compute-compare", action="store_true", help="Run the DirectCompute reference profile")
    workload.add_argument("--texture-compare", action="store_true", help="Check OpenGL texture filters on reference tiles")
    workload.add_argument("--api-compare", action="store_true", help="Run the unattended graphics profiles on reference tiles")
    workload.add_argument("--gpu-suite", action="store_true", help="Run the combined private graphics checks")
    workload.add_argument("--mesh", action="store_true", help="Exercise the 20-face triangle.exe mesh")
    workload.add_argument("--d12-reference", type=Path, help="Compare standalone Direct3D 12 queue results")
    workload.add_argument("--d1-reference", type=Path, help="Compare standalone Direct3D execute buffer results")
    workload.add_argument("--d2-reference", type=Path, help="Compare standalone DirectDraw 2 and Direct3D 2 results")
    workload.add_argument("--d3-reference", type=Path, help="Compare standalone DirectDraw 4 and Direct3D 3 results")
    workload.add_argument("--d7-reference", type=Path, help="Compare standalone DirectDraw/D3D7 results")
    workload.add_argument("--d8-reference", type=Path, help="Compare standalone D3D8 probe results")
    workload.add_argument("--d9-reference", type=Path, help="Compare standalone D3D9 probe results")
    workload.add_argument("--d3d-reference", type=Path, help="Compare C:/d3d.exe debug lines to Windows stdout")
    parser.add_argument("--coverage", choices=("reference", "gen6"), help="Require a coverage marker from a private runtime")
    workload.add_argument("--gl-reference", type=Path, help="Compare C:/gl.exe debug lines to Windows stdout")
    parser.add_argument("--gl-arch", choices=("x86", "x64"), default="x64", help="WGL probe architecture")
    parser.add_argument("--suite-capture", type=Path, help="Save the combined test dialog")
    parser.add_argument("--d3d-frames", type=Path, help="Record each cube pose to a new directory")
    parser.add_argument("--d3d-capture", type=Path, help="Save the verified Direct3D desktop, bars, instances and grids as new PNGs")
    parser.add_argument("--kvm", action="store_true", help="Use KVM instead of TCG")
    args = parser.parse_args()
    if args.require_compute and not (args.virgl and (args.d3d_reference or args.d12_reference or args.gl_reference)):
        parser.error("--require-compute requires a VirGL D3D11, D3D12 or OpenGL comparison")
    if args.readback_only and not (args.virgl and args.d3d_reference):
        parser.error("--readback-only requires --virgl and --d3d-reference")
    if os.name == "nt" and args.virgl and args.d3d_reference and not args.readback_only:
        parser.error("VirGL screen comparison requires Linux Xvfb. Use --readback-only for local Windows QEMU.")
    if args.virgl and (args.d3d_capture or args.d3d_frames):
        parser.error("VirGL scanout has no QEMU surface for PNG capture")
    if args.require_direct and not args.dxgi_benchmark:
        parser.error("--require-direct requires --dxgi-benchmark")
    if args.dxgi_benchmark and not args.virgl:
        parser.error("--dxgi-benchmark requires --virgl")
    if args.virgl and (not (args.standard_compare or args.d3d_reference or args.d12_reference or args.d1_reference or args.d2_reference or args.d3_reference or args.d7_reference or args.d8_reference or args.d9_reference or args.gl_reference or args.dxgi_benchmark) or args.coverage):
        parser.error("Use --virgl for the standard comparison, D3D, supported WGL probes or the DXGI benchmark without tile instrumentation")
    if args.suite_capture and (not args.gpu_suite or args.suite_capture.exists()):
        parser.error("--suite-capture requires --gpu-suite and a new path")
    if args.d3d_frames and (not args.d3d_reference or args.d3d_frames.exists()):
        parser.error("--d3d-frames requires --d3d-reference and a new directory")
    if args.d3d_capture and (not args.d3d_reference or args.d3d_capture.exists()
                             or any(draw_capture(args.d3d_capture, name).exists()
                                    for name in ("bars", "instances", "combined", "uv", "offset", "address", "mm", "array", "rt", "ids", "texels", "filtered", "dimensions", "fetch", "create", "ten", "ten1"))):
        parser.error("--d3d-capture requires --d3d-reference and a new path")
    reference = args.d12_reference or args.d1_reference or args.d2_reference or args.d3_reference or args.d7_reference or args.d8_reference or args.d9_reference or args.gl_reference or args.d3d_reference
    run_graphics = args.dxgi_benchmark or args.paired_compare or args.standard_compare or args.compute_compare or args.texture_compare or args.api_compare or args.gpu_suite or args.triangle or args.mesh or reference is not None
    if args.d12_reference:
        program = "d12"
    elif args.d1_reference:
        program = "d1"
    elif args.d2_reference:
        program = "d2"
    elif args.d3_reference:
        program = "d3"
    elif args.d7_reference:
        program = "d7"
    elif args.d8_reference:
        program = "d8"
    elif args.d9_reference:
        program = "d9"
    else:
        program = "apis" if args.api_compare else "gpu" if args.gpu_suite else "d3d" if args.d3d_reference else "gl"
    if args.dxgi_benchmark:
        program = "dxgi"
    elif args.paired_compare:
        program = "paired"
    elif args.standard_compare:
        program = "virgl" if args.virgl else "standard"
    elif args.compute_compare:
        program = "compute"
    elif args.texture_compare:
        program = "textures"
    with tempfile.TemporaryDirectory() as work, ExitStack() as sockets:
        directory = Path(work)
        qmp = directory / "qmp"
        channel = f"unix:{qmp},server=on,wait=off"
        startup = None
        if os.name == "nt":
            # Windows QEMU cannot bind a WSL Unix socket. Let it connect
            # to an already bound loopback socket. No monitor port is
            # exposed by the VM and no fixed port is shared between runs.
            listener = sockets.enter_context(socket.create_server(("127.0.0.1", 0)))
            listener.settimeout(20)
            channel = f"tcp:127.0.0.1:{listener.getsockname()[1]}"
            startup = subprocess.STARTUPINFO()
            startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
            startup.wShowWindow = subprocess.SW_HIDE
        video = (["-vga", "none", "-device", "virtio-vga-gl,xres=1024,yres=768"]
                 if args.virgl else
                 ["-vga", "std", "-global", "VGA.xres=1024", "-global", "VGA.yres=768"])
        machine = "q35,i8042=off" if args.resize else "pc,i8042=off" if args.dxgi_benchmark else "pc"
        command = [
            args.qemu or "qemu-system-x86_64", "-machine", machine,
            "-accel", "kvm" if args.kvm else "tcg", "-cpu", "host" if args.kvm else "max",
            "-smp", "2", "-m", f"{args.memory_mib}M" if run_graphics else "512M", *video,
            "-boot", "order=d",
            "-cdrom", str(args.iso.resolve(strict=True)), "-nic", "none",
            "-display", "sdl,gl=on" if args.virgl else "none",
            "-serial", f"file:{directory / 'serial.log'}", "-qmp", channel,
            "-monitor", "none", "-no-reboot", "-audiodev",
            f"wav,id=sink,path={directory / 'audio.wav'},out.frequency=48000",
            "-device", "intel-hda,id=sound", "-device", "hda-output,bus=sound.0,audiodev=sink",
        ]
        if args.dxgi_benchmark:
            import storage_image
            disk = storage_image.create(directory / "reports.raw")
            command += ["-drive", f"file={disk},format=raw,if=ide,index=0"]
        if args.resize or args.dxgi_benchmark:
            command += ["-device", "qemu-xhci,id=hc", "-device", "usb-kbd,bus=hc.0,port=1",
                        "-device", "usb-mouse,bus=hc.0,port=2"]
        trace = None
        if args.trace_dir:
            args.trace_dir.mkdir(parents=True, exist_ok=True)
            trace = Path(tempfile.mkdtemp(prefix="graphics-", dir=args.trace_dir))
            print("Saving graphics trace in", trace, flush=True)
        with subprocess.Popen(command, startupinfo=startup) as vm:
            monitor = None
            try:
                if trace and os.name == "nt" and args.virgl:
                    with (trace / "host-gpu.log").open("xb") as output:
                        monitor = monitor_gpu(vm.pid, output, directory / "serial.log")
                if os.name == "nt":
                    client = sockets.enter_context(listener.accept()[0])
                    listener.close()
                else:
                    client = sockets.enter_context(socket.socket(socket.AF_UNIX))
                    for _ in range(120):
                        try:
                            client.connect(str(qmp))
                            break
                        except (FileNotFoundError, ConnectionRefusedError):
                            if vm.poll() is not None:
                                raise
                            time.sleep(0.1)
                    else:
                        raise RuntimeError("QMP socket unavailable")
                # Windows VirGL can take over 20 seconds to send the
                # initial greeting after connecting. Keep command timeouts.
                client.settimeout(60 if args.virgl and os.name == "nt" else 20)
                with client.makefile("rwb", buffering=0) as stream:
                    stream.readline()
                    client.settimeout(20)
                    request(stream, "qmp_capabilities")
                    if run_graphics:
                        shutdown = graphics(vm, stream, directory, args.mesh, reference, program,
                                            args.d3d_capture or args.suite_capture, args.d3d_frames, args.coverage,
                                            args.virgl, args.readback_only, args.gl_arch, args.require_compute, args.stream_frames)
                        if shutdown:
                            return
                    else:
                        (resize if args.resize else exercise)(vm, stream, directory)
                    if args.dxgi_benchmark:
                        from verify_dxgi import check
                        if vm.wait(timeout=30) != 0:
                            raise RuntimeError(f"QEMU exited with status {vm.returncode}")
                        check((directory / "serial.log").read_text(errors="replace"), disk,
                              require_direct=args.require_direct)
                        return
                    if args.virgl and args.standard_compare:
                        check_virgl_draw((directory / "serial.log").read_text(errors="replace"), 132)
                    request(stream, "quit")
                    # QMP acknowledges quit before the device backends
                    # close their files. Let QEMU finish normal shutdown.
                    if vm.wait(timeout=30) != 0:
                        raise RuntimeError(f"QEMU exited with status {vm.returncode}")
            finally:
                if vm.poll() is None:
                    vm.terminate()
                    try:
                        vm.wait(5)
                    except subprocess.TimeoutExpired:
                        vm.kill()
                        vm.wait()
                if monitor:
                    try:
                        monitor.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        monitor.kill()
                        monitor.wait()
                serial = directory / "serial.log"
                if trace and serial.is_file():
                    (trace / "serial.log").write_bytes(serial.read_bytes())


if __name__ == "__main__":
    main()
