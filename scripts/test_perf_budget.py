"""Tests for the performance budget's comparison logic (they need no kwnt binary and run in the `site` job's unittest step).

- over its limit fails, at its limit passes, under passes;
- a missing browser is skipped and never fails the run;
- a measure with no limit in perf_budget.json is reported, not failed;
- limits are the baseline x 1.5 (memory x 1.3), rounded up;
- the shipped perf_budget.json names only known measures, and every limit is above its baseline;
- the CI step exists in the fresh-machine job, has no continue-on-error, and only "blocking" measures exit 1;
- --judge re-judges a saved results file without a kwnt (how a doctored file proves a FAIL turns the step red);
- the release profile (perf-release job) is judged against perf_budget.json's own "release" limits, never unjudged;
  its limits are the median of 3 CI runs + 15%, rounded up; the job runs on PRs that touch the release build only;
- perf-debug-heap-budget (Nov 30): the debug build blocks on heap (the *_anon_mb rows) and only WARNs on total RSS
  (its file pages are code size); release total RSS still blocks; a run without a memory split never crashes.
- release-ci-flakes (0.10.5): release times block on their ratio to a runner yardstick taken on the same runner, so a
  slow runner passes and a slower kwnt fails; a release run without yardstick samples (or a ratio without a limit)
  FAILS instead of skipping; --set-release-limits --measures rewrites only the named measures (memory kept).
- ln5 timing-rows-confirm (Dec 9): the debug run (fresh-machine) confirms a cold start or first reply miss with 9 more
  runs, so #1892's burst passes and a kwnt slower in every sample still fails; memory never confirms, no miss costs
  no run, and the release profile's raw seconds still only WARN.
"""
import json
import os
import re
import sys
import unittest
from unittest import mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import perf_budget as pb  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
LIMITS = {"cold_start_s": 2.0, "first_reply_s": 1.0, "idle_rss_mb": 150, "after_reply_rss_mb": 160, "browser_launch_s": 6.0}


def status(rows, key):
    return next(r["status"] for r in rows if r["id"] == key)


class Judge(unittest.TestCase):
    def test_under_the_limit_passes(self):
        rows = pb.judge({"cold_start_s": 1.2}, LIMITS)
        self.assertEqual(status(rows, "cold_start_s"), "PASS")
        self.assertEqual(pb.exit_code(rows), 0)

    def test_at_the_limit_passes(self):
        rows = pb.judge({"cold_start_s": 2.0, "idle_rss_mb": 150}, LIMITS)
        self.assertEqual(status(rows, "cold_start_s"), "PASS")
        self.assertEqual(status(rows, "idle_rss_mb"), "PASS")
        self.assertEqual(pb.exit_code(rows), 0)

    def test_over_the_limit_fails_and_exits_1(self):
        rows = pb.judge({"cold_start_s": 2.01, "first_reply_s": 0.2}, LIMITS)
        self.assertEqual(status(rows, "cold_start_s"), "FAIL")
        self.assertEqual(status(rows, "first_reply_s"), "PASS")
        self.assertEqual(pb.exit_code(rows), 1)

    def test_one_failing_measure_fails_the_run_even_when_the_rest_pass(self):
        medians = {k: v / 2 for k, v in LIMITS.items()}
        medians["after_reply_rss_mb"] = 161
        self.assertEqual(pb.exit_code(pb.judge(medians, LIMITS)), 1)

    def test_a_missing_browser_is_skipped_not_failed(self):
        medians = {k: v / 2 for k, v in LIMITS.items() if k != "browser_launch_s"}
        rows = pb.judge(medians, LIMITS)
        self.assertEqual(status(rows, "browser_launch_s"), "SKIP")
        self.assertEqual(pb.exit_code(rows), 0)

    def test_a_measure_without_a_limit_is_reported_not_failed(self):
        rows = pb.judge({"cold_start_s": 99.0}, {})
        self.assertEqual(status(rows, "cold_start_s"), "NO LIMIT")
        self.assertEqual(pb.exit_code(rows), 0)

    def test_the_table_has_one_line_per_measure_and_the_result(self):
        text = pb.table(pb.judge({"cold_start_s": 3.0}, LIMITS))
        self.assertEqual(len(text.splitlines()), 1 + len(pb.MEASURES))
        self.assertIn("FAIL", text)
        self.assertIn("SKIP", text)


class Numbers(unittest.TestCase):
    def test_median_ignores_missing_values(self):
        self.assertEqual(pb.median([3, None, 1, 2]), 2)
        self.assertIsNone(pb.median([None]))
        self.assertIsNone(pb.median([]))

    def test_round_up_never_rounds_down(self):
        self.assertEqual(pb.round_up(0.31, 1), 0.4)
        self.assertEqual(pb.round_up(0.3, 1), 0.3)
        self.assertEqual(pb.round_up(100.2, 0), 101)
        self.assertEqual(pb.round_up(0.1 * 3, 1), 0.3)  # 0.30000000000000004 must not become 0.4

    def test_limits_are_the_baseline_times_1_5_and_memory_times_1_3_rounded_up(self):
        limits = pb.compute_limits({"cold_start_s": 1.1, "first_reply_s": 0.2, "idle_rss_mb": 90.0, "browser_launch_s": 2.5})
        self.assertEqual(limits["cold_start_s"], 1.7)  # 1.65
        self.assertEqual(limits["first_reply_s"], 0.3)
        self.assertEqual(limits["idle_rss_mb"], 117)  # 90 x 1.3 = 117, not 118
        self.assertEqual(limits["browser_launch_s"], 3.8)  # 3.75


DOWN = {"error": "The bot browser could not start kwant's Chrome on this computer: Chrome started but did not open its debugging port in time.", "is_running": False}


class MemorySplit(unittest.TestCase):
    STATUS = "Name:\tkwnt\nVmRSS:\t   91124 kB\nRssAnon:\t   28324 kB\nRssFile:\t   62800 kB\nRssShmem:\t       0 kB\n"

    def test_heap_and_mapped_files_are_read_apart(self):
        self.assertEqual(pb.rss_split(self.STATUS), {"anon_mb": 27.7, "file_mb": 61.3})

    def test_a_kernel_without_the_fields_gives_none_not_an_error(self):
        self.assertEqual(pb.rss_split("Name:\tkwnt\nVmRSS:\t 1 kB\n"), {"anon_mb": None, "file_mb": None})

    def test_a_process_that_is_gone_gives_none(self):
        self.assertIsNone(pb.rss_split_of(2 ** 22 + 12345))

    def test_this_process_has_both(self):
        split = pb.rss_split_of(os.getpid())
        self.assertGreater(split["anon_mb"], 0)
        self.assertGreater(split["file_mb"], 0)


class ChromeThatWillNotStart(unittest.TestCase):
    """A runner where Chrome cannot start is SKIP with the reason, never FAIL; a Chrome that starts is still held to its limit."""

    def test_the_browser_row_is_skip_with_the_reason_and_the_run_passes(self):
        medians = {k: v / 2 for k, v in LIMITS.items() if k != "browser_launch_s"}
        rows = pb.judge(medians, LIMITS, {"browser_launch_s": "Chrome did not start"})
        row = next(r for r in rows if r["id"] == "browser_launch_s")
        self.assertEqual(row["status"], "SKIP")
        self.assertEqual(row["reason"], "Chrome did not start")
        self.assertEqual(pb.exit_code(rows), 0)

    def test_the_reason_is_in_the_printed_table_and_the_job_summary(self):
        rows = pb.judge({}, LIMITS, {"browser_launch_s": "Chrome did not start"})
        self.assertIn("Chrome did not start", pb.table(rows))
        self.assertIn("Chrome did not start", pb.summary_markdown(rows))
        self.assertIn("| SKIP |", pb.summary_markdown(rows))

    def test_a_slow_browser_that_did_start_still_fails(self):
        medians = {k: v / 2 for k, v in LIMITS.items()}
        medians["browser_launch_s"] = LIMITS["browser_launch_s"] + 0.1
        rows = pb.judge(medians, LIMITS, {"browser_launch_s": "ignored: it was measured"})
        self.assertEqual(status(rows, "browser_launch_s"), "FAIL")
        self.assertIsNone(next(r for r in rows if r["id"] == "browser_launch_s")["reason"])
        self.assertEqual(pb.exit_code(rows), 1)

    def test_a_503_from_kwnt_about_chrome_that_lasts_past_the_wait_is_chrome_did_not_start(self):
        with mock.patch.object(pb, "request", return_value=(503, DOWN)) as req, mock.patch.object(pb.time, "sleep"):
            with self.assertRaises(pb.ChromeDidNotStart) as ctx:
                pb.open_browser_page(1234, "kid", 0)
        self.assertIn("debugging port", str(ctx.exception))
        self.assertEqual(req.call_count, 1)  # the wait was already over after the first answer

    def test_it_asks_again_inside_the_wait_and_times_the_whole_launch(self):
        answers = [(503, DOWN), (200, {"status": "navigated"})]
        with mock.patch.object(pb, "request", side_effect=answers), mock.patch.object(pb.time, "sleep"):
            seconds = pb.open_browser_page(1234, "kid", 60)
        self.assertGreaterEqual(seconds, 0)

    def test_any_other_failure_is_a_real_failure_not_a_skip(self):
        for answer in [(500, {"error": "boom"}), (503, {"error": "Sandbox browser is unavailable"}), (200, {"status": "failed"}), (404, "nope")]:
            with mock.patch.object(pb, "request", return_value=answer):
                with self.assertRaises(RuntimeError, msg=str(answer)):
                    pb.open_browser_page(1234, "kid", 60)


