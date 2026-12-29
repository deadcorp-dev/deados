"""Run with python scripts/test_gpu_trace.py. Uses synthetic counters only."""

import contextlib
import io
import unittest

from benchmark_virgl import (
    diagnostics, identify, paired_changes, profile_metrics, require_pairs, validate_comparison,
)
from check_gpu_trace import display_window, host_activity
from verify_compositor import (
    PIPELINE_V1, PIPELINE_V2, expand_graphics_trace, frame_timings, packet_counters, verify_rectangle_stream, verify_stream_growth, verify_stream_overwrites,
)
from verify_dxgi import require_direct_trial


class Presentation(unittest.TestCase):
    def test_strict_trial_rejects_even_one_compositor_fallback(self):
        require_direct_trial(2, 60, 0)
        for presents, reads in [(59, 1), (60, 1), (59, 0), (61, 0)]:
            with self.assertRaises(RuntimeError):
                require_direct_trial(1, presents, reads)


class TraceFormat(unittest.TestCase):
    def test_positions_and_complete_fields_survive_expansion(self):
        events = [
            ("queued 7 11 8 64", "queued pid=7 id=11 source=8 words=64"),
            ("draw 7 11 9 23 10 5 4 1 32 0",
             "draw pid=7 id=11 vertices=9 surface=23 positions=10 indices=5 width=4 storage=1 texture=32 reads=0"),
            ("image 7 11 5 4 2 0 23 deferred 0 8 3 6 1",
             "image pid=7 id=11 first=5 size=4x2 target=0 texture=23 queue=deferred reads=0 at=8,3 pitch=6 bgra=1"),
            ("read 7 11 64", "read pid=7 id=11 words=64"),
        ]
        prefix = "deados: VirGL pipeline pid=7 "
        fields = list(map(str, range(len(PIPELINE_V1))))
        report = prefix + "v1 " + " ".join(fields) + "\r\n"
        legacy = prefix + " ".join(f"{k}={v}" for k, v in zip(PIPELINE_V1, fields)) + "\r\n"
        body = "".join(f"deados: VirGL stream1 {raw}\r\n" for raw, _ in events)
        text = "".join(f"deados: VirGL stream {old}\r\n" for _, old in events)
        trial = report + body + report
        self.assertEqual(expand_graphics_trace(trial), legacy + text + legacy)
        self.assertEqual(expand_graphics_trace(legacy + text), legacy + text)
        short = "".join(f"@vg2{raw[0]} {raw.split(' ', 1)[1]}!\r\n" for raw, _ in events)
        self.assertEqual(expand_graphics_trace(report + short + report), legacy + text + legacy)
        self.assertEqual(display_window((report + short + report).encode(), 2),
                         (len(report), len(report + short) + len("deados: ")))
        # The host sampling window ends at the literal pipeline marker.
        self.assertEqual(display_window(trial.encode(), 2), (len(report), trial.rindex("VirGL pipeline")))

    def test_packed_records_keep_raw_display_offsets_and_every_word(self):
        prefix = "deados: VirGL pipeline pid=7 "
        packed = prefix + r"v3 0123456789:;<=>?@ABCDEFGHIJKLMNOP1Q1R1S1T1U1V1W1X1Y1Z1[1\1]1^1_1`1a1b1c1u!" + "\r\n"
        old = prefix + "v2 " + " ".join(map(str, range(len(PIPELINE_V2)))) + "\r\n"
        body = ("@vg3q7;8P2c!\r\n@vg3d7;9G:541P10;!\r\n@vg3i7;5420G008361u!\r\n"
                "@vg3r7;P2Z!\r\n@vg3s717220;!\r\n@vg3fP2P2X6X6710#!\r\n")
        legacy = ("@vg2q 7 11 8 64!\r\n@vg2d 7 11 9 23 10 5 4 1 32 0!\r\n"
                  "@vg2i 7 11 5 4 2 0 23 deferred 0 8 3 6 1!\r\n@vg2r 7 11 64!\r\n"
                  "deados: VirGL surface draw pid=7 source=1 surface=7 size=2x2 queued reads=0\r\n"
                  "deados: VirGL frame client=64x64 at 200,200 fenced pid=7 surface=1 reads=0\r\n")
        data = packed + body + packed
        self.assertEqual(expand_graphics_trace(data), expand_graphics_trace(old + legacy + old))
        self.assertEqual(display_window(data.encode(), 2), (len(packed), data.rindex("VirGL pipeline")))
        for i in range(len(body)):
            if body[i] in "\r\n" or not body[:i].split("\n")[-1].startswith("@vg3"):
                continue
            with self.subTest(i=i), self.assertRaises(RuntimeError):
                expand_graphics_trace(body[:i] + body[i+1:])

    def test_packed_bounds_and_noncanonical_values(self):
        from verify_compositor import packed_fields
        self.assertEqual(packed_fields("0OP1oOPP1oooooo3oooooooooooo?g!"),
                         [0, 31, 32, 1023, 1024, 2**32-1, 2**64-1])
        for bad in ("PC!", "PPPPPPPPPPPP@[!", "P0D!", "7;P2Z", "7;P2W!", "p#!"):
            with self.subTest(bad=bad), self.assertRaises(RuntimeError):
                packed_fields(bad)
        for bad in ("@vg3i7;5420G308361x!", "@vg3d7;P2Z!", "@vg3f7;P2Z!", "@vg3q7;8P2c!x"):
            with self.subTest(bad=bad), self.assertRaises(RuntimeError):
                expand_graphics_trace(bad)

    def test_short_events_require_complete_records(self):
        for event in ("@vg", "@vg3r 1 1 1!", "@vg2z 1 1 1!", "@vg2r 7 11 2", "@vg2r 7 11!",
                      "@vg2q 7 11 x 64!", "@vg2d 7 11 9!", "bad@vg2r 7 11 1!",
                      "@vg2i 7 11 5 4 2 0 23 unknown 0 8 3 6 1!", "@vg2r 7 11 1!noise"):
            with self.subTest(event=event), self.assertRaises(RuntimeError):
                expand_graphics_trace(event + "\n")

    def test_truncation_or_malformed_fields_fail(self):
        for body in ("stream1", "stream2 read 7 11 9", "stream1 draw 7 11 9", "stream1 queued 7 11 9 x", "stream1 read 7 11 9 12",
                     "stream1 image 7 11 5 4 2 0 23 unknown 0 8 3 6 1", "stream1 unknown 1",
                     "pipeline pid=7 v1 0 1", "pipeline pid=7 v2 0 1"):
            with self.subTest(body=body), self.assertRaises(RuntimeError):
                expand_graphics_trace(f"deados: VirGL {body}\n")


