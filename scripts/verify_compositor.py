"""Measure a diskless 1024x768 desktop ISO with QEMU on Linux or WSL."""
import argparse
import difflib
import json
import os
from pathlib import Path
import re
import socket
import statistics
import subprocess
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
    allocations = re.findall(
        rf"VM allocated pid={found[1]} base=\S+ bytes=(\d+) reserve=\w+ commit=true", log
    )
    if not allocations:
        raise RuntimeError("missing private allocation records")
    print(f"private buffer commits {sum(map(int, allocations))} bytes")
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


def graphics(vm, stream, directory, mesh=False, reference=None, program="gl", capture_path=None, frames=None, coverage=None, virgl=False):
    """Launch a graphics probe on the guest desktop."""
    serial = directory / "serial.log"
    screen = directory / "triangle.ppm"
    scene = "mesh" if mesh else "triangle"
    scale = 4 if mesh else 11
    serial_start = 0

    def wait(pattern, timeout=20, interval=.2):
        deadline = time.monotonic() + timeout
        while vm.poll() is None and time.monotonic() < deadline:
            match = re.search(pattern, serial.read_bytes()[serial_start:].decode(errors="replace"))
            if match:
                return match
            time.sleep(interval)
        raise RuntimeError(f"Missing guest event {pattern}")

    def input_command(command, delay=.25):
        result = request(stream, "human-monitor-command", **{"command-line": command})
        if result:
            raise RuntimeError(result)
        time.sleep(delay)

    def key(name):
        input_command(f"sendkey {name} 75")

    def launch(arguments, program="triangle"):
        key("meta_l-r")
        time.sleep(1.7)
        path = "spc ctrl-a c shift-semicolon backslash " + " ".join(program) + " dot e x e"
        for name in (path + " " + arguments + " ret").split():
            key(name)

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
            print("Verified six VirGL batches, six software profiles and process cleanup")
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
        if program == "d3d":
            input_command("mouse_move -320 -200")
            # The SDK probe briefly holds its window open after Present.
            # Check the final screen independently of the staging readback.
            patch = ((0xcc4411, 0x2277cc), (0x990044, 0x660033))
            rows = []
            for y in range(48):
                row = [0x115500 | y] * 64
                if y in (5, 6):
                    row[3:5] = patch[y - 5]
                rows.append(b"".join(pixel.to_bytes(3, "big") for pixel in row))

            def presented(anchor):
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

            def capture_screen():
                if virgl:
                    from verify_deadboot import gl_screenshot
                    gl_screenshot(screen, 1024, 768)
                else:
                    request(stream, "screendump", filename=str(screen))

            def check_frame(label):
                event = wait(rf'debug A pid={pid} "{label}=1\\n"|desktop process exited pid={pid} ', 60)
                if f"{label}=1" in event[0]:
                    for _ in range(12):
                        capture_screen()
                        if presented({"present": 5, "address_present": 18}.get(label, 10)):
                            return True
                        time.sleep(.075)
                return False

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
                    if frames and first is not None:
                        # Capture each presented pose from the emulated display.
                        # The guest pauses briefly after emitting each marker.
                        frames.mkdir()
                        for i, marker in enumerate(line for line in expected if line.startswith("pose_")):
                            event = wait(rf'debug A pid={pid} "{marker}\\n"|desktop process exited pid={pid} ',
                                         timeout=30, interval=.01)
                            if marker not in event[0]:
                                raise RuntimeError(f"Missed cube pose {i}")
                            time.sleep(.025)
                            path = frames.resolve() / f"{i:02d}.png"
                            request(stream, "screendump", filename=str(path), format="png")
                    last = cube_frame("cube_present")
                    displayed = first is not None and last is not None and first != last
                    if not displayed:
                        print("Cube frame visibility", first is not None, last is not None)
                if displayed and capture_path:
                    request(stream, "screendump", filename=str(capture_path.resolve()), format="png")
        exit_event = wait(rf"desktop process exited pid={pid} status=(\d+) mappings_retired=true", 60)
        data = serial.read_bytes()[serial_start:].decode(errors="replace")
        actual = re.findall(rf'debug A pid={pid} "([^"\\]+)\\n"', data)
        # WARP advertises the complete optional compute profile. DeadOS only
        # executes a subset, so require a negative answer on the guest.
        limited = program == "d3d" and "compute_advertised=1" in expected
        if limited:
            expected[expected.index("compute_advertised=1")] = "compute_advertised=0"
        if actual != expected or exit_event[1] != "0":
            diff = difflib.unified_diff(expected, actual, "Windows", "DeadOS", lineterm="")
            raise RuntimeError(f"{program} probe exit {exit_event[1]}\n" + "\n".join(diff))
        if program == "d3d" and not displayed:
            raise RuntimeError("DXGI back buffer did not reach the 1024x768 screen")
        if coverage:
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
        print(f"Matched {len(actual) - int(limited)} Windows {program} results and verified process cleanup")
        if limited:
            print("Verified optional compute support is advertised by WARP and not advertised by DeadOS")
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    workload = parser.add_mutually_exclusive_group()
    workload.add_argument("--resize", action="store_true", help="Exercise Explorer corner sizing with USB input")
    workload.add_argument("--triangle", action="store_true", help="Exercise triangle.exe on a Gen6 development ISO")
    workload.add_argument("--paired-compare", action="store_true", help="Check standard runtime on a DevLink image")
    parser.add_argument("--virgl", action="store_true", help="Use VirtIO VGA GL and require a fenced triangle readback")
    workload.add_argument("--dxgi-benchmark", action="store_true",
                          help="Run three visible D3D11 trials with VirGL and a temporary report disk")
    workload.add_argument("--standard-compare", action="store_true", help="Check standard runtime fallback")
    workload.add_argument("--compute-compare", action="store_true", help="Run the DirectCompute reference profile")
    workload.add_argument("--texture-compare", action="store_true", help="Check OpenGL texture filters on reference tiles")
    workload.add_argument("--api-compare", action="store_true", help="Run the unattended graphics profiles on reference tiles")
    workload.add_argument("--gpu-suite", action="store_true", help="Run the combined private graphics checks")
    workload.add_argument("--mesh", action="store_true", help="Exercise the 20-face triangle.exe mesh")
    workload.add_argument("--d9-reference", type=Path, help="Compare standalone D3D9 probe results")
    workload.add_argument("--d3d-reference", type=Path, help="Compare C:/d3d.exe debug lines to Windows stdout")
    parser.add_argument("--coverage", choices=("reference", "gen6"), help="Require a coverage marker from a private runtime")
    workload.add_argument("--gl-reference", type=Path, help="Compare C:/gl.exe debug lines to Windows stdout")
    parser.add_argument("--suite-capture", type=Path, help="Save the combined test dialog")
    parser.add_argument("--d3d-frames", type=Path, help="Record each cube pose to a new directory")
    parser.add_argument("--d3d-capture", type=Path, help="Save the verified Direct3D desktop, bars, instances and grids as new PNGs")
    parser.add_argument("--kvm", action="store_true", help="Use KVM instead of TCG")
    args = parser.parse_args()
    if args.virgl and (args.d3d_capture or args.d3d_frames):
        parser.error("VirGL scanout has no QEMU surface for PNG capture")
    if args.dxgi_benchmark and not args.virgl:
        parser.error("--dxgi-benchmark requires --virgl")
    if args.virgl and (not (args.standard_compare or args.d3d_reference or args.dxgi_benchmark) or args.coverage):
        parser.error("Use --virgl with --standard-compare, --d3d-reference or --dxgi-benchmark without tile instrumentation")
    if args.suite_capture and (not args.gpu_suite or args.suite_capture.exists()):
        parser.error("--suite-capture requires --gpu-suite and a new path")
    if args.d3d_frames and (not args.d3d_reference or args.d3d_frames.exists()):
        parser.error("--d3d-frames requires --d3d-reference and a new directory")
    if args.d3d_capture and (not args.d3d_reference or args.d3d_capture.exists()
                             or any(draw_capture(args.d3d_capture, name).exists()
                                    for name in ("bars", "instances", "combined", "uv", "offset", "address", "mm", "array", "rt", "ids", "texels", "filtered", "dimensions", "fetch", "create", "ten", "ten1"))):
        parser.error("--d3d-capture requires --d3d-reference and a new path")
    reference = args.d9_reference or args.gl_reference or args.d3d_reference
    run_graphics = args.dxgi_benchmark or args.paired_compare or args.standard_compare or args.compute_compare or args.texture_compare or args.api_compare or args.gpu_suite or args.triangle or args.mesh or reference is not None
    program = "apis" if args.api_compare else "gpu" if args.gpu_suite else "d3d" if args.d3d_reference else "d9" if args.d9_reference else "gl"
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
    with tempfile.TemporaryDirectory() as work:
        directory = Path(work)
        qmp = directory / "qmp"
        video = (["-vga", "none", "-device", "virtio-vga-gl,xres=1024,yres=768"]
                 if args.virgl else
                 ["-vga", "std", "-global", "VGA.xres=1024", "-global", "VGA.yres=768"])
        machine = "q35,i8042=off" if args.resize else "pc,i8042=off" if args.dxgi_benchmark else "pc"
        command = [
            "qemu-system-x86_64", "-machine", machine,
            "-accel", "kvm" if args.kvm else "tcg", "-cpu", "host" if args.kvm else "max",
            "-smp", "2", "-m", "2048M" if run_graphics else "512M", *video,
            "-boot", "order=d",
            "-cdrom", str(args.iso.resolve(strict=True)), "-nic", "none",
            "-display", "sdl,gl=on" if args.virgl else "none",
            "-serial", f"file:{directory / 'serial.log'}", "-qmp", f"unix:{qmp},server=on,wait=off",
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
        with subprocess.Popen(command) as vm, socket.socket(socket.AF_UNIX) as client:
            try:
                client.settimeout(20)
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
                with client.makefile("rwb", buffering=0) as stream:
                    stream.readline()
                    request(stream, "qmp_capabilities")
                    if run_graphics:
                        graphics(vm, stream, directory, args.mesh, reference, program,
                                 args.d3d_capture or args.suite_capture, args.d3d_frames, args.coverage, args.virgl)
                    else:
                        (resize if args.resize else exercise)(vm, stream, directory)
                    if args.dxgi_benchmark:
                        from verify_dxgi import check
                        if vm.wait(timeout=30) != 0:
                            raise RuntimeError(f"QEMU exited with status {vm.returncode}")
                        check((directory / "serial.log").read_text(errors="replace"), disk)
                        return
                    if args.virgl:
                        log = (directory / "serial.log").read_bytes()
                        draw = re.search(rb"VirGL application draw vertices=(\d+) color and depth fenced", log)
                        if not draw or int(draw[1]) != (132 if args.standard_compare else 6):
                            raise RuntimeError(f"Unexpected first VirGL draw: {draw}")
                        print("Verified fenced VirGL readback, vertices", int(draw[1]))
                    request(stream, "quit")
            finally:
                if vm.poll() is None:
                    vm.terminate()
                    try:
                        vm.wait(5)
                    except subprocess.TimeoutExpired:
                        vm.kill()


if __name__ == "__main__":
    main()