class ShippedFiles(unittest.TestCase):
    def test_perf_budget_json_names_known_measures_and_sits_above_its_baseline(self):
        data = json.loads((ROOT / "scripts" / "perf_budget.json").read_text())
        for key, limit in data["limits"].items():
            self.assertIn(key, pb.MEASURES)
            if key in data.get("baseline", {}):
                self.assertGreaterEqual(limit, data["baseline"][key], key)

    def test_the_ci_step_is_in_the_fresh_machine_job(self):
        ci = (ROOT / ".github" / "workflows" / "ci.yml").read_text()
        job = re.search(r"\n  fresh-machine:\n(.*?)\n  \w[\w-]*:\n", ci, re.S)
        self.assertTrue(job, "no fresh-machine job in ci.yml")
        self.assertIn("name: Performance budget", job.group(1))
        self.assertIn("scripts/perf_budget.py", job.group(1))
        self.assertNotIn("Performance budget", (ROOT / "scripts" / "release_required_checks.txt").read_text())

    def test_the_step_blocks_now_there_is_no_continue_on_error(self):
        # Nov 26 (#1265): with continue-on-error idle memory went 109 -> 166 MB and nobody saw it. The step must fail the job.
        ci = (ROOT / ".github" / "workflows" / "ci.yml").read_text()
        step = re.search(r"\n      - name: Performance budget\n(.*?)(?=\n      - name:|\Z)", ci, re.S)
        self.assertTrue(step, "no Performance budget step in ci.yml")
        self.assertNotIn("continue-on-error", step.group(1))

    def test_heap_cold_start_and_first_reply_block_and_total_rss_and_the_browser_only_warn(self):
        data = json.loads((ROOT / "scripts" / "perf_budget.json").read_text())
        self.assertEqual(pb.blocking_of(data), {"cold_start_s", "first_reply_s", "idle_anon_mb", "after_reply_anon_mb", "after_search_anon_mb"})
        # the heap limits are a few MB over main's highest median (Dec 16: 39.1 MB on main 89a4f357, +3, rounded up; after search 50.0 MB on Nov 29-30), not a code-size counter
        self.assertLessEqual(data["limits"]["idle_anon_mb"], 43)
        self.assertLessEqual(data["limits"]["after_reply_anon_mb"], 43)
        self.assertLessEqual(data["limits"]["after_search_anon_mb"], 56)
        # Don't raise the total limits as a fix: they stay measured and printed, at the Nov 26 values
        # A2: a synced Find a tool copy may cost about 20 MB over idle, not the ~150 MB it did
        self.assertLessEqual(data["limits"]["after_search_rss_mb"], data["limits"]["idle_rss_mb"] + 20)
        self.assertLessEqual(data["limits"]["idle_rss_mb"], 132)
        self.assertLessEqual(data["limits"]["after_reply_rss_mb"], 132)

    def test_debug_cold_start_fits_the_slowest_runner_class_and_still_blocks(self):
        # fresh-machine-cold-headroom (Dec 12): the slowest CPU class (AMD EPYC 7763) had medians up to 1.04 s with no code
        # change, so the limit is 1.04 x 1.15 rounded = 1.2 s. It stays blocking, and isn't raised further as a fix.
        data = json.loads((ROOT / "scripts" / "perf_budget.json").read_text())
        self.assertIn("cold_start_s", pb.blocking_of(data))
        self.assertEqual(data["limits"]["cold_start_s"], 1.2)
        rows = pb.judge({"cold_start_s": 1.04}, data["limits"], blocking=pb.blocking_of(data))
        self.assertEqual(status(rows, "cold_start_s"), "PASS")
        rows = pb.judge({"cold_start_s": 1.21}, data["limits"], blocking=pb.blocking_of(data))
        self.assertEqual(status(rows, "cold_start_s"), "FAIL")


class Blocking(unittest.TestCase):
    """Only a FAIL in a blocking measure exits 1; over the limit elsewhere is WARN."""

    def test_over_the_limit_in_a_measure_that_does_not_block_warns_and_exits_0(self):
        medians = {k: v / 2 for k, v in LIMITS.items()}
        medians["browser_launch_s"] = LIMITS["browser_launch_s"] + 1
        rows = pb.judge(medians, LIMITS, blocking={"cold_start_s", "idle_rss_mb"})
        self.assertEqual(status(rows, "browser_launch_s"), "WARN")
        self.assertEqual(pb.exit_code(rows), 0)
        self.assertIn("WARN", pb.table(rows))
        self.assertIn("| WARN |", pb.summary_markdown(rows))

    def test_over_the_limit_in_a_blocking_measure_fails_and_exits_1(self):
        medians = {k: v / 2 for k, v in LIMITS.items()}
        medians["idle_rss_mb"] = LIMITS["idle_rss_mb"] + 0.01
        rows = pb.judge(medians, LIMITS, blocking={"idle_rss_mb"})
        self.assertEqual(status(rows, "idle_rss_mb"), "FAIL")
        self.assertTrue(next(r for r in rows if r["id"] == "idle_rss_mb")["blocking"])
        self.assertEqual(pb.exit_code(rows), 1)

    def test_a_limits_file_without_the_list_blocks_on_everything(self):
        self.assertEqual(pb.blocking_of({"limits": {}}), set(pb.MEASURES))
        self.assertEqual(pb.blocking_of({"blocking": ["idle_rss_mb", "nonsense"]}), {"idle_rss_mb"})
        self.assertEqual(pb.blocking_of({"blocking": []}), set())


class JudgeASavedFile(unittest.TestCase):
    """--judge: the proof that a value over the limit turns the step red, without building or running kwnt."""

    def run_main(self, results, limits_data):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            res, lim = Path(d) / "perf-results.json", Path(d) / "limits.json"
            res.write_text(json.dumps(results))
            lim.write_text(json.dumps(limits_data))
            with mock.patch.object(sys, "argv", ["perf_budget.py", "--judge", str(res), "--limits", str(lim)]), \
                    mock.patch("builtins.print"):
                return pb.main()

    def samples(self, idle):
        return {"samples": {"cold_start_s": [0.5] * 5, "first_reply_s": [0.05] * 5, "idle_rss_mb": idle,
                            "after_reply_rss_mb": [128.0, 128.1, 127.9], "after_search_rss_mb": [140.0, 141.0, 139.0],
                            "browser_launch_s": [9.3] * 5}}

    def test_the_shipped_limits_pass_the_pr_numbers_and_fail_a_doctored_heap(self):
        shipped = json.loads((ROOT / "scripts" / "perf_budget.json").read_text())
        self.assertEqual(self.run_main(self.samples([129.2, 127.9, 127.4]), shipped), 0)  # browser 9.3 s only WARNs
        # debug total RSS over its limit only WARNs (code size); a heap over its limit fails
        self.assertEqual(self.run_main(self.samples([166.3, 166.2, 166.4]), shipped), 0)
        doctored = self.samples([129.2, 127.9, 127.4])
        doctored["samples"]["idle_anon_mb"] = [60.0, 61.0, 59.0]
        self.assertEqual(self.run_main(doctored, shipped), 1)

    def test_a_skipped_browser_in_the_saved_file_stays_skipped(self):
        results = self.samples([100.0] * 3)
        results["samples"]["browser_launch_s"] = [None] * 5
        results["browser_skip"] = "Chrome did not start"
        self.assertEqual(self.run_main(results, {"limits": LIMITS}), 0)


