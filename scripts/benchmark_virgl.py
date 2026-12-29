"""Run paired Windows and VirGL compute/display trials, one guest at a time.

Example on the Windows build host:
  python scripts/benchmark_virgl.py --qemu PATH --frames 600 --trials 2

Each pair reverses the order of the isolated and concurrent runs.
Keep other guests and builds out of the measured intervals. The output
directory contains the live comparison log, serial and host traces, and
verified metrics for each run. A failed trial stops the series.
"""

import argparse
import hashlib
import re
import json
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile

import check_gpu_trace as trace
from verify_gl import ROOT


def binaries(qemu, root=ROOT, reference=False):
    target = root / "target"
    profile = "virgl-reference" if reference else "virgl-profile"
    paths = dict(qemu=qemu, kernel=target / profile / "x86_64-unknown-none/release/deados-kernel",
                 x64=target / "user/deados_runtime.dll", x86=target / "user32/deados_runtime.dll")
    return {k: hashlib.sha256(path.read_bytes()).hexdigest() for k, path in paths.items()}


def identify(log, arch, before, after):
    kernels = re.findall(rb"^DevLink kernel ([0-9a-f]{16})\r?$", log, re.MULTILINE)
    probes = re.findall(rb"^compute (.+) (x64|x86) ([0-9a-f]{64})\r?$", log, re.MULTILINE)
    if before is not None and before != after:
        raise RuntimeError("Graphics binaries changed while the guest was running")
    if kernels != [after["kernel"][:16].encode()]:
        raise RuntimeError("Guest image does not identify the measured kernel")
    if len(probes) != 1 or probes[0][1].decode() != arch:
        raise RuntimeError("Missing or ambiguous Windows probe identity")
    return dict(sha256=after, probe=probes[0][2].decode(), windows=probes[0][0].decode(errors="replace"))


ARENA_FIELDS = """
reservations hits growths reclaims revoked_bytes denied exhausted fragmented
peak_bytes peak_padding live_slots live_bytes
""".split()


def arena_metrics(data, pid):
    """Classify holes separately from capacity and handle admission failures."""
    prefix = f"VirGL arena pid={pid} "
    if prefix not in data:
        return None  # Older profiles had no arena summary.
    fields = " ".join(name + r"=([0-9]+)" for name in ARENA_FIELDS)
    matches = re.findall(prefix + fields + r"!\r?$", data, re.MULTILINE)
    if len(matches) != 1 or data.count(prefix) != 1:
        raise RuntimeError("Missing or repeated arena summary")
    a = dict(zip(ARENA_FIELDS, map(int, matches[0])))
    admission = a["denied"] - a["fragmented"] - a["exhausted"]
    if (admission < 0 or a["hits"] + a["growths"] + a["reclaims"] > a["reservations"]
            or a["peak_padding"] > a["peak_bytes"] or a["live_bytes"] > a["peak_bytes"]
            or bool(a["live_slots"]) != bool(a["live_bytes"]) or a["live_slots"] > a["reservations"]):
        raise RuntimeError("Inconsistent arena counters")
    return dict(a, admission_denied=admission)


def profile_metrics(data, pid):
    """Report cumulative device timing separately from the display interval."""
    result = {}
    times = {}
    prefix = f"VirGL timing pid={pid} "
    rows = re.findall(prefix + r"(\w+) count=(\d+) ticks=(\d+) peak=(\d+) hz=(\d+) gpu_bytes=(\d+)\r?$",
                      data, re.MULTILINE)
    if len(rows) != data.count(prefix):
        raise RuntimeError("Truncated device timing summary")
    for stage, count, ticks, peak, hz, size in rows:
        count, ticks, peak, hz, size = map(int, (count, ticks, peak, hz, size))
        if (stage in times or not hz or not size or not peak <= ticks <= count * peak
                or (hz, size) != tuple(map(int, rows[0][-2:]))):
            raise RuntimeError(f"Invalid timing summary for {stage}")
        times[stage] = dict(count=count, ticks=ticks, peak_ticks=peak,
                            total_ms=ticks * 1000 / hz, peak_us=peak * 1e6 / hz,
                            mean_us=ticks * 1e6 / hz / count if count else None)
    arena = arena_metrics(data, pid)
    if arena is not None:
        result["arena"] = arena
    if times:
        # The device and the guest clock calibrate the TSC separately.
        # Keep the original units so a slow calibration remains visible.
        result["queue_tsc_hz"] = int(rows[0][-2])
        result["timing"] = times
    return result