class PacketCounters(unittest.TestCase):
    sample = dict(paired=2, paired_retired=1, reversed=0, chains=2, batches=5)

    def test_partial_or_impossible_counts(self):
        m = self.sample
        self.assertEqual(packet_counters([{}]), ())
        self.assertIn("paired", packet_counters([m, dict(m, paired_retired=2, reversed=1)]))
        with self.assertRaises(RuntimeError):
            packet_counters([dict(m, vertex_pairs=0), dict(m, vertex_pairs=1)])
        for bad in [{}, dict(m, chains=1), dict(m, paired_retired=0), dict(m, paired_retired=3),
                    dict(m, reversed=1), dict(m, batches=3), dict(m, paired=3, paired_retired=2),
                    {k: v for k, v in m.items() if k != "reversed"}]:
            with self.subTest(bad=bad), self.assertRaises(RuntimeError):
                packet_counters([m, bad])

    def test_grouped_dispatches_require_deferred_work_and_a_predecessor(self):
        m = dict(self.sample, dispatches=4, deferred=3, grouped=2)
        n = dict(m, dispatches=5, deferred=4, grouped=3)
        self.assertIn("grouped", packet_counters([m, n]))
        for bad in (self.sample, dict(n, deferred=3), dict(n, dispatches=4), dict(n, grouped=5)):
            with self.assertRaises(RuntimeError):
                packet_counters([m, bad])

    def test_require_new_completed_pair_even_with_initial_packet_in_flight(self):
        for carried in (0, 1):
            initial = dict(self.sample, paired_retired=2 - carried)
            for delta in [{}, dict(paired=0, paired_retired=carried), dict(paired=1, paired_retired=carried)]:
                with self.assertRaises(RuntimeError):
                    require_pairs(dict(initial=initial, steady_state=delta))
            require_pairs(dict(initial=initial, steady_state=dict(paired=1, paired_retired=carried + 1)))