class DebugJudgedOnHeap(unittest.TestCase):
    """perf-debug-heap-budget (Nov 30): the debug build's total RSS grows with its code size (file pages of the debug
    binary), so it only WARNs; the heap (RssAnon) blocks. The release build still blocks on total RSS."""

    def shipped(self):
        return json.loads((ROOT / "scripts" / "perf_budget.json").read_text())

    def debug_rows(self, medians):
        data = self.shipped()
        return pb.judge(medians, data["limits"], blocking=pb.blocking_of(data))

    def under(self, **over):
        """Medians under every shipped debug limit, with `over` replacing some."""
        medians = {k: v - 1 for k, v in self.shipped()["limits"].items()}
        medians["browser_launch_s"] = None
        medians.update(over)
        return medians

    def test_debug_total_rss_over_its_limit_with_the_heap_under_warns_and_exits_0(self):
        # main e11f93cb (run 46372256635): after reply 132.24 MB > 132, heap 35.7 MB
        rows = self.debug_rows(self.under(idle_rss_mb=132.39, after_reply_rss_mb=132.24, after_search_rss_mb=151.0,
                                          idle_anon_mb=35.4, after_reply_anon_mb=35.7, after_search_anon_mb=49.4))
        for key in ("idle_rss_mb", "after_reply_rss_mb", "after_search_rss_mb"):
            self.assertEqual(status(rows, key), "WARN", key)
        for key in ("idle_anon_mb", "after_reply_anon_mb", "after_search_anon_mb"):
            self.assertEqual(status(rows, key), "PASS", key)
        self.assertEqual(pb.exit_code(rows), 0)
        self.assertIn("| WARN |", pb.summary_markdown(rows))

    def test_a_heap_over_its_limit_fails_and_exits_1(self):
        limits = self.shipped()["limits"]
        for key in ("idle_anon_mb", "after_reply_anon_mb", "after_search_anon_mb"):
            rows = self.debug_rows(self.under(**{key: limits[key] + 0.1}))
            self.assertEqual(status(rows, key), "FAIL", key)
            self.assertEqual(pb.exit_code(rows), 1, key)
            # at the limit passes
            self.assertEqual(pb.exit_code(self.debug_rows(self.under(**{key: limits[key]}))), 0, key)

    def test_release_total_rss_over_its_limit_still_fails_and_exits_1(self):
        release = pb.section_of(self.shipped(), "release")
        self.assertEqual(pb.blocking_of(release), pb.DEFAULT_RELEASE_BLOCKING)  # unchanged: total RSS blocks
        self.assertEqual(release["limits"]["idle_rss_mb"], 93.0)
        self.assertEqual(release["limits"]["after_reply_rss_mb"], 93.0)
        self.assertEqual(release["limits"]["after_search_rss_mb"], 108.0)
        for key in ("idle_rss_mb", "after_reply_rss_mb", "after_search_rss_mb"):
            medians = {k: v - 1 for k, v in release["limits"].items()}
            medians[key] = release["limits"][key] + 0.5
            rows = pb.judge(medians, release["limits"], blocking=pb.blocking_of(release))
            self.assertEqual(status(rows, key), "FAIL", key)
            self.assertEqual(pb.exit_code(rows), 1, key)
        # the heap rows have no release limit: printed, never blocking
        for key in ("idle_anon_mb", "after_reply_anon_mb", "after_search_anon_mb"):
            self.assertNotIn(key, pb.blocking_of(release))

    def test_a_run_with_no_split_never_crashes(self):
        self.assertIsNone(pb.anon_of(None))
        self.assertIsNone(pb.anon_of({"anon_mb": None, "file_mb": None}))
        self.assertEqual(pb.anon_of({"anon_mb": 35.5, "file_mb": 95.0}), 35.5)
        # a saved file whose memory_split readings are None (process gone, or no RssAnon): SKIP rows, no crash
        results = {"samples": {"cold_start_s": [0.5] * 5, "first_reply_s": [0.05] * 5, "idle_rss_mb": [120.0] * 3},
                   "memory_split": {"idle": [None, None, None], "after_reply": [{"anon_mb": None, "file_mb": None}] * 3,
                                    "after_search": None}}
        rows = self.debug_rows(pb.medians_of_results(results))
        for key in ("idle_anon_mb", "after_reply_anon_mb", "after_search_anon_mb"):
            self.assertEqual(status(rows, key), "SKIP", key)
        self.assertEqual(pb.exit_code(rows), 0)
        pb.table(rows), pb.summary_markdown(rows)
        # and a file with no memory_split at all
        self.assertIsNone(pb.medians_of_results({"samples": {}})["idle_anon_mb"])

    def test_heap_samples_are_taken_from_the_split_of_an_older_results_file(self):
        results = {"samples": {"idle_rss_mb": [131.3, 131.9, 132.4]},
                   "memory_split": {"idle": [{"anon_mb": 34.6, "file_mb": 96.7}, {"anon_mb": 35.4, "file_mb": 96.5},
                                             {"anon_mb": 36.0, "file_mb": 96.4}]}}
        self.assertEqual(pb.medians_of_results(results)["idle_anon_mb"], 35.4)
        # samples already in the file win over the split
        results["samples"]["idle_anon_mb"] = [30.0, 30.0, 30.0]
        self.assertEqual(pb.medians_of_results(results)["idle_anon_mb"], 30.0)

    def test_the_red_main_run_e11f93cb_passes_the_new_gate_through_judge(self):
        # run 46372256635's perf-results.json (memory part): red on Nov 30 with after reply 132.24 MB > 132
        def split(*anon):
            return [{"anon_mb": a, "file_mb": 96.5} for a in anon]
        saved = {"profile": "debug",
                 "samples": {"cold_start_s": [0.5] * 5, "first_reply_s": [0.05] * 5,
                             "idle_rss_mb": [131.26171875, 131.96484375, 132.390625, None, None],
                             "after_reply_rss_mb": [131.421875, 132.23828125, 132.5703125, None, None],
                             "after_search_rss_mb": [146.5390625, 147.16015625, 147.078125, None, None]},
                 "memory_split": {"idle": split(34.6, 35.4, 36.0), "after_reply": split(34.8, 35.7, 36.2),
                                  "after_search": split(48.7, 49.4, 49.4)}}
        rows = self.debug_rows(pb.medians_of_results(saved))
        self.assertEqual(status(rows, "after_reply_rss_mb"), "WARN")
        self.assertEqual(status(rows, "idle_anon_mb"), "PASS")
        self.assertEqual(JudgeASavedFile.run_main(self, saved, self.shipped()), 0)


RELEASE_LIMITS = {"cold_start_s": 0.4, "first_reply_s": 0.06, "idle_rss_mb": 80.0, "after_reply_rss_mb": 80.0,
                  "after_search_rss_mb": 100.0, "browser_launch_s": 2.4}


def release_file(limits=RELEASE_LIMITS, blocking=None):
    """A limits file with the debug limits at the top and a "release" object, as perf_budget.json has."""
    return {"limits": LIMITS, "blocking": ["idle_rss_mb"],
            "release": {"limits": dict(limits), "blocking": sorted(blocking or pb.DEFAULT_RELEASE_BLOCKING)}}


def release_results(idle, profile="release"):
    return {"profile": profile, "when": "2026-11-26T18:00:00+00:00",
            "samples": {"cold_start_s": [0.3] * 5, "first_reply_s": [0.05] * 5, "idle_rss_mb": idle,
                        "after_reply_rss_mb": [70.0, 71.0, 69.0], "after_search_rss_mb": [90.0, 91.0, 89.0],
                        "browser_launch_s": [9.3] * 5}}


class ReleaseProfile(unittest.TestCase):
    """perf-release-budget: the release build has its own limits; a release run is never judged by the debug ones."""

    def run_main(self, argv, limits_data, files=None):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            lim = Path(d) / "limits.json"
            lim.write_text(json.dumps(limits_data))
            paths = []
            for i, data in enumerate(files or []):
                f = Path(d) / f"perf-results-{i}.json"
                f.write_text(json.dumps(data))
                paths.append(str(f))
            args = [a.format(*paths) for a in argv]
            with mock.patch.object(sys, "argv", ["perf_budget.py", *args, "--limits", str(lim)]), mock.patch("builtins.print"):
                code = pb.main()
            return code, json.loads(lim.read_text())

    def test_debug_is_the_top_level_and_release_its_own_object(self):
        data = release_file()
        self.assertIs(pb.section_of(data, "debug"), data)
        self.assertEqual(pb.section_of(data, "release")["limits"], RELEASE_LIMITS)
        self.assertEqual(pb.blocking_of(pb.section_of(data, "release")), pb.DEFAULT_RELEASE_BLOCKING)

    def test_a_file_without_release_limits_is_an_error_not_a_pass(self):
        for data in ({"limits": LIMITS}, {"limits": LIMITS, "release": {}}, {"limits": LIMITS, "release": {"limits": {}}}):
            with self.assertRaises(ValueError):
                pb.section_of(data, "release")
        with self.assertRaises(ValueError):
            pb.section_of(release_file(), "profiling")
        # a release run (and a release --judge) with such a file stops with exit 2 before it measures anything
        self.assertEqual(self.run_main(["--profile", "release", "--kwnt", "/nonexistent/kwnt"], {"limits": LIMITS})[0], 2)
        self.assertEqual(self.run_main(["--judge", "{0}"], {"limits": LIMITS}, [release_results([60.0] * 3)])[0], 2)

    def test_judge_over_a_release_limit_exits_1_and_at_it_exits_0(self):
        self.assertEqual(self.run_main(["--judge", "{0}"], release_file(), [release_results([79.0, 80.0, 80.5])])[0], 0)
        self.assertEqual(self.run_main(["--judge", "{0}"], release_file(), [release_results([80.0, 81.0, 80.5])])[0], 1)

    def test_a_saved_release_file_is_judged_by_the_release_limits_even_when_it_passes_the_debug_ones(self):
        # idle 100 MB is under the debug 150 but over the release 80: a release file must fail
        self.assertEqual(self.run_main(["--judge", "{0}"], release_file(), [release_results([100.0] * 3)])[0], 1)
        # --profile overrides what the file says; a file without a profile is debug (files from before this PR)
        self.assertEqual(self.run_main(["--judge", "{0}", "--profile", "debug"], release_file(), [release_results([100.0] * 3)])[0], 0)
        old = release_results([100.0] * 3)
        del old["profile"]
        self.assertEqual(self.run_main(["--judge", "{0}"], release_file(), [old])[0], 0)

    def test_the_browser_only_warns_in_release_too(self):
        # browser 9.3 s is over 2.4 in every file above, yet they exit 0: it is not in the release blocking list
        self.assertNotIn("browser_launch_s", pb.DEFAULT_RELEASE_BLOCKING)

    def test_limits_are_the_median_of_the_runs_plus_15_percent_rounded_up(self):
        runs = [{"idle_rss_mb": 60.2, "cold_start_s": 0.31, "first_reply_s": 0.05},
                {"idle_rss_mb": 64.9, "cold_start_s": 0.29, "first_reply_s": 0.04},
                {"idle_rss_mb": 62.0, "cold_start_s": 0.30, "first_reply_s": None}]
        baseline, limits = pb.release_limits(runs)
        self.assertEqual(baseline["idle_rss_mb"], 62.0)
        self.assertEqual(limits["idle_rss_mb"], 72.0)        # 62.0 x 1.15 = 71.3 -> 72
        self.assertEqual(limits["cold_start_s"], 0.35)      # 0.30 x 1.15 = 0.345 -> 0.35
        self.assertEqual(limits["first_reply_s"], 0.06)     # median of 0.05 and 0.04 = 0.045 x 1.15 = 0.05175 -> 0.06
        self.assertNotIn("after_search_rss_mb", limits)      # no run measured it: no limit is made up
        for key, limit in limits.items():
            self.assertGreaterEqual(limit, baseline[key] * pb.RELEASE_HEADROOM - 1e-9, key)

    def test_set_release_limits_writes_only_the_release_object(self):
        data = release_file()
        data["release"]["note"] = "kept"
        files = [release_results([60.0, 61.0, 62.0]), release_results([64.0] * 3), release_results([63.0] * 3)]
        for f in files:
            f["samples"]["yardstick_s"] = [0.15] * 5   # a full rewrite needs the ratios a release run requires
        code, out = self.run_main(["--set-release-limits", "{0}", "{1}", "{2}"], data, files)
        self.assertEqual(code, 0)
        self.assertEqual(out["limits"], LIMITS)              # the debug limits are untouched
        self.assertEqual(out["blocking"], ["idle_rss_mb"])
        self.assertEqual(out["release"]["note"], "kept")
        self.assertEqual(out["release"]["baseline"]["idle_rss_mb"], 63.0)
        self.assertEqual(out["release"]["limits"]["idle_rss_mb"], 73.0)   # 63 x 1.15 = 72.45 -> 73
        self.assertEqual(out["release"]["limits"]["after_reply_rss_mb"], 81.0)  # 70 x 1.15 = 80.5 -> 81
        self.assertEqual(len(out["release"]["baseline_from"]["files"]), 3)
        self.assertEqual(out["release"]["limits"]["cold_start_ratio"], 2.3)   # 0.3 / 0.15 = 2.0 x 1.15
        self.assertEqual(out["release"]["required"], sorted(pb.DEFAULT_RELEASE_REQUIRED))

    def test_set_release_limits_refuses_debug_results(self):
        files = [release_results([60.0] * 3), release_results([60.0] * 3, profile="debug"), release_results([60.0] * 3)]
        code, out = self.run_main(["--set-release-limits", "{0}", "{1}", "{2}"], release_file(), files)
        self.assertEqual(code, 2)
        self.assertEqual(out["release"]["limits"], RELEASE_LIMITS)

    def test_update_baseline_is_debug_only(self):
        with self.assertRaises(SystemExit):
            with mock.patch("sys.stderr"):
                self.run_main(["--profile", "release", "--kwnt", "/x", "--update-baseline"], release_file())