def require_pairs(guest):
    steady = guest["steady_state"]
    # One response can belong to a packet posted before the first sample.
    carried = guest["initial"].get("paired", 0) - guest["initial"].get("paired_retired", 0)
    if steady.get("paired", 0) < 1 or steady.get("paired_retired", 0) <= carried:
        raise RuntimeError("No second 3D packet posted and retired inside the measured interval")


def trial(args, directory, arch, concurrent, reuse, reference=False):
    directory.mkdir()
    cmd = [sys.executable, "-B", "scripts/verify_gl.py", "compute", "--virgl",
           "--range-stress", "--trace-dir", directory, "--arch", arch,
           "--frames", str(args.frames), "--memory-mib", str(args.memory_mib),
           "--qemu", args.qemu.resolve()]
    if reuse:
        cmd.append("--reuse-build")
    if reference:
        cmd.append("--reference-profile")
    launches = args.worker_launches if concurrent else 0
    if concurrent:
        cmd.extend(["--concurrent", "--worker-launches", str(launches)])
        if args.second_worker:
            cmd.append("--second-worker")
            launches += 1
    print(directory, flush=True)
    before = binaries(args.qemu, reference=reference) if reuse else None
    with (directory / "live.log").open("xb") as log:
        subprocess.run(cmd, stdout=log, stderr=subprocess.STDOUT, cwd=ROOT, check=True)
    identity = identify((directory / "live.log").read_bytes(), arch, before,
                        binaries(args.qemu, reference=reference))
    saved, = directory.glob("graphics-*")
    serial = (saved / "serial.log").read_bytes()
    data = serial.decode(errors="replace")
    window = trace.display_window(serial, args.frames)
    host = trace.host_activity((saved / "host-gpu.log").read_text(errors="replace"), window)
    guest = trace.check(data, args.frames, concurrent=concurrent, no_waits=True)
    if "draw_us" not in guest or "gap_us" not in guest:
        raise RuntimeError("Missing draw or between-frame timings")
    if not host["sampled_3d"] or not host["process"]:
        raise RuntimeError("Missing interval CPU or idle-inclusive GPU measurements")
    if guest["worker_launches"] != launches or '"range_stress=1\\n"' not in data:
        raise RuntimeError("Wrong workload or worker count")
    if concurrent and (len(guest["workers"]) != 1 + int(args.second_worker)
                       or any(p["interval_reads"] == 0 for p in guest["workers"].values())):
        raise RuntimeError("Compute worker made no progress during display")
    if concurrent and args.require_pairs:
        require_pairs(guest)
    if concurrent and args.require_grouped and not guest["steady_state"].get("grouped", 0):
        raise RuntimeError("No compute dispatch shared earlier packet setup")
    profile = profile_metrics(data, guest["guest_pid"])
    result = dict(arch=arch, concurrent=concurrent, trace=saved.name, guest=guest, host=host, profile=profile,
                  frames=args.frames, memory_mib=args.memory_mib, identity=identity)
    (directory / "metrics.json").write_text(json.dumps(result, indent=2, allow_nan=False) + "\n")
    return result


def summarize(series):
    rows = []
    for r in series:
        g = r["guest"]
        rows.append(dict(fps=g["guest_fps"], frame_p95_us=g["frame_us"]["p95"],
                         frame_p50_us=g["frame_us"]["p50"], frame_max_us=g["frame_us"]["p100"],
                         swap_p50_us=g["swap_us"]["p50"], swap_p95_us=g["swap_us"]["p95"],
                         draw_p50_us=g["draw_us"]["p50"], draw_p95_us=g["draw_us"]["p95"],
                         gap_p50_us=g["gap_us"]["p50"], gap_p95_us=g["gap_us"]["p95"],
                         worker_reads_per_second=g["worker_reads_per_second"],
                         grouped=g["steady_state"].get("grouped", 0),
                         paired=g["steady_state"].get("paired", 0),
                         paired_retired=g["steady_state"].get("paired_retired", 0),
                         retries=g["steady_state"]["retries"],
                         qemu_cpu_cores=r["host"]["process"]["mean_cpu_cores"]))
    if all("mean_host_cpu_percent" in r["host"]["process"] for r in series):
        for row, result in zip(rows, series):
            row["host_cpu_percent"] = result["host"]["process"]["mean_host_cpu_percent"]
    return {key: statistics.median(row[key] for row in rows) for key in rows[0]}