class Timings(unittest.TestCase):
    legacy = ('debug A pid=7 "GL frame us 00000005 00000010 00000020 00000020 "\n'
              'debug A pid=7 "GL swap  us 00000005 00000003 00000004 00000004 "\n')
    draw = 'debug A pid=7 "GL draw  us 00000005 00000005 00000010 00000010 "\n'
    gap = 'debug A pid=7 "GL gap   us 00000005 00000040 00000050 00000050 "\n'
    ok = 'debug A pid=7 "phase_timing=1\\n"\n'

    def read(self, phases):
        with contextlib.redirect_stdout(io.StringIO()):
            return frame_timings(self.legacy + phases, 7, 6)

    def test_gap_is_outside_frame_and_old_traces_have_no_phases(self):
        self.assertNotIn("gap_us", self.read(""))
        self.assertEqual(self.read(self.draw + self.gap + self.ok)["gap_us"]["p50"], 64)

    def test_partial_duplicate_unconfirmed_or_overlong_draw(self):
        for phases in (self.draw + self.gap, self.draw + self.ok, self.gap + self.ok,
                       self.draw + self.gap + self.ok * 2, self.draw + self.gap * 2 + self.ok,
                       self.draw.replace("00000010", "00000021") + self.gap + self.ok,
                       self.draw + self.gap.replace("pid=7", "pid=8") + self.ok):
            with self.assertRaises(RuntimeError):
                self.read(phases)