class ReleaseRunPaths(unittest.TestCase):
    """The perf-release job runs on a PR only when it can change the release build's numbers."""

    def test_rust_cargo_and_the_budget_itself_run_it(self):
        for path in ("src/mcp/directory.rs", "Cargo.toml", "Cargo.lock", "build.rs", "scripts/perf_budget.py",
                     "scripts/perf_budget.json", ".github/workflows/ci.yml"):
            self.assertTrue(pb.needs_release_run([path]), path)

    def test_docs_frontend_and_other_workflows_skip_it(self):
        for path in ("docs/mcp-api.md", "frontend/src/App.tsx", "frontend/src/main.rs", "apps/mac/Cargo.toml",
                     ".github/workflows/mac.yml", "scripts/fresh_machine_test.py", "srcx/a.rs", "README.md"):
            self.assertFalse(pb.needs_release_run([path]), path)
        self.assertFalse(pb.needs_release_run([]))
        self.assertFalse(pb.needs_release_run(["", "  "]))

    def test_one_matching_path_among_many_is_enough(self):
        self.assertTrue(pb.needs_release_run(["docs/a.md", "frontend/x.ts", "src/main.rs"]))

    def test_the_cli_reads_paths_on_stdin_and_prints_true_or_false(self):
        import io
        for stdin, want in (("docs/a.md\nsrc/lib.rs\n", "true"), ("docs/a.md\nfrontend/x.ts\n", "false"), ("", "false")):
            with mock.patch.object(sys, "argv", ["perf_budget.py", "--needs-release-run"]), \
                    mock.patch("sys.stdin", io.StringIO(stdin)), mock.patch("builtins.print") as printed:
                self.assertEqual(pb.main(), 0)
            printed.assert_called_once_with(want)


class ShippedReleaseJob(unittest.TestCase):
    def ci_job(self):
        ci = (ROOT / ".github" / "workflows" / "ci.yml").read_text()
        job = re.search(r"\n  perf-release:\n(.*?)(?=\n  \w[\w-]*:\n|\Z)", ci, re.S)
        self.assertTrue(job, "no perf-release job in ci.yml")
        return job.group(1)

    def test_the_job_builds_release_and_judges_it_as_release(self):
        job = self.ci_job()
        self.assertIn("cargo build --release --locked --bin kwnt", job)
        self.assertIn("scripts/perf_budget.py --profile release --kwnt target/release/kwnt", job)
        self.assertIn("--needs-release-run", job)
        self.assertNotIn("continue-on-error", job)  # blocking from the start

    def test_the_release_limits_block_the_five_measures_and_are_no_looser_than_debug(self):
        data = json.loads((ROOT / "scripts" / "perf_budget.json").read_text())
        release = pb.section_of(data, "release")
        self.assertEqual(pb.blocking_of(release), pb.DEFAULT_RELEASE_BLOCKING)
        for key in pb.DEFAULT_RELEASE_BLOCKING:
            self.assertIn(key, release["limits"], key)
            if key in data["limits"]:  # the ratios have no debug limit
                self.assertLessEqual(release["limits"][key], data["limits"][key], key)
        for key, limit in release["limits"].items():
            self.assertIn(key, pb.MEASURES)
            if key in release.get("baseline", {}):
                self.assertGreaterEqual(limit, release["baseline"][key], key)


class FakeMcpRegistry(unittest.TestCase):
    """after_search_rss_mb syncs kwnt's copy from this fake registry: it pages like the real one and searches by name."""

    @classmethod
    def setUpClass(cls):
        cls.reg = pb.FakeRegistry(entries=1200, page=500)

    @classmethod
    def tearDownClass(cls):
        cls.reg.close()

    def get(self, query):
        import urllib.request
        with urllib.request.urlopen(f"{self.reg.url}/v0.1/servers?{query}") as r:
            return json.loads(r.read())

    def test_pages_follow_next_cursor_through_every_entry(self):
        names, cursor, pages = [], None, 0
        while True:
            page = self.get("version=latest&limit=100" + (f"&cursor={cursor}" if cursor else ""))
            names += [s["server"]["name"] for s in page["servers"]]
            pages += 1
            cursor = page["metadata"].get("nextCursor")
            if not cursor:
                break
        self.assertEqual((pages, len(names), len(set(names))), (3, 1200, 1200))

    def test_search_and_updated_since(self):
        hits = self.get("search=stripe&version=latest&limit=30")["servers"]
        self.assertTrue(hits)
        self.assertTrue(all("stripe" in h["server"]["name"] for h in hits))
        self.assertEqual(self.get("version=latest&updated_since=2026-11-26T00:00:00Z")["servers"], [])

    def test_entries_are_one_click_remote_or_npm_and_deterministic(self):
        kinds = {("remotes" in pb.fake_registry_entry(i)["server"], "packages" in pb.fake_registry_entry(i)["server"]) for i in range(6)}
        self.assertEqual(kinds, {(True, False), (False, True)})
        self.assertEqual(pb.fake_registry_entry(42), pb.fake_registry_entry(42))
        self.assertTrue(all("{" not in r["url"] for i in range(30) for r in pb.fake_registry_entry(i)["server"].get("remotes", [])))
        self.assertLess(len(json.dumps({"servers": [pb.fake_registry_entry(i) for i in range(pb.FAKE_REGISTRY_PAGE)]})), 2 * 1024 * 1024,
                        "a page fits kwnt's 2 MB answer limit")


class DirectoryLogLines(unittest.TestCase):
    def test_only_the_directory_lines_without_colours(self):
        log = ("\x1b[2m2026-11-26T15:00:00Z\x1b[0m \x1b[32m INFO\x1b[0m kwnt::mcp::directory: MCP directory synced listed=75000\n"
               "some other line\n"
               " INFO kwnt::mcp::directory: MCP directory memory (before the sync -> after it -> after giving freed memory back)"
               " key_text_mb=5.61 in_use_mb=20.1 -> 60.3 -> 28.4\n")
        lines = pb.directory_lines(log)
        self.assertEqual(len(lines), 2)
        self.assertTrue(lines[0].startswith("2026-11-26T15:00:00Z  INFO"), lines[0])
        self.assertIn("key_text_mb=5.61", lines[1])
        self.assertNotIn("\x1b", "".join(lines))
        self.assertEqual(pb.directory_lines(""), [])


class BarePathHasWhatChromesLauncherNeeds(unittest.TestCase):
    def test_readlink_and_touch_are_on_the_bare_path(self):
        # /usr/bin/google-chrome is a shell script: on the CI runner it died with "readlink: command not found" and
        # "touch: command not found" under the run's bare PATH, and Chrome never opened its debugging port
        for tool in ("readlink", "touch"):
            self.assertIn(tool, pb.SYSTEM_TOOLS)


if __name__ == "__main__":
    unittest.main()


def yardstick_results(cold, first, yard, profile="release"):
    """A saved release results file with yardstick samples: every value is repeated 5 times."""
    r = release_results([80.0] * 3, profile)
    r["samples"].update({"cold_start_s": [cold] * 5, "first_reply_s": [first] * 5, "yardstick_s": [yard] * 5})
    return r