def diagnostics(series):
    """Keep steady display rates separate from whole-device totals and worst observed limits."""
    intervals = []
    peaks = []
    totals = []
    ticks = []
    for trial in series:
        g = trial["guest"]
        s = g["steady_state"]
        n = s["displayed"]
        if n <= 0 or n + 1 != g["direct_frames"]:
            raise RuntimeError("Inconsistent steady display count")
        row = dict(batches_per_frame=s["batches"] / n, reuses_per_frame=s["reused"] / n,
                   desktop_overlaps_per_frame=s["desktop_overlaps"] / n,
                   waits=s["waits"], desktop_waits=s["desktop_waits"], uploads=s["uploads"],
                   highest_engine_mean_percent=max(e["mean_percent"] for e in trial["host"]["sampled_3d"].values()))
        if s.get("dispatches"):
            row["grouped_percent"] = 100 * s["grouped"] / s["dispatches"]
        if g["workers"]:
            least = min(w["interval_reads"] for w in g["workers"].values())
            row["smallest_worker_share_percent"] = 100 * least / g["worker_interval_reads"]
        intervals.append(row)
        peaks.append(g["peaks"])
        # The stage timers overlap. In particular StreamCall includes StreamTrace.
        # These are cumulative, including worker launches and explicit reads.
        stages = trial["profile"].get("timing", {})
        totals.append({name: s["total_ms"] / g["direct_frames"] for name, s in stages.items()})
        ticks.append({name: s["ticks"] / g["direct_frames"] for name, s in stages.items() if "ticks" in s})

    def medians(rows):
        return {key: statistics.median(r[key] for r in rows) for key in rows[0] if all(key in r for r in rows)}

    worst = {key: max(p[key] for p in peaks) for key in ("chains", "peak_sealed", "peak_stream_bytes",
             "auxiliary_bytes") if all(key in p for p in peaks)}
    worst["minimum_free_pages"] = min(p["minimum_free_pages"] for p in peaks)
    if series[0]["guest"]["workers"]:
        worst["empty_display_intervals"] = max(t["guest"]["worker_max_empty_intervals"] for t in series)
    report = dict(trials=len(series), steady_medians=medians(intervals), worst=worst,
                  device_median_ms_per_display=medians(totals),
                  device_median_ticks_per_display=medians(ticks))
    if all("queue_tsc_hz" in t["profile"] for t in series):
        rates = [t["profile"]["queue_tsc_hz"] for t in series]
        report["queue_tsc_hz"] = dict(minimum=min(rates), maximum=max(rates))
    return report


def validate_comparison(expected, result):
    # The kernel is the sole variable between adjacent trials. The
    # workload includes the Windows executable, not just its markers.
    def shared(row):
        identity = row["identity"]
        common = {k: v for k, v in identity["sha256"].items() if k != "kernel"}
        return (common, identity["probe"], identity["windows"], row["host"]["driver"],
                row["arch"], row["concurrent"], row["frames"], row["memory_mib"])
    if (shared(expected) != shared(result)
            or expected["identity"]["sha256"]["kernel"] == result["identity"]["sha256"]["kernel"]):
        raise RuntimeError("Comparison requires distinct kernels with identical probes, runtimes and host")