class Activity(unittest.TestCase):
    modules = "Modules pid_23 libvirglrenderer-1.dll igxelpicd64.dll"
    counters = "Counters pid_23 include-zero-3d"

    def read(self, *lines):
        with contextlib.redirect_stdout(io.StringIO()):
            return host_activity("\n".join((self.modules, *lines)), (10, 100))

    def test_idle_samples_and_process_time_inside_frame_fences(self):
        data = self.read(
            self.counters,
            "Host pid_23 0 20 0 0 8192",
            "Window pid_23 5 15",
            "t pid_23_eng_0_engtype_3d 30",
            "Host pid_23 12 13 100 30 280",
            "Window pid_23 10 20",
            "t pid_23_eng_0_engtype_3d 0",
            "t pid_23_eng_1_engtype_3d 2,5",
            "t pid_33_eng_0_engtype_3d 90",
            "Window pid_23 30 90",
            "t pid_23_eng_0_engtype_3d 6",
            "Host pid_23 88 90 10000100 15000030 390",
            "Host pid_23 92 110 20000100 20000030 8192",
        )
        self.assertEqual(data["display_samples"], 2)
        self.assertEqual(data["display_peak_3d_percent"], 6)
        self.assertEqual(data["peak_3d_percent"], 30)
        self.assertEqual(data["process"], dict(samples=2, seconds=1, cpu_seconds=1.5,
                                                mean_cpu_cores=1.5, peak_working_set_bytes=390))
        self.assertEqual(data["sampled_3d"]["pid_23_eng_0_engtype_3d"],
                         dict(count=2, idle=1, mean_percent=3, peak_percent=6))
        self.assertEqual(data["sampled_3d"]["pid_23_eng_1_engtype_3d"]["mean_percent"], 2.5)

    def test_load_is_bounded_by_display_and_cannot_replace_engine_activity(self):
        lines = ("Host pid_23 12 13 100 30 280", "Host pid_23 88 90 10000100 15000030 390",
                 "Window pid_23 0 15", "Load pid_23 91", "Window pid_23 20 30",
                 "Load pid_23 0", "Load pid_33 99", "Load pid_23 nan", "Load pid_23 101",
                 "Window pid_23 31 44", "Load pid_23 52,5")
        with self.assertRaises(RuntimeError):
            self.read(*lines)
        result = self.read(*lines, "t pid_23_eng_0_engtype_3d 3")
        self.assertEqual(result["process"]["host_cpu_samples"], 2)
        self.assertEqual(result["process"]["mean_host_cpu_percent"], 26.25)
        self.assertEqual(result["display_samples"], 1)

    def test_old_traces_cannot_establish_average_utilization(self):
        data = self.read("Window pid_23 15 90", "t pid_23_eng_0_engtype_3d 8")
        self.assertFalse(data["sampled_3d"])
        self.assertIsNone(data["process"])

    def test_idle_foreign_and_out_of_interval_samples_do_not_prove_execution(self):
        for sample in ["0", "nan", "-1", "inf"]:
            with self.assertRaises(RuntimeError):
                self.read(self.counters, "Window pid_23 4 15", "t pid_23_eng_0_engtype_3d 3",
                          "Window pid_23 15 20", "t pid_33_eng_0_engtype_3d 2",
                          f"t pid_23_eng_0_engtype_3d {sample}")

    def test_software_module_invalidates_positive_counters(self):
        with self.assertRaises(RuntimeError):
            self.read("Modules pid_23 d3d10warp.dll", "Window pid_23 15 80",
                      "t pid_23_eng_0_engtype_3d 7")


class GrowingStreams(unittest.TestCase):
    def test_repeated_edits_keep_the_same_generation_until_the_next_write(self):
        rows = [("queued", "1", "source=0 words=2048")]
        for i in range(1, 49, 2):
            rows.append(("queued", str(i+1), f"source={i} words=2048 first=0 patch=23+3"))
            rows.append(("queued", str(i+2), f"source={i+1} words=2048 first=0 copy=1001+3 donor={i+1}+23"))
        rows.append(("read", "49", "words=2048"))
        verify_stream_overwrites(rows)
        for bad in [rows[:-1], rows + rows[-1:], rows[:5] + rows[-1:] + rows[6:],
                    rows[:-1] + [("read", "48", "words=2048")],
                    rows[:2] + [("queued", "3", "source=2 words=2048 first=0 copy=1001+3 donor=1+23")] + rows[3:],
                    rows[:2] + [("queued", "1", rows[2][2])] + rows[3:]]:
            with self.assertRaises(RuntimeError):
                verify_stream_overwrites(bad)

    def test_exact_sizes_and_generations(self):
        rows = []
        for i, size in enumerate([2048,4096,8192,16384,24576,32768,49152,65536], 1):
            rows.append(("queued", str(i), f"source=0 words={size}"))
            rows.append(("read", str(i), f"words={size}"))
        verify_stream_growth(rows)
        for bad in [rows[:-1], rows + rows[-1:], rows[2:] + rows[:2],
                    rows[:3] + rows[1:2] + rows[4:], rows[:2] + rows[:2] + rows[4:]]:
            with self.assertRaises(RuntimeError):
                verify_stream_growth(bad)