class RunnerYardstick(unittest.TestCase):
    """release-ci-flakes (0.10.5): main's cold start moved 0.235-0.392 s with the runner, not the code. Release times
    are judged as kwnt / yardstick, both taken on the same runner, so the runner cancels and kwnt stays."""

    LIMITS = {**RELEASE_LIMITS, "idle_rss_mb": 93.0, "cold_start_s": 0.37, "first_reply_s": 0.04,
              "cold_start_ratio": 2.0, "first_reply_ratio": 0.2}

    def limits_file(self):
        data = release_file(self.LIMITS)
        data["release"]["required"] = sorted(pb.DEFAULT_RELEASE_REQUIRED)
        return data

    def code(self, results, data=None):
        return ReleaseProfile.run_main(self, ["--judge", "{0}"], data or self.limits_file(), [results])[0]

    def rows(self, results, data=None):
        section = pb.section_of(data or self.limits_file(), "release")
        return pb.judge(pb.medians_of_results(results), section["limits"], None, pb.blocking_of(section), pb.required_of(section))

    def test_the_ratio_is_each_sample_over_the_yardstick_just_before_it(self):
        got = pb.ratio_samples([0.3, 0.6, None, 0.4], [0.15, 0.2, 0.1, None])
        self.assertAlmostEqual(got[0], 2.0)
        self.assertAlmostEqual(got[1], 3.0)
        self.assertEqual(got[2:], [None, None])
        self.assertEqual(pb.ratio_samples([0.3, 0.3], [0.15]), [2.0, None])   # fewer yardsticks: no made-up ratio
        self.assertEqual(pb.ratio_samples([0.3], [0.0]), [None])
        self.assertEqual(pb.ratio_samples(None, None), [])

    def test_ratios_are_made_again_from_the_raw_samples_never_read_from_the_file(self):
        r = yardstick_results(0.3, 0.03, 0.15)
        r["samples"]["cold_start_ratio"] = [0.01] * 5   # a doctored ratio is ignored
        medians = pb.medians_of_results(r)
        self.assertAlmostEqual(medians["cold_start_ratio"], 2.0)
        self.assertAlmostEqual(medians["first_reply_ratio"], 0.2)
        self.assertIsNone(pb.medians_of_results(release_results([80.0] * 3))["cold_start_ratio"])

    def test_a_slow_runner_passes_with_the_raw_rows_warning(self):
        # the run on 0.10.3's red main (46674863869): cold start 0.392 s; here the runner is 1.25x slower in both
        rows = self.rows(yardstick_results(0.3 * 1.25, 0.03 * 1.25, 0.15 * 1.25))
        self.assertEqual(status(rows, "cold_start_ratio"), "PASS")
        self.assertEqual(status(rows, "cold_start_s"), "WARN")     # 0.375 > 0.37, but raw seconds do not block
        self.assertEqual(pb.exit_code(rows), 0)
        self.assertEqual(self.code(yardstick_results(0.375, 0.0375, 0.1875)), 0)

    def test_a_kwnt_25_percent_slower_on_the_same_runner_fails(self):
        self.assertEqual(self.code(yardstick_results(0.3, 0.03, 0.15)), 0)                   # ratio 2.0 = the limit
        rows = self.rows(yardstick_results(0.3 * 1.25, 0.03, 0.15))
        self.assertEqual(status(rows, "cold_start_ratio"), "FAIL")
        self.assertEqual(self.code(yardstick_results(0.3 * 1.25, 0.03, 0.15)), 1)
        self.assertEqual(self.code(yardstick_results(0.3, 0.03 * 1.25, 0.15)), 1)           # first reply too
        # even on a fast runner, where the raw seconds are well under their limit
        self.assertEqual(self.code(yardstick_results(0.2 * 1.25, 0.02, 0.1)), 1)

    def test_a_release_run_without_a_yardstick_fails_and_never_skips(self):
        rows = self.rows(release_results([80.0] * 3))
        self.assertEqual(status(rows, "cold_start_ratio"), "FAIL")
        self.assertIn("yardstick_s", next(r["reason"] for r in rows if r["id"] == "cold_start_ratio"))
        self.assertEqual(self.code(release_results([80.0] * 3)), 1)
        # without "required" (an older limits file) a missing measure is still a SKIP, as before
        self.assertEqual(status(pb.judge({}, self.LIMITS, blocking=pb.DEFAULT_RELEASE_BLOCKING), "cold_start_ratio"), "SKIP")

    def test_a_required_measure_without_a_limit_fails(self):
        data = self.limits_file()
        del data["release"]["limits"]["first_reply_ratio"]
        rows = self.rows(yardstick_results(0.3, 0.03, 0.15), data)
        self.assertEqual(status(rows, "first_reply_ratio"), "FAIL")
        self.assertEqual(self.code(yardstick_results(0.3, 0.03, 0.15), data), 1)

    def test_debug_never_requires_the_ratios(self):
        data = self.limits_file()
        rows = pb.judge(pb.medians_of_results(release_results([80.0] * 3, "debug")), data["limits"], None,
                        pb.blocking_of(data), pb.required_of(data))
        self.assertEqual(status(rows, "cold_start_ratio"), "SKIP")

    def test_the_yardstick_runs_here_and_is_a_positive_time(self):
        self.assertGreater(pb.yardstick(repeats=1), 0)

    def test_the_yardstick_does_not_touch_kwnt(self):
        self.assertNotIn("kwnt", pb.YARDSTICK_CODE)


class SetSomeReleaseLimits(unittest.TestCase):
    """--set-release-limits ... --measures: re-set the times from main runs and keep the memory limits as they are."""

    def run_set(self, files, *measures, data=None):
        data = data or release_file()
        argv = ["--set-release-limits", *[f"{{{i}}}" for i in range(len(files))]] + (["--measures", *measures] if measures else [])
        return ReleaseProfile.run_main(self, argv, data, files)

    def test_only_the_named_measures_change(self):
        files = [yardstick_results(0.30, 0.030, 0.15), yardstick_results(0.40, 0.040, 0.20), yardstick_results(0.32, 0.033, 0.16)]
        code, out = self.run_set(files, "cold_start_s", "cold_start_ratio")
        self.assertEqual(code, 0)
        rel = out["release"]
        self.assertEqual(rel["limits"]["cold_start_s"], 0.37)          # 0.32 x 1.15 = 0.368 -> 0.37
        self.assertEqual(rel["limits"]["cold_start_ratio"], 2.3)       # 2.0 x 1.15
        for key in ("idle_rss_mb", "after_reply_rss_mb", "after_search_rss_mb", "first_reply_s", "browser_launch_s"):
            self.assertEqual(rel["limits"][key], RELEASE_LIMITS[key], key)
        self.assertEqual(rel["baseline_from"]["sets"][-1]["measures"], ["cold_start_ratio", "cold_start_s"])
        self.assertEqual(len(rel["baseline_from"]["sets"][-1]["files"]), 3)
        self.assertEqual(out["limits"], LIMITS)

    def test_an_older_source_keeps_only_the_measures_it_still_set(self):
        data = release_file()
        data["release"]["baseline"] = dict(RELEASE_LIMITS)   # what that older source set
        data["release"]["baseline_from"] = {"files": ["a", "b", "c"], "when": [None] * 3, "rule": "r"}
        files = [yardstick_results(0.3, 0.03, 0.15)] * 3
        code, out = self.run_set(files, "cold_start_s", data=data)
        sets = out["release"]["baseline_from"]["sets"]
        self.assertEqual(code, 0)
        self.assertNotIn("cold_start_s", sets[0]["measures"])
        self.assertIn("idle_rss_mb", sets[0]["measures"])
        self.assertEqual(sets[0]["files"], ["a", "b", "c"])
        self.assertEqual(sets[1]["measures"], ["cold_start_s"])

    def test_unknown_or_unmeasured_measures_rewrite_nothing(self):
        files = [release_results([60.0] * 3)] * 3
        for measures in (("cold_start_secs",), ("cold_start_ratio",)):   # a typo; a ratio with no yardstick samples
            code, out = self.run_set(files, *measures)
            self.assertEqual(code, 2, measures)
            self.assertEqual(out["release"]["limits"], RELEASE_LIMITS)

    def test_a_full_rewrite_from_runs_without_a_yardstick_is_refused(self):
        code, out = self.run_set([release_results([60.0] * 3)] * 3)
        self.assertEqual(code, 2)
        self.assertEqual(out["release"]["limits"], RELEASE_LIMITS)


class ShippedRatioLimits(unittest.TestCase):
    def test_release_requires_and_blocks_the_ratios_and_only_warns_on_raw_seconds(self):
        release = pb.section_of(json.loads((ROOT / "scripts" / "perf_budget.json").read_text()), "release")
        self.assertEqual(pb.required_of(release), pb.DEFAULT_RELEASE_REQUIRED)
        for key in pb.DEFAULT_RELEASE_REQUIRED:
            self.assertIn(key, release["limits"])
            self.assertIn(key, pb.blocking_of(release))
        for key in ("cold_start_s", "first_reply_s"):
            self.assertIn(key, release["limits"])
            self.assertNotIn(key, pb.blocking_of(release))


class RunsPerProfile(unittest.TestCase):
    """release-ci-flakes: a release run takes 9 samples (a median of 9 outlasts 4 slowed ones), debug keeps 5."""

    def runs_of(self, *argv):
        import tempfile
        calls = []

        def fake_run(*a, **k):
            calls.append(a)
            return {"cold_start_s": 0.3, "first_reply_s": 0.03, "yardstick_s": 0.2}
        with tempfile.TemporaryDirectory() as d:
            kwnt = Path(d) / "kwnt"
            kwnt.write_text("")
            lim = Path(d) / "limits.json"
            lim.write_text(json.dumps(release_file()))
            args = ["perf_budget.py", "--kwnt", str(kwnt), "--memory-runs", "0", "--no-registry", "--limits", str(lim),
                    "--out", str(Path(d) / "out.json"), *argv]
            with mock.patch.object(sys, "argv", args), mock.patch.object(pb, "one_run", side_effect=fake_run), \
                    mock.patch.object(pb, "find_browser", return_value=None), mock.patch("builtins.print"):
                pb.main()
            saved = json.loads((Path(d) / "out.json").read_text())
        self.assertEqual(saved["runs"], len(calls))
        return len(calls)

    def test_release_defaults_to_nine_runs_and_debug_to_five(self):
        self.assertEqual(pb.RELEASE_RUNS, 9)
        self.assertEqual(self.runs_of("--profile", "release"), 9)
        self.assertEqual(self.runs_of(), 5)

    def test_runs_still_wins_when_given(self):
        self.assertEqual(self.runs_of("--profile", "release", "--runs", "3"), 3)

    def test_the_ci_release_step_keeps_the_nine_run_default(self):
        ci = (ROOT / ".github" / "workflows" / "ci.yml").read_text()
        step = next(l for l in ci.splitlines() if "--profile release" in l and "perf_budget.py" in l)
        self.assertNotIn("--runs", step)

    def test_a_median_of_the_release_runs_outlasts_four_slowed_samples(self):
        # calib-13 on Dec 2 (AMD EPYC 9V74): cold-start ratios with 3 spikes in the first 5 samples
        cold = [0.816, 0.322, 1.012, 0.576, 0.310, 0.504, 0.320, 0.309, 0.310]
        self.assertGreater(pb.median(cold[:5]), 0.5)
        self.assertLess(pb.median(cold), 0.33)
        self.assertLess(pb.median([1.0] * 4 + [0.31] * 5), 0.32)


# ---- perf-ratio-steady (0.11) ---------------------------------------------------------------------------------------
# Dec 4, PR #1640 (run 47437227145, head b2742a2d): every sample steady, nothing changed on the start-up path, and still
# "cold start / runner yardstick 1.82 x, limit 1.72 x: FAIL". Runners with the same yardstick start kwnt 25% apart.
PR1640_COLD = [0.400, 0.398, 0.388, 0.389, 0.368, 0.389, 0.390, 0.379, 0.388]
PR1640_YARD = [0.209, 0.209, 0.223, 0.214, 0.222, 0.213, 0.211, 0.217, 0.210]
PR1640_FIRST = [0.015] * 9