def paired_changes(reference, candidate):
    """Candidate minus reference for each adjacent pair, including outliers.

    Keep the order used in main. A difference of series medians can hide
    changes within pairs when host load varies between trials.
    """
    if not reference or len(reference) != len(candidate):
        raise RuntimeError("Incomplete paired series")
    trials = []
    for i, (old, new) in enumerate(zip(reference, candidate)):
        validate_comparison(old, new)
        if old["identity"] != reference[0]["identity"] or new["identity"] != candidate[0]["identity"]:
            raise RuntimeError("Paired series changed builds or probes")
        before, after = summarize([old]), summarize([new])
        delta = {key: after[key] - value for key, value in before.items() if key in after}
        pair = dict(reference=old["trace"], candidate=new["trace"],
                    reference_first=i % 2 == 0, delta=delta)
        if all("queue_tsc_hz" in r.get("profile", {}) for r in (old, new)):
            pair["queue_tsc_hz"] = dict(reference=old["profile"]["queue_tsc_hz"],
                                        candidate=new["profile"]["queue_tsc_hz"])
        trials.append(pair)
    medians = {k: statistics.median(t["delta"][k] for t in trials)
               for k in trials[0]["delta"] if all(k in t["delta"] for t in trials)}
    return dict(trials=trials, median_delta=medians)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--qemu", type=Path, required=True)
    parser.add_argument("--arch", choices=("x64", "x86"), nargs="+", default=["x64", "x86"])
    parser.add_argument("--frames", type=int, default=600)
    parser.add_argument("--trials", type=int, default=2, help="Pairs per architecture")
    parser.add_argument("--require-grouped", action="store_true",
                        help="Require adjacent compute dispatches to share setup in every concurrent run")
    parser.add_argument("--require-pairs", action="store_true",
                        help="Require a second outstanding 3D packet through completion in every concurrent run")
    parser.add_argument("--second-worker", action="store_true")
    parser.add_argument("--worker-launches", type=int, choices=range(1, 17), default=1)
    parser.add_argument("--memory-mib", type=int, choices=(512, 768, 1024, 2048), default=2048)
    parser.add_argument("--reuse-build", action="store_true", help="Use an up-to-date profile kernel and runtime")
    parser.add_argument("--compare-profile", action="store_true",
                        help="Alternate with target/virgl-reference, a saved build with the same directory layout")
    args = parser.parse_args()
    if args.compare_profile and (not args.reuse_build or args.trials < 2):
        parser.error("--compare-profile requires --reuse-build and at least two trials for both orders")
    if args.frames not in range(600, 3601, 2) or args.trials < 1:
        parser.error("Use an even frame count from 600 to 3600 and a positive trial count")
    if len(set(args.arch)) != len(args.arch) or not args.qemu.is_file():
        parser.error("Choose distinct architectures and an existing QEMU executable")
    output = ROOT / "target"
    output.mkdir(exist_ok=True)
    root = Path(tempfile.mkdtemp(dir=output, prefix="virgl-trials-"))
    series = {}
    baseline = {}
    reuse = args.reuse_build
    for i in range(args.trials):
        for arch in args.arch:
            for concurrent in ((True, False) if i % 2 else (False, True)):
                key = arch + ("-concurrent" if concurrent else "-isolated")
                order = (True, False) if i % 2 == 0 else (False, True)
                previous = None
                for reference in order if args.compare_profile else (False,):
                    name = ("reference-" if reference else "") + key
                    result = trial(args, root / f"{i+1}-{name}", arch, concurrent, reuse, reference)
                    identity = result["identity"]
                    common = (identity["sha256"], identity["windows"], result["host"]["driver"])
                    if (common != baseline.setdefault(reference, common)
                            or name in series and identity != series[name][0]["identity"]):
                        raise RuntimeError("Refusing to combine results from different builds, hosts or probes")
                    if previous is not None:
                        validate_comparison(previous, result)
                    previous = result
                    reuse = True
                    series.setdefault(name, []).append(result)
                    print(name, summarize(series[name]), flush=True)
    if args.compare_profile:
        changes = {key: paired_changes(series["reference-" + key], values)
                   for key, values in series.items() if not key.startswith("reference-")}
        (root / "paired.json").write_text(json.dumps(changes, indent=2, allow_nan=False) + "\n")
    medians = {key: summarize(values) for key, values in series.items()}
    details = {key: diagnostics(values) for key, values in series.items()}
    (root / "diagnostics.json").write_text(json.dumps(details, indent=2, allow_nan=False) + "\n")
    (root / "medians.json").write_text(json.dumps(medians, indent=2, allow_nan=False) + "\n")


if __name__ == "__main__":
    main()
