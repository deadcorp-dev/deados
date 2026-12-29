"""Recheck a saved Windows VirGL compute trace, including QEMU engine activity.

Run after verify_gl.py compute or verify_d3d11.py --require-compute with
--trace-dir. Requires host telemetry and the guest serial log from one VM.
This supplements the live verifier's Windows comparison and pixel checks.
"""

import argparse
import contextlib
import json
import sys
import math
import statistics
from pathlib import Path
import re

from verify_compositor import expand_graphics_trace, stream_events, verify_resident, verify_worker


def host_activity(log, window=None):
    modules = re.findall(r"^modules pid_(\d+) ([^\n]*)", log.lower(), re.MULTILINE)
    if len({pid for pid, _ in modules}) != 1:
        raise RuntimeError("Missing or ambiguous QEMU process")
    pid = modules[0][0]
    names = {name for _, line in modules for name in line.split()}
    drivers = [name for name in names if re.fullmatch(r"(?:ig\w*icd|atio|nvoglv)\w*\.dll", name)]
    if (len(drivers) != 1 or not any(name.startswith("libvirglrenderer") for name in names)
            or any(re.search("warp|mesa|gallium|llvmpipe|softpipe|swrast|swiftshader", name)
                   for name in names)):
        raise RuntimeError(f"Unverified or ambiguous host driver modules {sorted(names)}")
    readings = []
    inside = []
    bounds = None
    samples = {}
    process = []
    load = []
    include_zero = f"Counters pid_{pid} include-zero-3d" in log.splitlines()
    for line in log.lower().splitlines():
        fields = line.split()
        if len(fields) == 7 and fields[:2] == ["host", f"pid_{pid}"]:
            start, end, stamp, cpu, resident = map(int, fields[2:])
            if window is None or window[0] <= start <= end <= window[1]:
                process.append((stamp, cpu, resident))
            continue
        if fields[:1] == ["window"]:
            bounds = None
            if len(fields) == 4 and fields[1] == f"pid_{pid}":
                bounds = tuple(map(int, fields[2:]))
            continue
        within = bool(window and bounds and window[0] <= bounds[0] <= bounds[1] <= window[1])
        if len(fields) == 3 and fields[:2] == ["load", f"pid_{pid}"]:
            value = float(fields[2].replace(",", "."))
            if (not window or within) and 0 <= value <= 100:
                load.append(value)
            continue
        if (len(fields) == 3 and fields[1].startswith(f"pid_{pid}_")
                and fields[1].endswith("_engtype_3d")):
            value = float(fields[2].replace(",", "."))
            if not math.isfinite(value) or value < 0:
                continue
            if include_zero and (not window or within):
                samples.setdefault(fields[1], []).append(value)
            if value > 0:
                readings.append(value)
                if within:
                    inside.append(value)
    if not readings:
        raise RuntimeError("No matching positive 3D engine samples")
    print(f"QEMU PID {pid}, {drivers[0]}, {len(readings)} positive 3D samples, "
          f"peak {max(readings):.3f}% across the VM lifetime")
    if window:
        if not inside:
            raise RuntimeError("No matching 3D sample entirely inside the display interval")
        print(f"{len(inside)} positive 3D samples between first and last display, peak {max(inside):.3f}%")
    # Keep engines separate. The counter reports sampled QEMU 3D
    # utilization, including SDL. It cannot attribute time to one shader.
    engines = {name: dict(count=len(values), idle=values.count(0),
                          mean_percent=statistics.fmean(values), peak_percent=max(values))
               for name, values in samples.items()}
    usage = None
    if len(process) >= 2 and all(b[0] > a[0] and b[1] >= a[1] for a, b in zip(process, process[1:])):
        ticks = process[-1][0] - process[0][0]
        cpu = process[-1][1] - process[0][1]
        usage = dict(samples=len(process), seconds=ticks / 1e7, cpu_seconds=cpu / 1e7,
                     mean_cpu_cores=cpu / ticks, peak_working_set_bytes=max(p[2] for p in process))
        if load:
            usage.update(host_cpu_samples=len(load), mean_host_cpu_percent=statistics.fmean(load))
    return dict(qemu_pid=int(pid), driver=drivers[0], positive_3d_samples=len(readings),
                sampled_3d=engines, process=usage,
                peak_3d_percent=max(readings), display_samples=len(inside) if window else None,
                display_peak_3d_percent=max(inside) if inside else None)