def shipped():
    return json.loads((ROOT / "scripts" / "perf_budget.json").read_text())


def paired_results(cold, yard, base_cold=None, first=None, base_first=None):
    """A saved release results file with memory under its limits, a yardstick, and (when given) base samples."""
    r = release_results([80.0] * 3)
    r["samples"].update({"cold_start_s": list(cold), "first_reply_s": list(first or [0.015] * len(cold)),
                         "yardstick_s": list(yard), "idle_rss_mb": [80.0] * 3, "after_reply_rss_mb": [80.0] * 3,
                         "after_search_rss_mb": [93.0] * 3, "browser_launch_s": [1.0] * len(cold)})
    if base_cold is not None:
        r["samples"].update({"base_cold_start_s": list(base_cold), "base_yardstick_s": list(yard),
                             "base_first_reply_s": list(base_first or [0.015] * len(base_cold))})
    return r


def judge_shipped(results):
    section = pb.section_of(shipped(), "release")
    rows = pb.judge(pb.medians_of_results(results), section["limits"], None, pb.blocking_of(section), pb.required_of(section))
    return rows


class PairedWithTheBase(unittest.TestCase):
    """On a pull request, cold start is this build over its base build, both started on the same runner."""

    def test_the_paired_measure_is_this_builds_median_over_the_bases(self):
        r = paired_results([0.30, 0.33, 0.90], [0.2] * 3, base_cold=[0.25, 0.30, 0.31])
        self.assertAlmostEqual(pb.medians_of_results(r)["cold_start_vs_base"], 0.33 / 0.30)
        self.assertIsNone(pb.medians_of_results(paired_results([0.3], [0.2]))["cold_start_vs_base"])
        r["samples"]["cold_start_vs_base"] = [0.5]   # a saved paired value is never trusted: made again from samples
        self.assertAlmostEqual(pb.medians_of_results(r)["cold_start_vs_base"], 0.33 / 0.30)

    def test_pr_1640s_steady_runner_passes_next_to_its_base(self):
        rows = judge_shipped(paired_results(PR1640_COLD, PR1640_YARD, base_cold=list(reversed(PR1640_COLD))))
        self.assertEqual(status(rows, "cold_start_ratio"), "WARN")          # 1.82 x, as on Dec 4, but it only warns now
        self.assertIn("base build", next(r["reason"] for r in rows if r["id"] == "cold_start_ratio"))
        self.assertEqual(status(rows, "cold_start_vs_base"), "PASS")
        self.assertEqual(pb.exit_code(rows), 0)

    def test_without_a_base_the_yardstick_ratio_still_blocks(self):
        rows = judge_shipped(paired_results(PR1640_COLD, PR1640_YARD))     # a push to main: no base build
        self.assertEqual(status(rows, "cold_start_ratio"), "FAIL")
        self.assertEqual(status(rows, "cold_start_vs_base"), "SKIP")
        self.assertEqual(pb.exit_code(rows), 1)

    def test_a_kwnt_25_percent_slower_than_its_base_fails_on_every_runner_class(self):
        # Dec 4 runner classes by yardstick: slow 0.31 s (cold ~0.41 s), middle 0.245 s (0.34 or 0.43 s), fast 0.165 s
        for yard, cold in ((0.31, 0.41), (0.245, 0.34), (0.245, 0.43), (0.165, 0.27)):
            base = [cold] * 9
            rows = judge_shipped(paired_results([cold * 1.25] * 9, [yard] * 9, base_cold=base))
            self.assertEqual(status(rows, "cold_start_vs_base"), "FAIL", (yard, cold))
            self.assertEqual(pb.exit_code(rows), 1, (yard, cold))
        # on the slow class the yardstick ratio alone let it through: 0.41 x 1.25 / 0.31 = 1.65 x < 1.72 x
        slow = judge_shipped(paired_results([0.41 * 1.25] * 9, [0.31] * 9))
        self.assertEqual(status(slow, "cold_start_ratio"), "PASS")

    def test_the_limit_is_twelve_percent_over_the_base(self):
        self.assertEqual(pb.section_of(shipped(), "release")["limits"]["cold_start_vs_base"], 1.12)
        at = judge_shipped(paired_results([0.336] * 9, [0.245] * 9, base_cold=[0.3] * 9))   # 1.12
        over = judge_shipped(paired_results([0.339] * 9, [0.245] * 9, base_cold=[0.3] * 9))  # 1.13
        self.assertEqual(status(at, "cold_start_vs_base"), "PASS")
        self.assertEqual(status(over, "cold_start_vs_base"), "FAIL")

    def test_first_reply_against_the_base_only_warns_and_its_yardstick_ratio_still_blocks(self):
        rows = judge_shipped(paired_results([0.3] * 9, [0.245] * 9, base_cold=[0.3] * 9,
                                            first=[0.06] * 9, base_first=[0.03] * 9))
        self.assertEqual(status(rows, "first_reply_vs_base"), "WARN")       # 2.0 x its base: not blocking
        self.assertEqual(status(rows, "first_reply_ratio"), "FAIL")         # 0.24 x > 0.18 x: blocks as before
        self.assertNotIn("first_reply_vs_base", pb.blocking_of(pb.section_of(shipped(), "release")))

    def test_a_paired_measure_without_a_limit_never_replaces_the_ratio(self):
        limits = {"cold_start_ratio": 1.72}
        medians = {"cold_start_ratio": 1.82, "cold_start_vs_base": 1.0}
        rows = pb.judge(medians, limits, blocking={"cold_start_ratio", "cold_start_vs_base"})
        self.assertEqual(status(rows, "cold_start_ratio"), "FAIL")
        # nor one that does not block
        rows = pb.judge(medians, {**limits, "cold_start_vs_base": 1.12}, blocking={"cold_start_ratio"})
        self.assertEqual(status(rows, "cold_start_ratio"), "FAIL")

    def test_a_full_rewrite_of_the_release_limits_keeps_the_paired_ones(self):
        data = release_file({**RELEASE_LIMITS, "cold_start_vs_base": 1.12})
        data["release"]["baseline"] = {"cold_start_vs_base": 1.0}
        files = [yardstick_results(0.3, 0.03, 0.15)] * 3
        code, out = ReleaseProfile.run_main(self, ["--set-release-limits", "{0}", "{1}", "{2}"], data, files)
        self.assertEqual(code, 0)
        self.assertEqual(out["release"]["limits"]["cold_start_vs_base"], 1.12)
        self.assertEqual(out["release"]["baseline"]["cold_start_vs_base"], 1.0)


class ConfirmOnAMiss(unittest.TestCase):
    """A blocking time row over its limit is confirmed with more runs on the same runner before the job fails."""

    LIMITS = {**RELEASE_LIMITS, "cold_start_ratio": 1.72, "first_reply_ratio": 0.18, "cold_start_vs_base": 1.12,
              "first_reply_vs_base": 1.25, "cold_start_s": 9.0, "first_reply_s": 9.0}

    def go(self, mine, theirs=None, profile="release", extra=()):
        """main() with one_run faked: `mine(i)` / `theirs(i)` give run i's (cold, yardstick); returns (code, saved, calls)."""
        import tempfile
        calls = []

        def fake_run(kwnt, browser, idle, take_memory, log, *a):
            base = Path(kwnt).name == "kwnt-base"
            i = sum(1 for c in calls if c == base)
            calls.append(base)
            cold, yard = (theirs if base else mine)(i)
            return {"cold_start_s": cold, "first_reply_s": 0.015, "yardstick_s": yard, "cold_start_ratio": cold / yard,
                    "first_reply_ratio": 0.015 / yard}
        with tempfile.TemporaryDirectory() as d:
            for name in ("kwnt", "kwnt-base"):
                (Path(d) / name).write_text("")
            lim = Path(d) / "limits.json"
            data = release_file(self.LIMITS)
            data["release"]["blocking"] = ["cold_start_ratio", "first_reply_ratio", "cold_start_vs_base"]
            lim.write_text(json.dumps(data))
            args = ["perf_budget.py", "--profile", profile, "--kwnt", str(Path(d) / "kwnt"), "--memory-runs", "0",
                    "--no-registry", "--limits", str(lim), "--out", str(Path(d) / "out.json"), *extra]
            if theirs:
                args += ["--base-kwnt", str(Path(d) / "kwnt-base")]
            with mock.patch.object(sys, "argv", args), mock.patch.object(pb, "one_run", side_effect=fake_run), \
                    mock.patch.object(pb, "find_browser", return_value=None), mock.patch("builtins.print"):
                code = pb.main()
            saved = json.loads((Path(d) / "out.json").read_text())
        return code, saved, calls

    def test_a_burst_in_5_of_the_first_9_passes_once_the_confirm_runs_are_clean(self):
        # PR #1631 on Dec 4 (run 47415607211): 0.36-0.96 s cold starts on a 0.25 s yardstick, median 1.77 x
        burst = [0.587, 0.361, 0.361, 0.441, 0.958, 0.584, 0.493, 0.340, 0.371]
        code, saved, calls = self.go(lambda i: (burst[i] if i < 9 else 0.35, 0.25))
        self.assertEqual(len(calls), 18)
        self.assertEqual(saved["confirm"]["missed"], ["cold_start_ratio"])
        self.assertEqual(saved["confirm"]["confirmed"], [])
        self.assertEqual(len(saved["samples"]["cold_start_s"]), 18)
        self.assertEqual(code, 0)

    def test_a_kwnt_slower_than_its_base_in_every_sample_is_confirmed_and_fails(self):
        code, saved, calls = self.go(lambda i: (0.34 * 1.25, 0.245), theirs=lambda i: (0.34, 0.245))
        self.assertEqual(calls.count(False), 18)
        self.assertEqual(calls.count(True), 18)                          # the base again next to every confirm run
        self.assertEqual(saved["confirm"]["confirmed"], ["cold_start_vs_base"])
        self.assertEqual(code, 1)

    def test_no_miss_takes_no_more_runs(self):
        code, saved, calls = self.go(lambda i: (0.34, 0.245), theirs=lambda i: (0.34, 0.245))
        self.assertEqual(len(calls), 18)                                 # 9 of this build, 9 of the base
        self.assertIsNone(saved["confirm"])
        self.assertEqual(code, 0)

    def test_the_base_takes_turns_going_first(self):
        _, _, calls = self.go(lambda i: (0.34, 0.245), theirs=lambda i: (0.34, 0.245))
        self.assertEqual(calls[:6], [False, True, True, False, False, True])

    def test_pr_1640_next_to_its_base_passes_without_a_confirm(self):
        code, saved, _ = self.go(lambda i: (PR1640_COLD[i], PR1640_YARD[i]),
                                  theirs=lambda i: (PR1640_COLD[(i + 4) % 9], PR1640_YARD[i]))
        self.assertIsNone(saved["confirm"])
        self.assertEqual(next(r for r in saved["measures"] if r["id"] == "cold_start_ratio")["status"], "WARN")
        self.assertEqual(code, 0)

    def test_a_base_that_will_not_run_falls_back_to_the_yardstick_ratio(self):
        def broken(i):
            raise RuntimeError("no reply text arrived in 30 s")
        code, saved, _ = self.go(lambda i: (0.5, 0.2), theirs=broken)    # 2.5 x the yardstick, steady: a real FAIL
        self.assertNotIn("base_cold_start_s", saved["samples"])
        self.assertEqual(next(r for r in saved["measures"] if r["id"] == "cold_start_ratio")["status"], "FAIL")
        self.assertEqual(code, 1)

    def test_confirm_runs_0_never_confirms(self):
        _, saved, calls = self.go(lambda i: (0.5, 0.2), extra=("--confirm-runs", "0"))
        self.assertEqual(len(calls), 9)
        self.assertIsNone(saved["confirm"])

    def test_raw_release_seconds_over_their_limit_only_warn_and_never_start_a_confirm(self):
        # ln5 put the raw seconds in TIME_MEASURES for debug; in release they are not blocking, so nothing changes there
        self.LIMITS = {**self.LIMITS, "cold_start_s": 0.3}
        code, saved, calls = self.go(lambda i: (0.34, 0.245))           # 0.34 s > 0.3 s, ratio 1.39 x < 1.72 x
        self.assertEqual(next(r for r in saved["measures"] if r["id"] == "cold_start_s")["status"], "WARN")
        self.assertEqual(len(calls), 9)
        self.assertIsNone(saved["confirm"])
        self.assertEqual(code, 0)

    def test_the_runner_cpu_is_saved(self):
        _, saved, _ = self.go(lambda i: (0.34, 0.245))
        self.assertTrue(saved["cpu_model"])