class TrialIdentity(unittest.TestCase):
    def test_arena_counters_keep_fragmentation_separate_from_admission_and_capacity(self):
        row = ("VirGL arena pid=20 reservations=32 hits=15 growths=8 reclaims=1"
               " revoked_bytes=2048 denied=7 exhausted=2 fragmented=1"
               " peak_bytes=8192 peak_padding=8 live_slots=2 live_bytes=4096!\r\n")
        a = profile_metrics(row, 20)["arena"]
        self.assertEqual((a["admission_denied"], a["growths"], a["peak_padding"]), (4, 8, 8))
        self.assertEqual(profile_metrics(row, 2), {})
        for bad in [row * 2, row.replace("!", ""), row.replace("growths=8", "growths=17"),
                    row.replace("denied=7", "denied=2"), row.replace("peak_padding=8", "peak_padding=8193"),
                    row.replace("live_slots=2", "live_slots=0"), row.replace("live_bytes=4096", "live_bytes=8193")]:
            with self.assertRaises(RuntimeError):
                profile_metrics(bad, 20)

    def test_device_timings_require_complete_and_consistent_counters(self):
        timing = "VirGL timing pid=20 StreamTrace count=4 ticks=4000 peak=1500 hz=1000000 gpu_bytes=1024\r\n"
        result = profile_metrics(timing, 20)
        self.assertEqual(result["timing"]["StreamTrace"]["mean_us"], 1000)
        self.assertEqual(result["queue_tsc_hz"], 1000000)
        self.assertEqual(result["timing"]["StreamTrace"]["ticks"], 4000)
        self.assertEqual(result["timing"]["StreamTrace"]["peak_ticks"], 1500)
        self.assertEqual(profile_metrics(timing, 2), {})
        for bad in [timing * 2, timing.replace("count=4", "count=0"),
                    timing.replace("peak=1500", "peak=5000"), timing.replace("hz=1000000", "hz=0"),
                    timing.replace("peak=1500", "peak=999"), timing.split("gpu_bytes")[0],
                    timing + timing.replace("StreamTrace", "StreamCall").replace("hz=1000000", "hz=2000000"),
                    timing + timing.replace("StreamTrace", "StreamCall").replace("gpu_bytes=1024", "gpu_bytes=128")]:
            with self.assertRaises(RuntimeError):
                profile_metrics(bad, 20)

    def test_diagnostics_separate_intervals_whole_device_costs_and_peaks(self):
        def trial(n):
            workers = {20: dict(interval_reads=2), 21: dict(interval_reads=8)}
            return dict(
                host=dict(sampled_3d={"A": dict(mean_percent=10), "B": dict(mean_percent=15)}),
                profile=dict(timing={"StreamTrace": dict(total_ms=6*n)}),
                guest=dict(direct_frames=6, workers=workers, worker_interval_reads=10,
                           worker_max_empty_intervals=n,
                           steady_state=dict(displayed=5, batches=5*n, reused=10, desktop_overlaps=1,
                                             waits=0, desktop_waits=0, uploads=0, dispatches=4*n, grouped=2),
                           peaks=dict(chains=2, peak_sealed=1, peak_stream_bytes=1024*n,
                                      auxiliary_bytes=512, minimum_free_pages=101-n)))
        rows = [trial(1), trial(2)]
        report = diagnostics(rows)
        medians = report["steady_medians"]
        self.assertEqual(medians["batches_per_frame"], 1.5)
        self.assertEqual(medians["highest_engine_mean_percent"], 15)
        self.assertEqual(medians["smallest_worker_share_percent"], 20)
        self.assertEqual(medians["grouped_percent"], 37.5)
        self.assertEqual(report["worst"]["peak_stream_bytes"], 2048)
        self.assertEqual(report["worst"]["minimum_free_pages"], 99)
        self.assertEqual(report["worst"]["empty_display_intervals"], 2)
        self.assertEqual(report["device_median_ms_per_display"]["StreamTrace"], 1.5)
        # A change in the queue calibration changes the conversion,
        # even when the underlying elapsed ticks are identical.
        for r, hz in zip(rows, [2000000, 1000000]):
            r["profile"] = profile_metrics(
                f"VirGL timing pid=20 StreamTrace count=4 ticks=12000 peak=4000 hz={hz} gpu_bytes=1024\r\n", 20)
        report = diagnostics(rows)
        self.assertEqual(report["queue_tsc_hz"], dict(minimum=1000000, maximum=2000000))
        self.assertEqual(report["device_median_ticks_per_display"]["StreamTrace"], 2000)
        self.assertEqual(report["device_median_ms_per_display"]["StreamTrace"], 1.5)
        rows[1]["profile"].clear()
        self.assertNotIn("queue_tsc_hz", diagnostics(rows))
        self.assertEqual(diagnostics(rows)["device_median_ticks_per_display"], {})
        self.assertEqual(diagnostics(rows)["device_median_ms_per_display"], {})
        rows[1]["guest"]["direct_frames"] -= 1
        with self.assertRaises(RuntimeError):
            diagnostics(rows)

    def test_only_the_kernel_may_change_during_comparison(self):
        def row(kernel, runtime="u", probe="p", driver="d", frames=600):
            return dict(identity=dict(sha256=dict(kernel=kernel, x86=runtime), windows="w", probe=probe),
                        host=dict(driver=driver), arch="x86", concurrent=True, frames=frames, memory_mib=512)
        first = row("A")
        validate_comparison(first, row("B"))
        for bad in [first, row("B", runtime="x"), row("B", probe="x"),
                    row("B", driver="x"), row("B", frames=1200)]:
            with self.assertRaises(RuntimeError):
                validate_comparison(first, bad)

    def test_paired_changes_keep_order_and_expose_individual_slowdowns(self):
        def row(kernel, i, fps, cpu):
            t = dict(p50=20, p95=30, p100=50)
            g = dict(guest_fps=fps, frame_us=t, swap_us=t, draw_us=t, gap_us=t,
                     worker_reads_per_second=fps * 2, steady_state=dict(retries=0))
            return dict(identity=dict(sha256=dict(kernel=kernel, x86="u"), windows="w", probe="p"),
                        host=dict(driver="d", process=dict(mean_cpu_cores=1, mean_host_cpu_percent=cpu)),
                        guest=g, arch="x86", concurrent=True, frames=600, memory_mib=512,
                        trace=f"{kernel}-{i}")
        ref = [row("A", i, fps, 20) for i, fps in enumerate([20, 40, 30])]
        new = [row("B", i, fps, 20+i) for i, fps in enumerate([21, 33, 32])]
        report = paired_changes(ref, new)
        self.assertEqual(report["median_delta"]["fps"], 1)
        self.assertEqual(report["median_delta"]["worker_reads_per_second"], 2)
        trials = report["trials"]
        self.assertEqual([r["reference_first"] for r in trials], [True, False, True])
        self.assertEqual([r["delta"]["fps"] for r in trials], [1, -7, 2])
        self.assertEqual(trials[1]["delta"]["host_cpu_percent"], 1)
        self.assertNotIn("queue_tsc_hz", trials[1])
        ref[1]["profile"] = dict(queue_tsc_hz=2000000)
        new[1]["profile"] = dict(queue_tsc_hz=1000000)
        self.assertEqual(paired_changes(ref, new)["trials"][1]["queue_tsc_hz"],
                         dict(reference=2000000, candidate=1000000))
        self.assertEqual((trials[1]["reference"], trials[1]["candidate"]), ("A-1", "B-1"))
        del new[1]["host"]["process"]["mean_host_cpu_percent"]
        report = paired_changes(ref, new)
        self.assertNotIn("host_cpu_percent", report["median_delta"])
        self.assertNotIn("host_cpu_percent", report["trials"][1]["delta"])
        self.assertIn("host_cpu_percent", report["trials"][0]["delta"])
        for a,b in [([], []), (ref, new[:2]), (ref, ref), (ref, [*new[:2], row("C", 2, 39, 20)])]:
            with self.assertRaises(RuntimeError):
                paired_changes(a,b)

    def test_require_the_measured_build_and_one_matching_architecture(self):
        image = {"kernel": "a" * 64, "x86": "b" * 64}
        log = b"compute Windows x86 " + b"c" * 64 + b"\r\nDevLink kernel " + b"a" * 16 + b"\r\n"
        self.assertEqual(identify(log, "x86", image, image)["probe"], "c" * 64)
        for live, previous in [(log * 2, image), (log.replace(b"x86", b"x64"), image),
                               (log.replace(b"aa", b"dd"), None), (log, dict(image, x86="f" * 64))]:
            with self.assertRaises(RuntimeError):
                identify(live, "x86", previous, image)


