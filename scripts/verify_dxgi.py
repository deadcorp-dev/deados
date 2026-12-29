"""Reconcile DxDiag reports with the VirGL driver after a clean guest shutdown."""
import csv
import io
import re
import struct
import zlib

from storage_image import CAPACITY, FILES, RECORD_BYTES, ROOT_BYTES

TRIALS = 3


def reports(disk):
    # Only the fresh DOSFS volume created for this VM. Read the committed
    # bank of each report rather than matching stale bytes in the raw image.
    with disk.open("rb") as f:
        roots = [f.read(ROOT_BYTES) for _ in range(2)]
        root = max(roots, key=lambda r: int.from_bytes(r[16:24], "little"))
        if (root[:8] != b"DOSFS01\0" or int.from_bytes(root[12:16], "little") != FILES
                or zlib.crc32(root[:-4]) != int.from_bytes(root[-4:], "little")):
            raise RuntimeError("Invalid DxDiag report volume")
        for i in range(FILES):
            start = 64 + i * RECORD_BYTES
            entry = root[start:start + RECORD_BYTES]
            length, = struct.unpack_from("<Q", entry, 8)
            bank, kind, units, checksum = struct.unpack_from("<BBHI", entry, 52)
            name = entry[64:64 + units * 2].decode("utf-16le")
            if not name.lower().endswith(".csv"):
                continue
            if bank > 1 or kind or length > CAPACITY:
                raise RuntimeError(f"Bad report record {name}")
            f.seek(2 * ROOT_BYTES + (2 * i + bank) * CAPACITY)
            data = f.read(length)
            if len(data) != length or zlib.crc32(data) != checksum:
                raise RuntimeError(f"Damaged report {name}")
            rows = csv.DictReader(io.StringIO(data.decode("utf-8")))
            row, = [r for r in rows if r["test"] == "benchmark" and r["api"] == "Direct3D 11"]
            yield row


def require_direct_trial(i, presents, transfers):
    if presents != 60 or transfers != 0:
        raise RuntimeError(f"Trial {i} required 60 direct presents, got {presents} and {transfers} timed reads")


def check(log, disk, *, require_direct=False):
    if ("shutdown processes retired" not in log or "VirGL client restore failed" in log
            or "VirtIO-GPU detached=true reset, backing released" not in log):
        raise RuntimeError("DXGI guest failed to restore or shut down")
    trials = list(reports(disk))
    if len(trials) != TRIALS:
        raise RuntimeError(f"Expected {TRIALS} benchmark reports, got {len(trials)}")
    direct = reads = 0
    for i, row in enumerate(trials, 1):
        presents = int(row["timed_gpu_presents"])
        transfers = int(row["timed_gpu_readbacks"])
        if (row["result"] != "Passed" or row["checks_passed"] != "2" or row["samples"] != "60"
                or row["gpu_rejected"] != "0" or row["timed_gpu_rejected"] != "0"
                or not 0 < presents <= 60 or presents + transfers != 60
                or int(row["gpu_presents"]) != presents
                or int(row["gpu_readbacks"]) - transfers not in (2, 3)):
            raise RuntimeError(f"Unexpected D3D11 report {row}")
        if require_direct:
            require_direct_trial(i, presents, transfers)
        direct += presents
        reads += int(row["gpu_readbacks"])
        print(f"Trial {i} {presents=} readbacks={transfers} median_us={row['median_us']} "
              f"p95_us={row['p95_us']} total_us={row['total_us']}")
    retired = re.search(r"VirGL context retired draws=(\d+) read_bytes=(\d+) presents=(\d+) restores=(\d+)", log)
    window = re.search(r"VirGL DXGI client=(\d+)x(\d+) at", log)
    if not retired or not window:
        raise RuntimeError("Missing DXGI window or VirGL retirement")
    draws, size, frames, restores = map(int, retired.groups())
    width, height = map(int, window.groups())
    if (draws != reads or frames != direct or not 0 < restores <= direct
            or size != (2 * reads + restores) * width * height * 4):
        raise RuntimeError(f"Driver counts disagree with DxDiag: {retired[0]}")
    # The keyboard-only launches leave the pointer over the preview.
    cursor = re.search(r"VirGL cursor masked=(\d+) uploads=(\d+)", log)
    if not cursor or tuple(map(int, cursor.groups())) != (direct, 1):
        raise RuntimeError("Expected the same cursor on every direct frame")
    print(cursor[0])
    print(retired[0])
    if "VirGL profile hz=" in log:
        check_profile(log, direct, reads, restores)


def check_profile(log, direct, reads, restores):
    hz = int(re.search(r"VirGL profile hz=(\d+)", log)[1])
    swaps = re.search(r"VirGL swaps direct=(\d+) window=(\d+) compositor=(\d+) busy=(\d+) restores=(\d+)", log)
    if not swaps or not hz:
        raise RuntimeError("Missing DXGI profile")
    n, window, compositor, busy, restored = map(int, swaps.groups())
    if n != direct or restored != restores or n + window + compositor + busy != 60 * TRIALS:
        raise RuntimeError(f"Invalid presentation counters: {swaps[0]}")
    print(swaps[0])
    waits = re.search(r"VirGL target waits=(\d+) resumed=(\d+) expired=(\d+)", log)
    if waits:
        parked, resumed, expired = map(int, waits.groups())
        if (resumed > direct or expired > compositor or resumed + expired > parked
                or parked - resumed > window + compositor + busy):
            raise RuntimeError(f"Inconsistent presentation waits: {waits[0]}")
        print(waits[0])
    disjoint = re.search(r"VirGL swap disjoint=(\d+)", log)
    if not disjoint or int(disjoint[1]) > direct:
        raise RuntimeError("Invalid disjoint swap count")
    print(disjoint[0])
    blocked = 0
    for event in re.finditer(r"VirGL swap blocked=(\w+) count=(\d+)", log):
        blocked += int(event[2])
        print(event[0])
    if blocked != window:
        raise RuntimeError(f"Expected {window} window fallbacks, accounted for {blocked}")
    for line in re.findall(r"VirGL swap barrier op=\d+ count=\d+", log):
        print(line)
    # Each timed frame submits its complete list with Present. Two warm-up
    # draws per trial resolve before Present to validate staging pixels.
    expected = {"DrawWait": 62 * TRIALS, "SwapBlit": 0, "SwapFlush": direct,
                "Color": reads, "Depth": reads, "RestoreRead": restores, "RestoreCopy": restores}
    for name in expected:
        event = re.search(rf"VirGL time {name} count=(\d+) ticks=(\d+) peak=(\d+)", log)
        if not event:
            raise RuntimeError(f"Missing timing for {name}")
        count, ticks, peak = map(int, event.groups())
        if (count != expected[name] or (not count and (peak or ticks))
                or (count and not 0 < peak <= ticks <= count * peak)):
            raise RuntimeError(f"Unexpected timing: {event[0]}")
        mean = ticks * 1e6 / hz / count if count else 0
        print(f"{name} {count=} mean_us={mean:.2f} peak_us={peak * 1e6 / hz:.2f}")