# ---- ln5 timing-rows-confirm (Dec 9) ---------------------------------------------------------------------------------
# PR #1892 (frontend only, head 5744eeece, run 48249401320, job 148154656444): fresh-machine's debug cold start went red
# at a median of 1.14 s against 1.0 s on a burst; the other two samples were 0.75-0.79 s.
PR1892_COLD = [1.314, 0.790, 0.751, 1.137, 1.352]
PR1892_FIRST = [0.039, 0.034, 0.034, 0.035, 0.144]
# iris-errors-once-iris (run 48210867768, Dec 9): a slow runner, steady just over the limit in every sample
SLOW_RUNNER_COLD = [1.655, 0.979, 1.013, 1.018, 1.050]


class DebugConfirmOnAMiss(unittest.TestCase):
    """fresh-machine's debug run confirms a miss in a blocking time row (raw seconds) with more runs before it fails."""

    def go(self, cold, first=lambda i: 0.04, anon=lambda i: 36.0, extra=(), summary=False):
        """main() on the debug profile against the shipped top-level limits and blocking list, with one_run faked:
        `cold(i)`, `first(i)` and `anon(i)` give run i's values. Returns (code, saved, calls, summary text)."""
        import tempfile
        calls = []

        def fake_run(kwnt, browser, idle, take_memory, log, *a):
            i = len(calls)
            calls.append((browser, take_memory))
            out = {"cold_start_s": cold(i), "first_reply_s": first(i), "yardstick_s": 0.25}
            out.update({k: out[raw] / 0.25 for k, raw in pb.RATIO_MEASURES.items()})
            if take_memory:
                out.update({k: anon(i) for k in pb.ANON_MEASURES})
            return out
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "kwnt").write_text("")
            data = shipped()
            data.pop("release")
            data["limits"].update(cold_start_s=1.0, first_reply_s=0.2)   # the limits these samples were taken under
            (Path(d) / "limits.json").write_text(json.dumps(data))
            env = {"GITHUB_STEP_SUMMARY": str(Path(d) / "summary.md")} if summary else {}
            args = ["perf_budget.py", "--kwnt", str(Path(d) / "kwnt"), "--memory-runs", "3", "--no-registry",
                    "--limits", str(Path(d) / "limits.json"), "--out", str(Path(d) / "out.json"), *extra]
            with mock.patch.object(sys, "argv", args), mock.patch.object(pb, "one_run", side_effect=fake_run), \
                    mock.patch.object(pb, "find_browser", return_value=None), mock.patch("builtins.print"), \
                    mock.patch.dict(os.environ, env):
                code = pb.main()
            saved = json.loads((Path(d) / "out.json").read_text())
            text = (Path(d) / "summary.md").read_text() if summary else ""
        return code, saved, calls, text

    def test_the_shipped_limits_and_blocking_list_are_unchanged(self):
        data = shipped()
        self.assertEqual(data["limits"]["cold_start_s"], 1.2)
        self.assertEqual(data["limits"]["first_reply_s"], 0.2)
        self.assertEqual(sorted(data["blocking"]), ["after_reply_anon_mb", "after_search_anon_mb", "cold_start_s",
                                                   "first_reply_s", "idle_anon_mb"])

    def test_debug_confirms_with_9_more_runs_and_release_keeps_9(self):
        self.assertEqual(pb.DEBUG_CONFIRM_RUNS, 9)
        self.assertEqual(pb.RELEASE_CONFIRM_RUNS, 9)
        self.assertLessEqual({"cold_start_s", "first_reply_s"}, pb.TIME_MEASURES)
        self.assertFalse(pb.TIME_MEASURES & set(pb.ANON_MEASURES))     # memory never confirms

    def test_pr_1892s_burst_passes_once_the_confirm_runs_are_clean(self):
        self.assertGreater(pb.median(PR1892_COLD), 1.0)                   # red on main's script: 1.14 s
        code, saved, calls, _ = self.go(lambda i: PR1892_COLD[i] if i < 5 else 0.78)
        self.assertEqual(len(calls), 14)
        self.assertEqual(saved["confirm"]["missed"], ["cold_start_s"])
        self.assertEqual(saved["confirm"]["confirmed"], [])
        self.assertEqual(len(saved["samples"]["cold_start_s"]), 14)
        self.assertEqual(next(r for r in saved["measures"] if r["id"] == "cold_start_s")["status"], "PASS")
        self.assertEqual(code, 0)

    def test_the_confirm_runs_take_no_memory_and_no_browser(self):
        _, _, calls, _ = self.go(lambda i: PR1892_COLD[i] if i < 5 else 0.78)
        self.assertEqual(calls[5:], [(None, False)] * 9)
        self.assertEqual([m for _, m in calls[:5]], [True, True, True, False, False])

    def test_a_burst_that_goes_on_into_the_confirm_runs_still_passes_on_most_clean_samples(self):
        # 3 of the first 5 and 3 of the 9 confirm runs slowed: 6 of 14, which a median of 14 outlasts (5+5 would not)
        cold = PR1892_COLD + [1.3, 1.2, 1.25, 0.77, 0.78, 0.76, 0.79, 0.77, 0.80]
        code, saved, _, _ = self.go(lambda i: cold[i])
        self.assertEqual(saved["confirm"]["confirmed"], [])
        self.assertEqual(code, 0)
        self.assertGreater(pb.median(cold[:10]), 1.0)

    def test_a_kwnt_that_is_really_slower_is_confirmed_and_still_fails(self):
        code, saved, calls, _ = self.go(lambda i: 1.3)                   # +30% over the limit in every sample
        self.assertEqual(len(calls), 14)
        self.assertEqual(saved["confirm"]["confirmed"], ["cold_start_s"])
        self.assertEqual(code, 1)

    def test_a_steady_slow_runner_is_not_rescued_by_a_confirm(self):
        # The limit of this change (impl.md follow-up): a runner steady at ~1.02 s stays over 1.0 s on every sample
        code, saved, _, _ = self.go(lambda i: SLOW_RUNNER_COLD[i] if i < 5 else 1.02)
        self.assertEqual(saved["confirm"]["confirmed"], ["cold_start_s"])
        self.assertEqual(code, 1)

    def test_a_first_reply_burst_is_confirmed_the_same_way(self):
        spikes = [0.768, 1.278, 0.04, 0.9, 0.05]                          # the worst first-reply samples of Dec 7-9
        self.assertGreater(pb.median(spikes), 0.2)
        code, saved, _, _ = self.go(lambda i: 0.8, first=lambda i: spikes[i] if i < 5 else 0.04)
        self.assertEqual(saved["confirm"]["missed"], ["first_reply_s"])
        self.assertEqual(saved["confirm"]["confirmed"], [])
        self.assertEqual(code, 0)

    def test_no_miss_takes_no_more_runs(self):
        code, saved, calls, _ = self.go(lambda i: 0.78)
        self.assertEqual(len(calls), 5)
        self.assertIsNone(saved["confirm"])
        self.assertEqual(code, 0)

    def test_a_heap_miss_fails_at_once_without_a_confirm(self):
        code, saved, calls, _ = self.go(lambda i: 0.78, anon=lambda i: 45.0)   # 45 MB > 39 MB
        self.assertEqual(len(calls), 5)
        self.assertIsNone(saved["confirm"])
        self.assertEqual(next(r for r in saved["measures"] if r["id"] == "idle_anon_mb")["status"], "FAIL")
        self.assertEqual(code, 1)

    def test_a_heap_miss_next_to_a_time_miss_still_fails_after_the_confirm(self):
        code, saved, calls, _ = self.go(lambda i: PR1892_COLD[i] if i < 5 else 0.78, anon=lambda i: 45.0)
        self.assertEqual(len(calls), 14)
        self.assertEqual(saved["confirm"]["missed"], ["cold_start_s"])
        self.assertEqual(next(r for r in saved["measures"] if r["id"] == "idle_anon_mb")["status"], "FAIL")
        self.assertEqual(code, 1)

    def test_the_job_summary_says_what_was_confirmed_and_how_the_median_moved(self):
        _, _, _, text = self.go(lambda i: PR1892_COLD[i] if i < 5 else 0.78, summary=True)
        self.assertIn("### Performance budget\n", text)
        self.assertIn("confirmed on a miss (cold_start_s): 9 more runs, the time rows judged over all 14 samples "
                      "(cold_start_s 1.14 -> 0.78 s); still over: none", text)
        _, _, _, text = self.go(lambda i: 1.3, summary=True)
        self.assertIn("(cold_start_s 1.30 -> 1.30 s); still over: cold_start_s", text)
        _, _, _, text = self.go(lambda i: 0.78, summary=True)
        self.assertNotIn("confirmed on a miss", text)

    def test_the_ci_debug_step_keeps_the_default(self):
        ci = (ROOT / ".github" / "workflows" / "ci.yml").read_text()
        step = next(l for l in ci.splitlines() if "perf_budget.py --kwnt target/debug/kwnt" in l)
        self.assertNotIn("--confirm-runs", step)
        self.assertNotIn("--runs", step)