class RectangleStream(unittest.TestCase):
    trace = (
        "VirGL stream queued pid=15 id=2 source=0 words=512\n"
        "VirGL stream image pid=15 id=2 first=257 size=4x2 target=0 texture=9 "
        "queue=deferred reads=0 at=0,0 pitch=4 bgra=0\n"
        "VirGL stream image pid=15 id=2 first=13 size=4x1 target=9 texture=9 "
        "queue=idle reads=0 at=0,1 pitch=4 bgra=0\n"
    )

    def test_successive_donors_preserve_the_texture_and_order(self):
        tail = (
            "VirGL stream queued pid=15 id=3 source=2 words=512\n"
            "VirGL stream image pid=15 id=3 first=30 size=2x1 target=9 texture=9 "
            "queue=idle reads=0 at=0,1 pitch=2 bgra=1\n"
            "VirGL stream queued pid=15 id=4 source=0 words=512\n"
            "VirGL stream image pid=15 id=4 first=23 size=1x1 target=9 texture=9 "
            "queue=deferred reads=0 at=3,1 pitch=1 bgra=0\n"
        )
        with contextlib.redirect_stdout(io.StringIO()):
            verify_rectangle_stream(self.trace + tail, 15, True, generations=True)
        for old, new in [("id=3", "id=2"), ("source=2", "source=0"),
                         ("source=0", "source=3"), ("texture=9", "texture=8"),
                         ("pitch=2", "pitch=4"), ("bgra=1", "bgra=0"), ("at=3,1", "at=1,1"),
                         ("first=23", "first=22"), ("queue=idle", "queue=drained"),
                         ("words=512", "words=512\nVirGL stream read pid=15 id=3 words=512")]:
            with self.subTest(old=old), self.assertRaises(RuntimeError):
                verify_rectangle_stream(self.trace + tail.replace(old, new), 15, True, generations=True)
        rows = tail.splitlines(keepends=True)
        with self.assertRaises(RuntimeError):
            verify_rectangle_stream(self.trace + rows[1] + rows[0] + "".join(rows[2:]),
                                    15, True, generations=True)

    def test_exact_generation_and_vga_control(self):
        with contextlib.redirect_stdout(io.StringIO()):
            verify_rectangle_stream(self.trace, 15, True)
            verify_rectangle_stream("", 15, False)
        with self.assertRaises(RuntimeError):
            verify_rectangle_stream(self.trace, 15, False)

    def test_intermediate_read_and_stale_or_blocking_update_fail(self):
        for old, new in [
                ("target=9", "target=8"), ("first=13", "first=14"),
                ("reads=0", "reads=1"), ("queue=idle", "queue=drained"),
                ("id=2 first=13", "id=3 first=13"), ("at=0,1", "at=1,0"),
                ("pid=15", "pid=16"), ("words=512", "words=512\nVirGL stream read pid=15 id=2 words=512")]:
            with self.subTest(old=old), self.assertRaises(RuntimeError):
                verify_rectangle_stream(self.trace.replace(old, new), 15, True)


if __name__ == "__main__":
    unittest.main()