def display_window(serial, frames):
    # Use raw bytes to keep CRLF and non-ASCII console output in the count.
    reports = list(re.finditer(rb"VirGL pipeline pid=(\d+) [^\n]+\n", serial))
    if len(reports) != frames or len({m[1] for m in reports}) != 1:
        raise RuntimeError("Missing or ambiguous display interval")
    return reports[0].end(), reports[-1].start()


def check(data, frames, concurrent=False, no_waits=False):
    data = expand_graphics_trace(data)
    marker = "stream_indices" if frames else "chain_words"
    owners = re.findall(rf'debug A pid=(\d+) "{marker}=1\\n"', data)
    if len(owners) != 1:
        raise RuntimeError("Missing or ambiguous rendering process")
    pid = owners[0]
    if (f"desktop process exited pid={pid} status=0 mappings_retired=true" not in data
            or "VirGL probe inside=" not in data or "service=virtiogpu state=Started failure=None" not in data):
        raise RuntimeError("Missing guest device check or process teardown")
    events = stream_events(data, pid)
    if not frames:
        verify_resident(data, pid, events, False)
        verify_resident(data, pid, events, False, textured=True)
        return
    progress = {}
    launches = 0
    if concurrent or "GPU worker ready" in data:
        if f'debug A pid={pid} "concurrent_words=1\\n"' not in data:
            raise RuntimeError("Incomplete worker output")
        progress, launches = verify_worker(data, pid, events)
    metrics = verify_resident(data, pid, events, True, frames=frames)
    if no_waits:
        reports = re.findall(rf"VirGL pipeline pid={pid} ([^\n]+)", data)
        for key in ("waits", "desktop_waits"):
            values = [re.search(rf"\b{key}=(\d+)", report)[1] for report in reports]
            if len(values) != frames or len(set(values)) != 1:
                raise RuntimeError(f"Blocking wait during steady state ({key})")
    elapsed = metrics["steady_state"]["ms"]
    workers = sum(p["chains"] for p in progress.values())
    completed = sum(p["interval_reads"] for p in progress.values())
    gap = max((p["max_empty_intervals"] for p in progress.values()), default=None)
    rate = 1000 * completed / elapsed if elapsed else None
    for worker, p in progress.items():
        p["reads_per_second"] = 1000 * p["interval_reads"] / elapsed if elapsed else None
        print(f"Worker {worker} completed {p['interval_reads']} reads over {elapsed} guest ms, "
              f"longest run without a completion was {p['max_empty_intervals']} display intervals")
    return dict(metrics, guest_pid=int(pid), worker_chains=workers, workers=progress,
                worker_interval_reads=completed, worker_reads_per_second=rate,
                worker_max_empty_intervals=gap, worker_launches=launches)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace", type=Path)
    kind = parser.add_mutually_exclusive_group(required=True)
    kind.add_argument("--frames", type=int, help="Expected GL frame count")
    kind.add_argument("--d3d", action="store_true", help="Check D3D11 compute and indexed draws")
    parser.add_argument("--concurrent", action="store_true", help="Require a second GL process")
    parser.add_argument("--no-waits", action="store_true", help="Reject blocking frame or desktop waits after warm-up")
    parser.add_argument("--during-frames", action="store_true",
                        help="Require a complete QEMU 3D counter sample between GL display fences")
    parser.add_argument("--json", action="store_true",
                        help="Write verified GL benchmark metrics to stdout and progress to stderr")
    args = parser.parse_args()
    if args.json and args.d3d:
        parser.error("--json requires --frames")
    if args.d3d and (args.concurrent or args.no_waits or args.during_frames):
        parser.error("--concurrent, --during-frames and --no-waits require --frames")
    if not args.d3d and args.frames not in range(6, 3601, 2):
        parser.error("--frames requires an even count from 6 to 3600")
    serial = (args.trace / "serial.log").read_bytes()
    window = display_window(serial, args.frames) if args.during_frames else None
    with contextlib.redirect_stdout(sys.stderr if args.json else sys.stdout):
        host = host_activity((args.trace / "host-gpu.log").read_text(errors="replace"), window)
        guest = check(serial.decode(errors="replace"), args.frames, args.concurrent, args.no_waits)
    if args.json:
        print(json.dumps(dict(trace=args.trace.name, host=host, guest=guest), sort_keys=True, allow_nan=False))


if __name__ == "__main__":
    main()