class BusyBrowser(unittest.TestCase):
    """Dec 4, PR #1615 (run 47370713225): kwnt answered 503 BROWSER_BUSY ("retry the same step in a minute") and the
    whole perf-release run died, though the browser row only warns. Now it is asked again, then skipped."""

    BUSY = {"code": "BROWSER_BUSY", "error": "The browser isn't responding right now (it is overloaded, not gone).",
            "is_running": True, "retryable": True}

    def test_busy_then_open_is_timed_from_the_first_ask(self):
        answers = [(503, self.BUSY), (503, self.BUSY), (200, {"status": "navigated"})]
        with mock.patch.object(pb, "request", side_effect=answers) as req, mock.patch.object(pb.time, "sleep") as sleep:
            self.assertGreaterEqual(pb.open_browser_page(1234, "kid", 60), 0)
        self.assertEqual(req.call_count, 3)
        sleep.assert_called_with(pb.BUSY_RETRY_SECONDS)

    def test_busy_past_the_wait_skips_the_row_and_is_not_a_chrome_that_did_not_start(self):
        with mock.patch.object(pb, "request", return_value=(503, self.BUSY)), mock.patch.object(pb.time, "sleep"):
            with self.assertRaises(pb.BrowserStayedBusy) as ctx:
                pb.open_browser_page(1234, "kid", 0)
        self.assertIsInstance(ctx.exception, pb.ChromeDidNotStart)   # so one_run keeps the other measures
        self.assertIn("BROWSER_BUSY", str(ctx.exception))

    def test_another_503_is_still_a_real_failure(self):
        with mock.patch.object(pb, "request", return_value=(503, {"code": "SOMETHING_ELSE", "error": "x"})):
            with self.assertRaises(RuntimeError):
                pb.open_browser_page(1234, "kid", 60)


class ShippedPairedJob(unittest.TestCase):
    def test_a_pull_request_builds_its_base_first_and_passes_it_to_the_budget(self):
        job = ShippedReleaseJob.ci_job(self)
        base = job.index("Build the base kwnt (release)")
        self.assertLess(base, job.index("name: Build kwnt (release)"))      # so target/release/kwnt is this build's
        step = job[base:job.index("name: Build kwnt (release)")]
        self.assertIn("python3 scripts/perf_budget.py --base-ref", step)   # HEAD^1 on a PR (BaseForEachEvent)
        self.assertIn('git worktree add --detach "$RUNNER_TEMP/base" "$base"', step)
        self.assertIn('cp target/release/kwnt "$RUNNER_TEMP/kwnt-base"', step)
        self.assertIn('--base-kwnt "$RUNNER_TEMP/kwnt-base"', job)
        self.assertIn("::warning::", step)                                  # a base that does not build only warns


class BaseForEachEvent(unittest.TestCase):
    """perf-main-push-base (0.12.8): a push to main builds main as it was before the push as its base, on the same
    runner, and blocks on cold_start_vs_base like a pull request; without one it keeps the yardstick ratio rule."""
    BEFORE = "197e9ef9" + "0" * 31 + "1"

    def test_a_pull_request_keeps_its_merge_commits_base(self):
        self.assertEqual(pb.base_for_event("pull_request", {"before": self.BEFORE})[0], "HEAD^1")

    def test_a_push_builds_the_commit_main_pointed_at_before_it(self):
        ref, why = pb.base_for_event("push", {"before": self.BEFORE, "after": "2ae91a97" + "0" * 32, "forced": False})
        self.assertEqual(ref, self.BEFORE)
        self.assertIn("before this push", why)

    def test_a_force_push_has_no_base(self):
        ref, why = pb.base_for_event("push", {"before": self.BEFORE, "forced": True})
        self.assertIsNone(ref)
        self.assertIn("force push", why)

    def test_a_push_that_made_the_branch_has_no_base(self):
        for event in ({"before": pb.NO_COMMIT}, {"before": ""}, {}, None):
            self.assertEqual(pb.base_for_event("push", event)[0], None, event)

    def test_a_before_that_is_not_a_commit_id_is_never_handed_to_git(self):
        for before in ("HEAD", "main; rm -rf /", "197e9ef9", self.BEFORE.upper(), self.BEFORE + "0"):
            self.assertIsNone(pb.base_for_event("push", {"before": before})[0], before)

    def test_other_events_have_no_base(self):
        for name in ("workflow_dispatch", "schedule", "release", "", None):
            self.assertIsNone(pb.base_for_event(name, {"before": self.BEFORE})[0], name)

    def test_the_run_reads_the_event_name_and_payload_github_gives_it(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "event.json"
            path.write_text(json.dumps({"ref": "refs/heads/main", "before": self.BEFORE, "forced": False}))
            env = {"GITHUB_EVENT_NAME": "push", "GITHUB_EVENT_PATH": str(path)}
            self.assertEqual(pb.base_for_this_run(env)[0], self.BEFORE)
            path.write_text("{not json")
            self.assertIsNone(pb.base_for_this_run(env)[0])           # unreadable payload: no base, never a crash
        self.assertIsNone(pb.base_for_this_run({"GITHUB_EVENT_NAME": "push"})[0])
        self.assertEqual(pb.base_for_this_run({"GITHUB_EVENT_NAME": "pull_request"})[0], "HEAD^1")

    def test_the_cli_prints_the_ref_a_tab_and_why_with_a_dash_for_none(self):
        import subprocess
        import tempfile
        script = str(Path(pb.__file__))
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "event.json"
            for payload, ref in (({"before": self.BEFORE}, self.BEFORE), ({"before": pb.NO_COMMIT}, "-"),
                                 ({"before": self.BEFORE, "forced": True}, "-")):
                path.write_text(json.dumps(payload))
                env = {**os.environ, "GITHUB_EVENT_NAME": "push", "GITHUB_EVENT_PATH": str(path)}
                out = subprocess.run([sys.executable, "-I", script, "--base-ref"], env=env, capture_output=True,
                                     text=True, check=True).stdout
                self.assertEqual(out.count("\n"), 1, out)
                got, why = out.rstrip("\n").split("\t")
                self.assertEqual(got, ref)
                self.assertTrue(why)

    def test_main_pushes_on_a_slow_ratio_runner_pass_against_their_base(self):
        # Main 2ae91a97 (Dec 12, job 150541843691, Xeon 8573C): cold_start_ratio 1.89 x > 1.72 x with no slowdown.
        # With main as it was before the push started next to it, the paired row blocks and the ratio only warns.
        cold, yard = [0.39] * 9, [0.206] * 9          # 1.89 x on the shipped 1.72 x limit
        rows = judge_shipped(paired_results(cold, yard, base_cold=[0.385] * 9))
        self.assertEqual(status(rows, "cold_start_ratio"), "WARN")
        self.assertIn("base build", next(r["reason"] for r in rows if r["id"] == "cold_start_ratio"))
        self.assertEqual(status(rows, "cold_start_vs_base"), "PASS")
        self.assertEqual(pb.exit_code(rows), 0)
        # the same runner with no base (a force push): the yardstick ratio blocks, as before
        self.assertEqual(pb.exit_code(judge_shipped(paired_results(cold, yard))), 1)
        # a main 100 ms slower than the main before it fails on the paired row
        slow = judge_shipped(paired_results([0.485] * 9, yard, base_cold=[0.385] * 9))
        self.assertEqual(status(slow, "cold_start_vs_base"), "FAIL")
        self.assertEqual(pb.exit_code(slow), 1)

    def test_the_shipped_job_builds_a_base_on_pushes_too_and_fetches_one_it_lacks(self):
        job = ShippedReleaseJob.ci_job(self)
        step = job[job.index("Build the base kwnt (release)"):job.index("name: Build kwnt (release)")]
        cond = re.search(r"\n\s+if: (.*)\n", step).group(1)
        self.assertEqual(cond.strip(), "steps.gate.outputs.run == 'true'")    # no pull_request-only condition any more
        self.assertIn('git fetch --no-tags --depth=1 origin "$base"', step)
        self.assertIn('[ "$base" = - ]', step)                               # no base: the yardstick ratio rule
        self.assertIn("exit 0", step)
        self.assertIn("|| { base=-;", step)                                  # a failing helper is "no base", not red
