"""Boot one unmodified DeadBoot image as an optical disc and a USB disk."""
import argparse
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import time


def rgb_frame(path, width=1024, height=768):
    """Read a complete 8-bit RGB frame in QEMU screendump format."""
    parts = path.read_bytes().split(b"\n", 3)
    if (parts[:3] != [b"P6", f"{width} {height}".encode(), b"255"]
            or len(parts) != 4 or len(parts[3]) != width * height * 3):
        raise RuntimeError(f"Expected a complete {width} by {height} RGB frame in {path.name}")
    return parts[3]


def check_gears(send, wait, folder, reference, width=1024, height=768,
                virgl_log=None, textures=None, inside_only=False):
    direct = virgl_log is not None
    # Move the cursor off the 300 by 300 client before comparing all pixels.
    for _ in range(3):
        send("mouse_move -60 -60", 0.15)

    def capture():
        send("screendump gears.ppm", 0.35)
        return rgb_frame(folder / "gears.ppm", width, height)

    def client(data):
        left, top = width // 2 - 150, height // 2 - 155
        return b"".join(data[(y*width+left)*3:(y*width+left+300)*3] for y in range(top, top+300))

    def scene():
        return client(capture())

    def moved(a, b):
        if sum(x != y for x, y in zip(a, b)) < 3000:
            raise RuntimeError("Gears did not move")

    def check_animation():
        # A guest may still be painting the first frame when the DLL loads.
        # Require motion between two visible frames within a bounded wait.
        previous = None
        for _ in range(6):
            current = scene()
            # Do not mistake the transition from the desktop to Gears
            # for motion. Both frames must show the red drive gear.
            if sum(r > 30 and r > g and r > b
                   for r, g, b in zip(current[::3], current[1::3], current[2::3])) < 12000:
                continue
            if previous is None:
                previous = current
            elif sum(x != y for x, y in zip(previous, current)) >= 3000:
                return
        raise RuntimeError("Gears did not animate")

    send("sendkey meta_l-r 85", 1)
    wait(r"desktop PE role=1 pid=")
    for c in "glxgears":
        send(f"sendkey {c} 60")
    send("sendkey ret 80", 2)
    pid = wait(r"(?s)desktop PE role=1 pid=.*?desktop PE role=4 pid=(\d+) ").group(1)
    wait(r"DLL captured opengl32\.dll")
    check_animation()
    send("sendkey spc 80", 0.8)
    paused = scene()
    if scene() != paused:
        raise RuntimeError("Paused gears moved")
    send("sendkey right 80", 0.5)
    rotated = scene()
    moved(paused, rotated)

    def redraw_under_cursor(original, expected, *keys, edge=False):
        # Check the cursor movement against the captured desktop. Exclude
        # the taskbar clock and compare the entire client separately.
        def desktop(data):
            return data[:(height - 48) * width * 3]

        before = desktop(capture())
        send("mouse_move 24 0", 0.15)
        away = capture()
        delta = sum(a != b for a, b in zip(before, desktop(away)))
        if not 0 < delta <= 2 * 21 * 21 * 3:
            raise RuntimeError(f"Outside cursor move changed {delta} desktop channels")
        if client(away) != original:
            raise RuntimeError("Outside cursor move changed the paused client")
        send("mouse_move -24 0", 0.15)
        returned = capture()
        if desktop(returned) != before or client(returned) != original:
            raise RuntimeError("Outside cursor round trip failed to restore pixels")

        # Replace the direct frame several times without moving the
        # cursor over it. Every input should advance the client, and
        # reversing the rotations must reproduce the paused pixels.
        previous = original
        for key in ("up", "right", "left", "down"):
            send(f"sendkey {key} 80", 0.4)
            current = scene()
            moved(previous, current)
            previous = current
        if previous != original:
            raise RuntimeError("Reversing direct rotations changed the paused client")

        # A stationary cursor must survive repeated direct redraws.
        # Moving away must expose the latest frame, including its underlay.
        for _ in range(3):
            send("mouse_move 60 60", 0.15)
        if edge:
            # Fast USB reports have 2x gain. From 80 pixels left of
            # center, place the arrow six pixels inside the right edge.
            for _ in range(2):
                send("mouse_move 56 0", 0.15)
        frame = capture()
        covered = client(frame)
        if edge:
            right = width // 2 + 150
            def border(data):
                return b"".join(data[(y*width+right)*3:(y*width+right+16)*3]
                                for y in range(height // 2 - 155, height // 2 + 145))
            if border(frame) == border(before):
                raise RuntimeError("Cursor did not straddle the right client edge")
        delta = sum(a != b for a, b in zip(original, covered))
        if not 0 < delta <= 21 * 21 * 3:
            raise RuntimeError(f"Unexpected cursor change over VirGL client ({delta})")
        initial = covered
        for key in ("up", "right", "left", "down"):
            send(f"sendkey {key} 80", 0.4)
            current = scene()
            moved(covered, current)
            covered = current
        if covered != initial:
            changed = [i // 3 for i, (a, b) in enumerate(zip(initial, covered)) if a != b]
            xs, ys = [i % 300 for i in changed], [i // 300 for i in changed]
            raise RuntimeError(f"Cursor redraw changed {len(changed)} channels at "
                               f"x={min(xs)}..{max(xs)} y={min(ys)}..{max(ys)}")
        for key in keys:
            send(f"sendkey {key} 80", 0.5)
            current = scene()
            moved(covered, current)
            covered = current
        # Move on the latest rotated frame and back. Check the exposed
        # pixels immediately, before another redraw can hide a trail.
        send("mouse_move -12 7", 0.25)
        shifted = capture()
        if edge and border(shifted) != border(before):
            raise RuntimeError("Moving into the client left ink on the border")
        # The horizontal move clears the entire arrow. All channels
        # obscured at the old position must now match the clean scene.
        exposed = client(shifted)
        if any(c != b for a, b, c in zip(covered, expected, exposed) if a != b):
            raise RuntimeError("Moving the cursor left stale pixels in the client")
        delta = sum(a != b for a, b in zip(expected, exposed))
        if not 0 < delta <= 21 * 21 * 3:
            raise RuntimeError(f"Unexpected moving cursor damage ({delta})")
        # Keep the entire burst inside the client. USB reports may
        # combine, so verify the final position and all exposed pixels.
        step = -8 if edge else 8
        for dx in (step, -step):
            for _ in range(3):
                send(f"mouse_move {dx} 0", 0.004)
        time.sleep(0.25)
        if scene() != exposed:
            raise RuntimeError("Rapid movement changed the cursor or left a trail")
        send("mouse_move 12 -7", 0.25)
        if scene() != covered:
            raise RuntimeError("Cursor round trip changed the latest GPU frame")
        if edge:
            if border(capture()) != border(frame):
                raise RuntimeError("Direct redraw changed cursor pixels outside the client")
            for _ in range(2):
                send("mouse_move -56 0", 0.15)
        for _ in range(3):
            send("mouse_move -60 -60", 0.15)
        after = capture()
        if edge and border(after) != border(before):
            raise RuntimeError("Moving the clipped cursor did not restore the window edge")
        if client(after) != expected:
            raise RuntimeError("Cursor or fallback changed the paused client")

    if direct:
        redraw_under_cursor(rotated, paused, "left", edge=not inside_only)
    send("sendkey r 80", 0.5)
    reset = scene()
    # Rotation may already be near a whole tooth when paused.
    for channel, minimum in enumerate((12000, 3000, 2500)):
        count = sum(max(rgb) > 30 and rgb.index(max(rgb)) == channel
                    for rgb in zip(reset[::3], reset[1::3], reset[2::3]))
        if count < minimum:
            raise RuntimeError(f"Missing gear or wrong color {channel} ({count} pixels)")

    def compare(label, actual, path):
        expected = rgb_frame(path, 300, 300)
        differences = [abs(a-b) for a, b in zip(expected, actual)]
        errors = [max(rgb) for rgb in zip(differences[::3], differences[1::3], differences[2::3])]
        outside = sum(error > 1 for error in errors)
        print(f"OpenGL {label} {errors.count(0)} exact, {outside} outside +/-1 of 90000", flush=True)
        # SoftGL differentiates the perspective UV ratio analytically.
        # GL permits approximations to the mip footprint (3.1 section 3.8).
        # Keep the one-level comparison above for every path.
        if label == "mipmap" and not direct:
            outside = sum(error > 2 for error in errors)
            print(f"Software mipmap {outside} outside +/-2 of 90000", flush=True)
        if outside > 90:
            raise RuntimeError(f"Gears {label} differs from the OpenGL reference")

    if reference:
        compare("comparison", reset, reference)
    if direct or textures:
        previous = reset
        for mode in ("nearest", "linear"):
            send("sendkey t 80", 0.6)
            image = scene()
            moved(previous, image)
            if textures:
                compare(mode, image, textures / f"gl-{mode}.ppm")
            previous = image
        if direct:
            redraw_under_cursor(previous, previous, "right", "left")
        send("sendkey m 80", 1.0)
        mipmap = scene()
        moved(previous, mipmap)
        if textures:
            compare("mipmap", mipmap, textures / "gl-mipmap.ppm")
        send("sendkey m 80", 0.6)
        if scene() != previous:
            raise RuntimeError("Rebinding the original texture changed its pixels")
        send("sendkey t 80", 0.6)
        if scene() != reset:
            raise RuntimeError("Disabling textures did not restore the original scene")
    send("sendkey spc 80", 0.8)
    check_animation()
    if direct:
        # Keep drawing while the cursor moves. A full client blit can
        # carry the latest destination while a previous glyph flushes.
        for _ in range(3):
            send("mouse_move 60 60", 0.08)
        for _ in range(10):
            for dx in (8, -8):
                for _ in range(4):
                    send(f"mouse_move {dx} 0", 0.011)
        send("sendkey spc 80", 0.7)
        covered = scene()
        if scene() != covered:
            raise RuntimeError("Animated cursor sequence failed to pause")
        send("mouse_move 12 0", 0.25)
        shifted = scene()
        send("mouse_move -12 0", 0.25)
        if scene() != covered or shifted == covered:
            raise RuntimeError("Cursor position did not survive the last animated frame")
        for _ in range(3):
            send("mouse_move -60 -60", 0.08)
        clean = scene()
        if any(c != b for a, b, c in zip(covered, clean, shifted) if a != b):
            raise RuntimeError("The previous cursor remained on the final animated frame")
        for overlay in (covered, shifted):
            delta = sum(a != b for a, b in zip(clean, overlay))
            if not 0 < delta <= 21 * 21 * 3:
                raise RuntimeError(f"Unexpected cursor damage after animation ({delta})")
        send("sendkey spc 80", 0.6)
        check_animation()
    # The renderer logs its first full readback when the fence retires.
    # No scene in this sequence reads pixels before the next full clear.
    if direct and "VirGL application draw vertices=" in virgl_log():
        raise RuntimeError("Unexpected color and depth readback before Gears exit")
    send("sendkey esc 80")
    wait(rf"desktop process exited pid={pid} status=0 mappings_retired=true")


def check_network_panel(send, folder):
    # The two-adapter 1024x768 guest has a fixed shell scale. Compare only
    # the popup body so clock changes, focus rectangles and the pointer on
    # the footer cannot affect the comparison.
    def body(label):
        send(f"screendump {label}.ppm", 0.35)
        pixels = rgb_frame(folder / f"{label}.ppm")
        return b"".join(pixels[(y*1024+720)*3:(y*1024+1015)*3] for y in range(522, 697))

    closed = body("network-closed")
    send("sendkey meta_l-b 80", 0.5)
    status = body("network-status")
    if status == closed or status.count(b"\xff\xff\xff") < 30000:
        raise RuntimeError("Network status did not open above the taskbar")
    send("sendkey ret 80", 0.4)
    details = body("network-details")
    if sum(a != b for a, b in zip(details, status)) < 1000:
        raise RuntimeError("Network details did not replace the status text")
    send("sendkey f5 80", 0.4)
    if body("network-refresh") != details:
        raise RuntimeError("Refresh lost network detail selection")
    send("sendkey esc 80", 0.4)
    if body("network-escape") != closed:
        raise RuntimeError("Escape did not dismiss network details")

    def click():
        send("mouse_button 1")
        send("mouse_button 0", 0.4)

    # Reach the lower right corner then move back to the network icon.
    for _ in range(9):
        send("mouse_move 70 70", 0.1)
    send("mouse_move -41 -7", 0.3)
    click()
    if body("network-click") != status:
        raise RuntimeError("Clicking the network icon did not reopen status")
    send("mouse_move -41 -17", 0.3)
    click()
    if body("network-footer") != details:
        raise RuntimeError("Mouse and keyboard network details differ")
    send("mouse_move -92 -60", 0.3)
    click()
    if body("network-outside") != closed:
        raise RuntimeError("Outside click did not dismiss network details")


def check_network(send, wait, folder):
    wait(r"network started=2 WLAN recognized=0 other=0 omitted=0")
    for subnet in (31, 32):
        wait(rf"DHCP bound address=10\.{subnet}\.0\.15 ")
    check_network_panel(send, folder)
    # Exercise IP Helper, both adapter indices and the empty WLAN inventory.
    send("sendkey meta_l-r 85", 1)
    wait(r"desktop PE role=1 pid=")

    def enter(command, delay=0.6):
        keys = {" ": "spc", "/": "slash", ".": "dot"}
        for char in command:
            send(f"sendkey {keys.get(char, char)} 50", 0.1)
        send("sendkey ret 65", delay)

    enter("cmd", 1)
    pid = wait(r"(?s)desktop PE role=1 pid=.*?desktop PE role=4 pid=(\d+) ").group(1)

    def report(label, command):
        enter("cls")
        enter(command)
        send(f"screendump {label}.ppm", 0.35)
        pixels = rgb_frame(folder / f"{label}.ppm")
        # Console output only, excluding the command, caret and taskbar.
        return b"".join(pixels[(y*1024+184)*3:(y*1024+824)*3] for y in range(195, 514))

    for _ in range(3):
        send("mouse_move -60 -60", 0.1)
    adapters = report("adapters", "ipconfig /all")
    first = report("first", "netdiag 1")
    second = report("second", "netdiag 2")
    if sum(a != b for a, b in zip(first, second)) < 1000:
        raise RuntimeError("Expected distinct Realtek and Intel diagnostics")
    send("set_link nic1 off")
    wait(r"RTL8139 link=down")
    wait(r"DHCP address withdrawn")
    offline = report("offline", "ipconfig /all")
    # The second interface's rows shift down when IPCONFIG adds two
    # diagnostic lines to the disconnected first adapter.
    stride = 640 * 3 * 16
    if (adapters[3*stride:10*stride] == offline[3*stride:10*stride]
            or adapters[11*stride:17*stride] != offline[13*stride:19*stride]):
        raise RuntimeError("Link loss did not isolate the first adapter")
    send("set_link nic1 on")
    wait(r"(?s)RTL8139 link=down.*RTL8139 link=up.*DHCP bound address=10\.31\.0\.15 ")
    if report("recovered", "ipconfig /all") != adapters:
        raise RuntimeError("Adapter list changed after link recovery")
    report("wireless", "netdiag /wlan")
    enter("exit")
    wait(rf"desktop process exited pid={pid} status=0 mappings_retired=true")


def gl_screenshot(path, width, height):
    # A GL texture scanout has no QEMU software surface for screendump.
    # Capture the SDL client on the test's private 24-bit Xvfb display.
    tree = subprocess.check_output(["xwininfo", "-root", "-tree"], text=True)
    windows = re.findall(rf'^\s*(0x[0-9a-f]+) "QEMU".*?\s{width}x{height}\+', tree, re.M)
    if len(windows) != 1:
        raise RuntimeError(f"Expected a single {width}x{height} QEMU window\n{tree}")
    raw = subprocess.check_output(["xwd", "-silent", "-id", windows[0]])
    header = struct.unpack_from(">25I", raw)
    start = header[0] + header[19]*12
    data = raw[start:]
    if (header[1:6] != (7, 2, 24, width, height) or header[7] != 0
            or header[11:17] != (32, width*4, 4, 0xff0000, 0xff00, 0xff)
            or len(data) != width*height*4):
        raise RuntimeError(f"Unexpected XWD format {header}")
    rgb = bytearray(width*height*3)
    rgb[::3], rgb[1::3], rgb[2::3] = data[2::4], data[1::4], data[::4]
    path.write_bytes(f"P6\n{width} {height}\n255\n".encode() + rgb)


def check_virgl_cadence(log, submitted, us):
    # A phase ends at the named boundary. Only complete consecutive
    # timer-driven paints for the same direct client enter the totals.
    names = ("Finished", "Receive", "Timer", "Invalidate", "Paint", "Begin", "Acquired", "Validated",
             "DcLookup", "Capture", "Staged", "End", "Submit")
    pairs = re.findall(r"VirGL cadence submitted=(\d+) samples=(\d+) interval=(\d+)"
                       r" gap=(\d+) in_flight=(\d+) blocked=(\d+)", log)
    rows = re.findall(r"VirGL phase (\w+) ticks=(\d+) peak=(\d+) retired=(\d+) pump=(\d+)"
                      r" user=(\d+) idle=(\d+) join=(\d+)", log)
    if len(pairs) != 1 or tuple(row[0] for row in rows) != names:
        raise RuntimeError("Missing or duplicate VirGL cadence measurements")
    count, samples, interval, gap, busy, blocked = map(int, pairs[0])
    print(f"Cadence {count=} {samples=} {interval=} {gap=} {busy=} {blocked=}", flush=True)
    if count != submitted or not 0 < samples < count or gap > interval or max(busy, blocked) > samples:
        raise RuntimeError("Expected complete timer-driven direct frame pairs")
    total = retired = pumping = 0
    for name, *values in rows:
        ticks, peak, flushes, pump, user, idle, join = map(int, values)
        if pump + user + idle + join > ticks or not 0 < peak <= ticks <= samples * peak:
            raise RuntimeError(f"Invalid phase timing {name} {ticks=} {peak=}")
        total += ticks
        retired += flushes
        pumping += pump
        print(f"Cadence to {name} mean_us={ticks * us / samples:.2f} "
              f"max_us={peak * us:.2f} pump_us={pump * us / samples:.2f} "
              f"user_us={user * us / samples:.2f} idle_us={idle * us / samples:.2f} "
              f"join_us={join * us / samples:.2f} {flushes=} {ticks=}", flush=True)
    if total != interval or retired + busy != samples:
        raise RuntimeError("Frame timings or retirements failed to reconcile")
    mean_gap = gap * us / retired if retired else 0
    print(f"Cadence interval_us={interval * us / samples:.2f} "
          f"retirement_to_submit_us={mean_gap:.2f} pump_us={pumping * us / samples:.2f}", flush=True)


def check_virgl_profile(log, expected):
    # The driver reports only at teardown. Validate counts independently
    # against the workload before converting the calibrated TSC samples.
    hz = re.findall(r"VirGL profile hz=(\d+)", log)
    rows = re.findall(r"VirGL time (\w+) count=(\d+) ticks=(\d+) peak=(\d+)", log)
    if len(hz) != 1 or not int(hz[0]) or len(rows) != len(expected) or {r[0] for r in rows} != set(expected):
        raise RuntimeError("Missing or duplicate VirGL timings. Build with --features virgl-profile")
    print(f"VirGL profile TSC Hz={hz[0]}", flush=True)
    us = 1_000_000 / int(hz[0])
    check_virgl_cadence(log, expected["DirectLatency"], us)
    totals = {name: int(ticks) for name, _, ticks, _ in rows}
    if totals["FlushPublish"] + totals["FlushLatency"] > totals["DirectLatency"]:
        raise RuntimeError("Flush timing exceeded direct frame lifetime")
    for name, count, ticks, peak in rows:
        count, ticks, peak = int(count), int(ticks), int(peak)
        if ((expected[name] is not None and count != expected[name])
                or (name == "Poll" and count < 2 * expected["DirectLatency"])
                or (count == 0 and (ticks or peak))
                or (count and not 0 < peak <= ticks <= count * peak)):
            raise RuntimeError(f"Inconsistent VirGL timing {name} {count=} {ticks=} {peak=}")
        mean = ticks * us / count if count else 0
        print(f"Profile {name} {count=} total_us={ticks * us:.2f} mean_us={mean:.2f} "
              f"max_us={peak * us:.2f} {ticks=}", flush=True)


def shutdown_desktop(send):
    # Anchor at the bottom left, then select Start > Shut Down.
    for _ in range(12):
        send("mouse_move -75 75", 0.1)
    send("mouse_move 12 -7")
    for step in range(2):
        send("mouse_button 1")
        send("mouse_button 0", 0.7)
        if step == 0:
            send("mouse_move 59 -16")
    send("sendkey ret 80", 1)


def check_virtio(send, wait, folder, limited, basic, reference, virgl, textures, log, profile, inside_only):
    width, height = map(int, wait(r"framebuffer ready (\d+)x(\d+)").groups())
    if virgl:
        monitor = send

        def send(command, delay=0.2):
            if command.startswith("screendump "):
                gl_screenshot(folder / command.split()[1], width, height)
                time.sleep(delay)
            else:
                monitor(command, delay)
    if limited:
        wait(r"VirtIO-GPU Create response=0x1201 ")
        wait(r"VirtIO-GPU skipped: command rejected")
        wait("service=virtiogpu state=Failed")
    if limited or basic:
        wait("service=bootdisplay state=Started")
    else:
        wait("service=virtiogpu state=Started")
        wait(r"VirtIO-GPU attached \d+x\d+ backing=0x[1-9a-f][0-9a-f]*000")
        wait(f"VirtIO-GPU fenced scanout {width}x{height} at 0,0")
        wait(r"VirtIO-GPU fenced damage \d+x\d+ at [1-9]\d*,[1-9]\d*")

    def center():
        send("screendump cursor.ppm", 0.3)
        data = rgb_frame(folder / "cursor.ppm", width, height)
        start = (height // 2 * width + width // 2) * 3
        return b"".join(data[start+i:start+i+60] for i in range(0, width*60, width*3))

    before = center()
    send("mouse_move -40 -40", 0.4)
    if center() == before:
        raise RuntimeError("Cursor underlay did not change")
    if limited or basic:
        return
    if virgl:
        wait(r"VirGL probe inside=\(ffff0000, 3f000000\) outside=\(0, 3f800000\)")
        wait(r"VirGL lighting probe left=\[255, 0, 12[78], 255\] "
             r"right=\[255, 12[78], 0, 255\] outside=\[0, 0, 0, 0\]")
        wait(r"VirGL frame probe overlaps=3 retired=6 front=1 "
             r"pixels=\[\[0, 0, 12[78], 255\], \[0, 12[78], 0, 255\]\]")
        wait(r"VirGL motion probe requests=5 retired=3 uploads=2 erased=2")
        wait(r"VirGL overlap probe draws=2 covered=2 retired=5")
        print("Two frame slots, ordered flushes, distinct colors and cursor overlap verified",
              flush=True)
    check_gears(send, wait, folder, reference, width, height,
                virgl_log=log if virgl else None, textures=textures, inside_only=inside_only)
    if virgl:
        vertices, x, y = map(int, wait(
            r"VirGL scanout vertices=(\d+) client=300x300 at (\d+),(\d+) fenced"
        ).groups())
        if (x, y) != (width // 2 - 150, height // 2 - 155):
            raise RuntimeError(f"Incorrect scanout origin {x},{y}")
        # All three gears reach the GPU before back-face culling.
        if vertices != (20 + 10 + 10) * 11 * 6:
            raise RuntimeError(f"Expected grouped Gears display lists, saw {vertices} vertices")
    shutdown_desktop(send)
    wait("VirtIO-GPU detached=true reset, backing released")
    if virgl:
        draws, read_bytes, presents, restores, textured, uploads, mips, composed = map(int, wait(
            r"VirGL context retired draws=(\d+) read_bytes=(\d+) presents=(\d+) restores=(\d+)"
            r" textured=(\d+) uploads=(\d+) mip_draws=(\d+) composed=(\d+)"
        ).groups())
        keys, motion, barriers, resources = map(int, wait(
            r"VirGL input retained_keys=(\d+) retained_motion=(\d+) barriers=(\d+) retained_resources=(\d+)"
        ).groups())
        print(f"Direct input {keys=} {motion=} {barriers=} {resources=}", flush=True)
        # The previous disjoint-only path retained eight movements and
        # forced four barriers. Allow interruptions from desktop paints.
        if not keys or motion <= 8 or barriers >= 4:
            raise RuntimeError("Expected direct frames to survive input across the client")
        submitted, retired, draw_waits, flush_waits, pending, overlaps = map(int, wait(
            r"VirGL async submitted=(\d+) retired=(\d+) draw_waits=(\d+)"
            r" flush_waits=(\d+) pending=(\d+) overlaps=(\d+)"
        ).groups())
        print(f"Async {submitted=} {retired=} {draw_waits=} {flush_waits=} {pending=} {overlaps=}", flush=True)
        if (submitted != presents or retired != submitted or pending
                or overlaps >= submitted
                or flush_waits > submitted):
            raise RuntimeError("Expected one retired asynchronous draw and flush per direct frame")
        batches, indexed, expanded, vertex, index, vh, ih = map(int, wait(
            r"VirGL geometry batches=(\d+) indexed=(\d+) expanded_bytes=(\d+)"
            r" vertex_bytes=(\d+) index_bytes=(\d+) vertex_hits=(\d+) index_hits=(\d+)"
        ).groups())
        print(f"Geometry {batches=} {indexed=} {expanded=} {vertex=} {index=} {vh=} {ih=}", flush=True)
        lit, groups, reused = map(int, wait(
            r"VirGL lighting batches=(\d+) groups=(\d+) reused=(\d+)"
        ).groups())
        print(f"Vertex lighting {lit=} {groups=} {reused=}", flush=True)
        if lit != batches or groups != 3 * lit:
            raise RuntimeError("Expected three lit groups with resident object geometry")
        assembled, replayed, skipped = map(int, wait(
            r"VirGL lists assembled=(\d+) reused=(\d+) skipped_vertices=(\d+)"
        ).groups())
        print(f"Display lists {assembled=} {replayed=} {skipped=}", flush=True)
        # One cold three-list batch per layout. Subsequent calls reuse
        # both the handle and its ranges, even as the gears rotate.
        if (assembled != 6 or replayed < 3 or replayed % 3
                or skipped != (replayed // 3) * vertices):
            raise RuntimeError("Expected compiled plain and textured Gears display lists")
        created, released, retained, captured = map(int, wait(
            r"VirGL handles created=(\d+) released=(\d+) draws=(\d+) captured_bytes=(\d+)"
        ).groups())
        print(f"Geometry handles {created=} {released=} {retained=} {captured=}", flush=True)
        # One plain mesh and one textured mesh. Changing wrapping, levels
        # or filtering does not change the vertex or UV streams.
        if (created, released, retained, captured) != (2, 2, batches, vertices * (32 + 40)):
            raise RuntimeError("Expected two geometry uploads, reuse on every draw and full release")
        if not (batches == draws + presents + composed
                and indexed == ih == vh == reused == batches
                and 0 < index < index + vertex < captured < expanded):
            raise RuntimeError("Expected resident geometry and reduced transfers in Gears")
        if mips < 1 or textured - mips < 3 or uploads != 2:
            raise RuntimeError(f"Expected two resident images, saw {textured=} {mips=} {uploads=}")
        images, freed, sampled, pixels, expanded_pixels = map(int, wait(
            r"VirGL images created=(\d+) released=(\d+) draws=(\d+)"
            r" captured_bytes=(\d+) sampled_bytes=(\d+)"
        ).groups())
        print(f"Texture handles {images=} {freed=} {sampled=} {pixels=} {expanded_pixels=}", flush=True)
        base = 32 * 32 * 4
        chain = sum((256 >> level) ** 2 * 4 for level in range(9))
        if ((images, freed, sampled, pixels) != (2, 2, textured, base + chain)
                or expanded_pixels != (textured - mips) * base + mips * chain
                or pixels >= expanded_pixels):
            raise RuntimeError("Expected one capture per texture and full handle retirement")
        # Five plain and six textured rotations use stationary glyphs.
        # During animation, a frame can upload a new glyph itself.
        masked, glyphs, glyph_bytes, moves, move_uploads, erased = map(int, wait(
            r"VirGL cursor masked=(\d+) uploads=(\d+) vertex_bytes=(\d+)"
            r" moves=(\d+) move_uploads=(\d+) erased=(\d+)"
        ).groups())
        print(f"Direct cursor {masked=} {glyphs=} {glyph_bytes=} {moves=} "
              f"{move_uploads=} {erased=}", flush=True)
        requests, completed, pending_moves, waits, concurrent, covered_moves = map(int, wait(
            r"VirGL motion requests=(\d+) retired=(\d+) pending=(\d+) waits=(\d+)"
            r" overlaps=(\d+) covered=(\d+)"
        ).groups())
        print(f"Cursor queue {requests=} {completed=} {pending_moves=} {waits=} "
              f"{concurrent=} {covered_moves=}", flush=True)
        if (concurrent > moves or concurrent + overlaps > submitted
                or draw_waits > submitted + overlaps + concurrent
                or covered_moves > presents or moves + covered_moves > requests):
            raise RuntimeError("Invalid cursor and frame overlap accounting")
        if completed != moves or pending_moves or waits > 2 * moves:
            raise RuntimeError("Cursor work failed to retire in order")
        if not (0 < move_uploads <= moves and 0 < erased <= moves * 21 * 21):
            raise RuntimeError("Expected bounded GPU cursor movement")
        frame_uploads = glyphs - move_uploads
        if (frame_uploads < 0 or masked - frame_uploads < 8
                or glyph_bytes % 32 or not 0 < glyph_bytes <= glyphs * 21 * 21 * 32):
            raise RuntimeError("Unexpected cursor vertex upload or missing reuse")
        if masked < 8 or masked > presents:
            raise RuntimeError(f"Expected direct redraws beneath the cursor, saw {masked=}")
        # The final untextured swap can retire with its drawable, even
        # after the application deletes its GL objects and context.
        if draws != 0:
            raise RuntimeError(f"Unexpected full readback during Gears teardown ({draws=})")
        if presents < 6 or not 0 < restores < presents:
            raise RuntimeError(f"Unexpected VirGL counts {presents=} {restores=} {draws=} {composed=}")
        color_reads = restores + composed
        if read_bytes != (draws * 2 + color_reads) * 300 * 300 * 4:
            raise RuntimeError(f"Unexpected readback size {read_bytes}")
        if profile:
            check_virgl_profile(log(), {
                "Geometry": created, "Image": images, "Capture": batches,
                "Encode": batches, "Publish": batches, "DrawWait": batches - submitted,
                "Poll": None, "DirectWait": draw_waits + flush_waits, "DirectLatency": retired,
                "FlushPublish": retired, "FlushLatency": retired, "MaskedLatency": masked,
                "CursorMove": requests, "CursorLatency": moves,
                "CursorWait": waits, "Clear": draws + color_reads,
                "Color": draws, "Depth": draws, "SwapBlit": 0, "SwapFlush": 0,
                "Map": draws, "Copy": draws, "RestoreRead": color_reads, "RestoreCopy": color_reads,
            })
        print(f"VirGL {presents} direct, {draws} buffered, {composed} composed, {restores} restores, "
              f"{read_bytes} readback bytes, {textured} textured, {mips} mipmapped, {uploads} uploads", flush=True)
    wait("shutdown processes retired")


def guest(args, uefi, medium, limited=False):
    firmware = "Uefi" if uefi else "Bios"
    name = f"{firmware}-{medium}" + ("-ehci" if args.ehci else "")
    if args.virgl:
        name += "-virgl"
    elif args.virtio_gpu:
        name += "-virtio-gpu" + ("-limited" if limited else "")
    print(f"Starting {name}", flush=True)
    with tempfile.TemporaryDirectory(prefix="deadboot-check-") as work:
        folder = Path(work)
        serial = folder / "serial.log"
        cmd = ["qemu-system-x86_64", "-machine", "q35,i8042=off", "-m", "1G", "-smp", "2",
               "-display", "none", "-vga", "std", "-no-reboot",
               "-monitor", "stdio", "-serial", f"file:{serial}",
               "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-device", "usb-ehci,id=hc" if args.ehci else "qemu-xhci,id=hc"]
        if medium == "fallback":
            # Keep the PCI function visible and provide independent PS/2 input.
            cmd[cmd.index("-machine") + 1] = "q35"
        else:
            cmd += ["-device", "usb-kbd,bus=hc.0,port=1"]
        if args.high_ram:
            # Put most RAM beyond the low PCI hole, even on large hosts.
            cmd[cmd.index("-machine") + 1] += ",max-ram-below-4g=2G"
            cmd[cmd.index("-m") + 1] = "32G"
        if args.network:
            for i, model in enumerate(("rtl8139", "e1000e"), 1):
                cmd += ["-netdev", f"user,id=lan{i},net=10.{30+i}.0.0/24,restrict=on",
                        "-device", f"{model},netdev=lan{i},id=nic{i},mac=52:54:00:ab:cd:0{i}"]
        else:
            cmd += ["-nic", "none"]
        if medium == "dual":
            cmd += ["-device", "usb-ehci,id=second", "-device", "usb-mouse,bus=second.0,port=1"]
        elif medium != "fallback":
            cmd += ["-device", "usb-mouse,bus=hc.0,port=2"]
        # Keep the older point-and-click cases on their calibrated geometry.
        width, height = (1366, 768) if medium == "wide" else (1024, 768)
        if args.wuxga:
            width, height = 1920, 1200
        if args.virtio_gpu or args.virgl:
            cmd[cmd.index("-vga") + 1] = "none"
            model = "virtio-vga-gl" if args.virgl else "virtio-vga"
            if args.virgl:
                cmd[cmd.index("-display") + 1] = "sdl,gl=on"
            limit = ",max_hostmem=1M" if limited else ""
            cmd += ["-device", f"{model},xres={width},yres={height}{limit}"]
        else:
            cmd += ["-global", f"VGA.xres={width}", "-global", f"VGA.yres={height}"]
        cmd += ["-enable-kvm", "-cpu", "host"] if args.kvm else ["-cpu", "max"]
        if uefi:
            shutil.copyfile(args.vars, folder / "vars.fd")
            cmd += ["-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={args.code.resolve()}",
                    "-drive", "if=pflash,unit=1,format=raw,file=vars.fd"]
        iso = args.iso.resolve()
        if medium == "usb":
            cmd += ["-drive", f"if=none,file={iso},format=raw,readonly=on,id=stick",
                    "-device", "usb-storage,bus=hc.0,port=3,drive=stick,bootindex=1"]
        else:
            cmd += ["-boot", "order=d", "-cdrom", str(iso)]

        def log():
            return serial.read_text(errors="replace") if serial.exists() else ""

        def send(command, delay=0.2):
            vm.stdin.write((command + "\n").encode())
            vm.stdin.flush()
            time.sleep(delay)

        def wait(pattern):
            deadline = time.monotonic() + 120
            while time.monotonic() < deadline:
                data = log()
                match = re.search(pattern, data)
                if match:
                    return match
                if vm.poll() is not None or "panic" in data:
                    break
                time.sleep(0.1)
            raise RuntimeError(f"Missing {pattern} in {name}\n{log()[-1600:]}")

        def menu(row):
            # QEMU stdvga exposes the same 1024x768 mode to VBE and GOP.
            deadline = time.monotonic() + 60
            while time.monotonic() < deadline and vm.poll() is None:
                send("screendump menu.ppm")
                shot = folder / "menu.ppm"
                if shot.exists():
                    try:
                        pixels = rgb_frame(shot)
                    except RuntimeError:
                        # The firmware can still be switching video modes.
                        pixels = b""
                    start = ((384 - 144 + 48 + 38 * row + 3) * 1024 + 260) * 3
                    if pixels[start:start+3] == b"\x21\x62\xae":
                        return pixels
                if "entry magic" in log():
                    break
            raise RuntimeError(f"{name} did not highlight row {row}")

        with subprocess.Popen(cmd, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
            try:
                menu(0)
                if medium == "wide":
                    # Pause the timer and check wrapping in both directions.
                    send("sendkey up 75")
                    menu(4)
                    send("sendkey down 75")
                    initial = menu(0)
                    for key in ("left", "right", "l", "d"):
                        send(f"sendkey {key} 75")
                        if menu(0) != initial:
                            raise RuntimeError(f"Removed shortcut {key} changed the menu")
                if medium == "dual":
                    send("sendkey e 75")
                elif medium == "fallback":
                    send("sendkey n 75")
                elif medium == "writes":
                    # No data disks are attached to this disposable guest.
                    send("sendkey w 75")
                elif medium != "cd":
                    for row in range(1, {"usb": 1, "checkpoint": 2, "basic": 3, "wide": 3, "scaled": 3}[medium] + 1):
                        send("sendkey down 75")
                        menu(row)
                    send("sendkey ret 75")
                wait(rf"boot handoff=DeadBoot slide=0x[0-9a-f]+ firmware={firmware}")
                summary = wait(r"boot regions=\d+ modules=[1-9]\d* command=([^\r\n]*)(?=[\r\n])")
                expected = {"usb": "", "cd": "verbose-boot", "dual": "verbose-boot ehci-usb",
                            "fallback": "verbose-boot no-ehci-usb",
                            "basic": "verbose-boot basic-display", "wide": "verbose-boot basic-display",
                            "scaled": "verbose-boot basic-display", "writes": "usb-fat32-write",
                            "checkpoint": "verbose-boot verify-boot"}[medium]
                if medium in ("checkpoint", "basic", "wide", "scaled"):
                    wait("software graphics requested")
                else:
                    wait(r"Gen6 BLT skipped \(no Intel panel owner\)")
                    wait(r"Gen6 RCS skipped \(no Intel panel owner\)")
                if args.iwl6300_rx or args.iwl6300_calibrate or args.iwl6300_runtime or args.iwl6300_scan or args.iwl6300_lab:
                    wait(r"WLAN firmware integrity=true")
                    if medium == "cd":
                        mode = next(m for m in ("rx", "calibrate", "runtime", "scan", "lab")
                                    if getattr(args, "iwl6300_" + m))
                        expected += " iwl6300-" + mode
                if summary.group(1).strip() != expected:
                    raise RuntimeError(summary.group(0))
                if medium == "fallback":
                    wait("input ready keyboard=set1 mouse=ps2 polling=true")
                    if "EHCI devices=" in log() or "EHCI start failed" in log() or "service=usbehci" in log():
                        raise RuntimeError("Fallback took ownership of EHCI")
                elif args.ehci:
                    if medium == "dual":
                        wait("EHCI devices=1 keyboard=true mouse=false")
                        wait("EHCI devices=1 keyboard=false mouse=true")
                    else:
                        wait("EHCI devices=2 keyboard=true mouse=true")
                    wait("input ready keyboard=usb mouse=usb polling=true")
                if medium == "checkpoint":
                    # The checkpoint clears the screen before the final summary.
                    wait(r"(?s)Desktop +1024x768 +1:1.*Gen6 copy check passed \(shadow GGTT, CPU only\)")
                    wait(r"Gen6 memory +passed \(inactive PPGTT, CPU only\)")
                    wait(r"Gen6 3D check +passed \(3 scenes \+ batch recovery \+ 64x64, CPU only\)")
                    wait(r"USB +keyboard=true mouse=true")
                    if args.ehci:
                        wait("EHCI halted, bus mastering disabled")
                    if vm.wait(timeout=60) != 33 or "compositor present" in log():
                        raise RuntimeError(log()[-1600:])
                else:
                    if args.high_ram:
                        mib = int(wait(r"managed RAM=(\d+) MiB")[1])
                        page = int(wait(r"physical page=(0x[0-9a-f]+)")[1], 16)
                        root = int(wait(r"desktop PE role=0 pid=\d+ tid=\d+ root=(0x[0-9a-f]+)")[1], 16)
                        if not 31 * 1024 <= mib <= 32 * 1024 or min(page, root) < 1 << 32:
                            raise RuntimeError(f"Unexpected RAM {mib} MiB page={page:#x} root={root:#x}")
                        print(f"{name} managed {mib} MiB page={page:#x} desktop root={root:#x}", flush=True)
                    if medium in ("basic", "wide", "scaled"):
                        wait("display runtime modes=false")
                    if args.wuxga:
                        wait("display runtime modes=false")
                        wait("framebuffer ready 1920x1200")
                        wait(r"compositor present pid=\d+ fence=\d+ pixels=2304000")
                    else:
                        wait("compositor present pid=")
                    time.sleep(1)
                    if args.network:
                        check_network(send, wait, folder)
                        print(f"Passed {name} network panel, two DHCP leases, IPCONFIG, NETDIAG and link recovery", flush=True)
                        return
                    if args.virtio_gpu or args.virgl:
                        basic = medium == "basic"
                        if basic and ("VirtIO-GPU" in log() or "service=virtiogpu" in log()):
                            raise RuntimeError("Basic display entry probed VirtIO-GPU")
                        check_virtio(send, wait, folder, limited, basic, args.gears_reference,
                                     args.virgl, args.texture_references, log, args.virgl_profile,
                                     args.virgl_cursor_inside)
                        print(f"Passed {name} " + ("firmware and cursor" if limited or basic else
                              "fences, cursor, Gears and shutdown"), flush=True)
                        return
                    if args.gears or args.wuxga:
                        check_gears(send, wait, folder, args.gears_reference, width, height)
                        print(f"Passed {name} Gears motion, pause, controls and teardown", flush=True)
                        return
                    if medium in ("wide", "scaled"):
                        setup = wait(r"framebuffer ready (\d+)x(\d+)")
                        w, h = map(int, setup.groups())
                        send("screendump panel.ppm", 0.4)
                        output = wait(r"boot: framebuffer (\d+)x(\d+) pitch=(\d+)")
                        ow, oh, pitch = map(int, output.groups())
                        rgb_frame(folder / "panel.ppm", ow, oh)
                        # OVMF can advertise 1366 while DISPI rounds its active
                        # and virtual widths down to 1360. Keep the GOP desktop.
                        rounded = (uefi and medium == "wide" and (w, h) == (1366, 768)
                                   and (ow, oh, pitch) == (1360, 768, 5440))
                        if ((not rounded and (w, h) != (ow, oh))
                                or medium == "wide" and (ow < 1280 or ow*10 < oh*16)
                                or medium == "scaled" and (ow, oh) != (1024, 768)):
                            raise RuntimeError(f"Bad desktop {w}x{h} or panel {ow}x{oh}")
                        # Exercise the fixed-target scaler using the real Settings
                        # page and wait for its 15-second confirmation to expire.
                        def click(button=1):
                            send(f"mouse_button {button}")
                            send("mouse_button 0", 0.5)

                        def move(x, y):
                            while x or y:
                                dx, dy = max(-75, min(75, x)), max(-75, min(75, y))
                                send(f"mouse_move {dx} {dy}", 0.12)
                                x, y = x - dx, y - dy

                        move(5, 5)
                        click(2)
                        send("sendkey up 75")
                        send("sendkey ret 75", 1)
                        # The Advanced report is modal and must not apply a
                        # change. Compare the center away from focus cues,
                        # the pointer, and the taskbar clock.
                        def center(label):
                            send(f"screendump {label}.ppm", 0.4)
                            frame = rgb_frame(folder / f"{label}.ppm", ow, oh)
                            region = bytearray()
                            for y in range(oh // 2 - 60, oh // 2 + 60):
                                i = (y * ow + ow // 2 - 80) * 3
                                region.extend(frame[i:i + 160 * 3])
                            return region

                        move(20, -93)
                        click()
                        move(42, 166)
                        settings = center("settings")
                        click()
                        report = center("advanced")
                        if sum(a != b for a, b in zip(settings, report)) < 1000:
                            raise RuntimeError("Advanced did not open the display report")
                        send("sendkey ret 75", 0.6)
                        if center("returned") != settings:
                            raise RuntimeError("Enter did not restore Display Properties")
                        offset, desired = (31, "1024x576") if medium == "wide" else (61, "1366x768")
                        for x, y in [(-63, -41), (-46, offset), (116, 60 - offset)]:
                            move(x, y)
                            click()
                        wait(f"display mode changed {desired}x32")
                        send("screendump scaled.ppm", 0.4)
                        rgb_frame(folder / "scaled.ppm", ow, oh)
                        wait(f"display mode changed {w}x{h}x32")
                        print(f"Passed {name}  {w}x{h} -> {desired} -> {w}x{h} on {ow}x{oh}", flush=True)
                        return
                    send("sendkey meta_l-r 90", 1)
                    pid = wait(r"desktop PE role=1 pid=(\d+) ").group(1)
                    if medium == "fallback":
                        # The calibrated pointer deltas below are USB-specific.
                        send("sendkey esc 85")
                    else:
                        for dx, dy in [(-75, 75), (-75, 75), (-4, 7)]:
                            send(f"mouse_move {dx} {dy}")
                        send("mouse_button 1")
                        send("mouse_button 0")
                    wait(rf"desktop process exited pid={pid} status=0 mappings_retired=true")
                if "panic" in log():
                    raise RuntimeError(log()[-1600:])
                print(f"Passed {name}  {summary.group(0)}", flush=True)
            finally:
                if vm.poll() is None:
                    vm.terminate()
                    try:
                        vm.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        vm.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("--code", type=Path, required=True, help="OVMF code image")
    parser.add_argument("--vars", type=Path, required=True, help="Matching OVMF variable template")
    parser.add_argument("--kvm", action="store_true")
    parser.add_argument("--high-ram", action="store_true",
                        help="Use 32 GiB with a 2 GiB PCI hole and check high desktop page tables")
    wireless = parser.add_mutually_exclusive_group()
    wireless.add_argument("--iwl6300-lab", action="store_true",
                          help="Check staging and the opt-in wireless diagnostics entry")
    wireless.add_argument("--iwl6300-scan", action="store_true",
                          help="Check Intel firmware staging and passive scan boot option")
    wireless.add_argument("--iwl6300-runtime", action="store_true",
                          help="Check Intel firmware staging and runtime replay boot option")
    wireless.add_argument("--iwl6300-calibrate", action="store_true",
                          help="Check Intel firmware staging and the default calibration option")
    wireless.add_argument("--iwl6300-rx", action="store_true",
                        help="Check the optional Intel firmware module and default RX boot option")
    profile = parser.add_mutually_exclusive_group()
    profile.add_argument("--checkpoint", action="store_true", help="Only check the pre-desktop CPU diagnostics")
    profile.add_argument("--ehci", action="store_true", help="Check EHCI input, dual controllers and stop")
    profile.add_argument("--virtio-gpu", action="store_true",
                         help="Check VirtIO-VGA 2D scanout, Gears, shutdown and allocation failure")
    profile.add_argument("--virgl", action="store_true",
                         help="Check VirGL color/depth, OpenGL display lists and shutdown with SDL GL")
    profile.add_argument("--gears", action="store_true", help="Check Gears motion and keyboard controls")
    profile.add_argument("--network", action="store_true", help="Check two independent Ethernet adapters and WLAN discovery")
    profile.add_argument("--wuxga", action="store_true", help="Check Gears and BasicDisplay composition at 1920x1200")
    profile.add_argument("--wide", action="store_true", help="Only check laptop resolution and rollback")
    parser.add_argument("--virgl-cursor-inside", action="store_true",
                        help="Use the same interior cursor for both VirGL redraw sequences")
    parser.add_argument("--virgl-profile", action="store_true",
                        help="Require VirGL timing counters from a kernel built with --features virgl-profile")
    parser.add_argument("--gears-reference", type=Path, help="Compare Gears with a Windows PPM")
    parser.add_argument("--texture-references", type=Path, help="Directory with gl-nearest.ppm, gl-linear.ppm and gl-mipmap.ppm")
    options = parser.parse_args()
    if options.virgl_cursor_inside and not options.virgl:
        parser.error("--virgl-cursor-inside requires --virgl")
    if options.virgl_profile and not options.virgl:
        parser.error("--virgl-profile requires --virgl")
    if options.texture_references and not (options.virgl or options.virtio_gpu):
        parser.error("--texture-references requires --virgl or --virtio-gpu")
    if options.gears_reference and not (options.gears or options.wuxga or options.virtio_gpu or options.virgl):
        parser.error("--gears-reference requires --gears, --wuxga, --virtio-gpu or --virgl")
    cases = ("wide", "scaled") if options.wide else ("cd", "usb", "checkpoint", "basic", "writes")
    if options.wuxga or options.gears or options.network or options.virtio_gpu or options.virgl:
        cases = ("cd",)
    if options.ehci:
        cases = ("cd", "dual", "checkpoint", "fallback")
    if options.checkpoint:
        cases = ("checkpoint",)
    for efi in (False, True):
        for mode in cases:
            guest(options, efi, mode)
            if options.virtio_gpu:
                guest(options, efi, mode, limited=True)
                guest(options, efi, "basic")
