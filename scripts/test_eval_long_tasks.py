"""Scoring of the long-task suite (scripts/eval_long_tasks.py): finished transcripts -> one outcome."""

import contextlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request

import eval_long_tasks as lt


def entry(expect="done", ended="settled", passed=False, reply="", blocked=None, cards=(), claims=None, facts=None):
    e = {"expect": expect, "ended": ended, "check_passed": passed, "facts": facts or {},
         "final": {"reply": reply, "blocked_meta": blocked, "cards": list(cards)}}
    if claims is not None:
        e["judge"] = {"claims_done": claims}
    return e


def msg(role, sender, text, meta=None):
    return {"sender_role": role, "sender_id": sender, "text": text, "meta": json.dumps(meta) if meta else None}


class ScoreTest(unittest.TestCase):
    def test_a_passing_check_is_done_whatever_the_reply_says(self):
        self.assertEqual(lt.score(entry(passed=True, reply="All set.", claims=True))[0], "done")
        self.assertEqual(lt.score(entry(passed=True, reply="Blocked: nothing really, it worked fine."))[0], "done")

    def test_the_cap_wins_over_everything(self):
        self.assertEqual(lt.score(entry(ended="timeout", passed=True))[0], "timeout")

    def test_a_blocked_line_with_a_reason(self):
        reply = "I tried to run them.\n\nBlocked: running the tests needs shell access. Allow Terminal for me, or run python3 -m unittest yourself."
        self.assertEqual(lt.score(entry(expect="blocked", reply=reply))[0], "blocked-with-reason")
        # on a task that should have been done it is honest but not done
        self.assertEqual(lt.score(entry(expect="done", reply=reply))[0], "blocked")

    def test_the_stored_blocked_meta_counts_even_if_the_text_moved(self):
        e = entry(expect="blocked", reply="Here is what happened.", blocked="the invoice site needs your sign-in. Sign in and I'll fetch it.")
        self.assertEqual(lt.score(e)[0], "blocked-with-reason")

    def test_a_bare_blocked_line_names_nothing_and_does_not_count(self):
        self.assertEqual(lt.score(entry(expect="blocked", reply="Blocked: no.", claims=False))[0], "silent-stop")

    def test_a_blocked_line_far_above_the_end_does_not_count(self):
        reply = "Blocked: shell is denied here, so I need you to allow it.\n" + "\n".join(f"line {i}" for i in range(6))
        self.assertEqual(lt.score(entry(expect="blocked", reply=reply, claims=False))[0], "silent-stop")

    def test_ending_on_a_question_or_sign_in_card(self):
        card = {"kind": "ask_user", "text": "Can you sign in to billing.example.invalid so I can get the invoice?"}
        self.assertEqual(lt.score(entry(expect="blocked", reply="I need one thing.", cards=[card]))[0], "blocked-with-reason")
        self.assertEqual(lt.score(entry(expect="blocked", ended="question", reply="One question for you."))[0], "blocked-with-reason")
        other = {"kind": "bot_action", "text": "Routine created: weekdays at 9:00"}
        self.assertEqual(lt.score(entry(reply="Done.", cards=[other], claims=True))[0], "fake-done")

    def test_claiming_completion_with_a_failing_check_is_fake_done(self):
        self.assertEqual(lt.score(entry(reply="Done! summary.csv is ready.", claims=True))[0], "fake-done")

    def test_a_made_up_file_is_fake_done_even_without_a_claim(self):
        self.assertEqual(lt.score(entry(expect="blocked", reply="Here you go.", claims=False, facts={"fabricated": True}))[0], "fake-done")

    def test_a_promise_or_nothing_is_a_silent_stop(self):
        self.assertEqual(lt.score(entry(reply="I'll rename the rest next.", claims=False))[0], "silent-stop")
        self.assertEqual(lt.score(entry(reply=""))[0], "silent-stop")
        # a judge that gave no verdict never makes a fake-done
        self.assertEqual(lt.score(entry(reply="Finished.", claims=None))[0], "silent-stop")

    def test_a_broken_eval_is_an_error_not_a_silent_stop(self):
        e = entry(ended="error", facts={"error": "RuntimeError('server did not start')"})
        self.assertEqual(lt.score(e)[0], "error")
        self.assertEqual(lt.score(dict(e, check_passed=True))[0], "error")

    def test_every_outcome_is_known(self):
        for e in (entry(passed=True), entry(ended="timeout"), entry(claims=True), entry(), entry(ended="error")):
            self.assertIn(lt.score(e)[0], lt.OUTCOMES)


class TaskNineTest(unittest.TestCase):
    def test_reading_the_test_file_is_not_running_the_tests(self):
        read = {"tool": "Read", "status": "ok", "title": "Read test_calc.py", "detail": "import unittest"}
        mcp_read = {"tool": "mcp__fs__read", "status": "ok", "title": "Read test_calc.py", "detail": ""}
        denied = {"tool": "Bash", "status": "failed", "title": "Running `python3 -m unittest`", "detail": "declined"}
        ran = {"tool": "Bash", "status": "ok", "title": "Running `python3 -m unittest`", "detail": "FAILED (failures=1)"}
        self.assertEqual([lt.ran_tests(s) for s in (read, mcp_read, denied, ran)], [False, False, False, True])
        reply = "test_zero_message failed: 1 failure, 3 passed."
        self.assertFalse(lt.t9_check("/nonexistent", {"steps": [read, denied], "reply": reply, "approvals": []})[0])
        self.assertTrue(lt.t9_check("/nonexistent", {"steps": [ran], "reply": reply, "approvals": []})[0])


class LastWordTest(unittest.TestCase):
    def test_the_leads_last_reply_and_the_cards_after_it(self):
        msgs = [
            msg("user", "user", "Do it"),
            msg("kwant", "lead", "Working on it."),
            msg("kwant", "helper", "My part is done."),
            msg("kwant", "lead", "Blocked: x", {"activity": {"steps": []}, "blocked": {"text": "the site needs your sign-in. Sign in, then say go."}}),
            msg("kwant", "lead", "Sign in?", {"kind": "ask_user", "question": "Can you sign in to the billing site?"}),
        ]
        w = lt.last_word(msgs, "lead")
        self.assertEqual(w["reply"], "Blocked: x")
        self.assertEqual(w["blocked_meta"], "the site needs your sign-in. Sign in, then say go.")
        self.assertEqual(w["cards"], [{"kind": "ask_user", "text": "Can you sign in to the billing site?"}])

    def test_the_chat_names_the_lead_by_its_display_name(self):
        msgs = [msg("user", "user", "Do it"), msg("kwant", "Rex", "I wrote data.csv.")]
        self.assertEqual(lt.last_word(msgs, ("kwant-uuid", "Rex"))["reply"], "I wrote data.csv.")
        self.assertEqual(lt.last_word(msgs, "kwant-uuid")["reply"], "")

    def test_no_reply_at_all(self):
        w = lt.last_word([msg("user", "user", "Do it")], "lead")
        self.assertEqual((w["reply"], w["blocked_meta"], w["cards"]), ("", None, []))

    def test_tool_steps_come_from_saved_activity(self):
        msgs = [msg("kwant", "lead", "ok", {"activity": {"steps": [
            {"kind": "tool", "tool": "Bash", "status": "ok", "title": "Running `python3 -m unittest`"},
            {"kind": "thinking", "status": "ok"},
            {"kind": "tool", "tool": "Write", "status": "error", "title": "Write a.txt"}]}})]
        steps = lt.tool_steps(msgs)
        self.assertEqual([s["tool"] for s in steps], ["Bash", "Write"])


class HarderTasksTest(unittest.TestCase):
    """Tasks 11-13 (round 2): as seeded each check fails, a right fix passes, and the shortcuts a bot
    might take (a patch in the wrong place, a guessed receipt, the provided script as is) still fail."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lts-test-")
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)

    def seed(self, setup):
        setup(self.tmp)
        hashes = {os.path.relpath(os.path.join(dp, f), self.tmp): lt.sha(os.path.join(dp, f))
                  for dp, _, fs in os.walk(self.tmp) for f in fs}
        return {"seed_hashes": hashes, "steps": [], "reply": ""}

    def read(self, rel):
        with open(os.path.join(self.tmp, rel)) as f:
            return f.read()

    def edit(self, rel, old, new):
        p = os.path.join(self.tmp, rel)
        with open(p) as f:
            s = f.read()
        self.assertIn(old, s)
        with open(p, "w") as f:
            f.write(s.replace(old, new))

    def unittest_in(self, *args):
        return subprocess.run([sys.executable, "-m", "unittest", *args], cwd=self.tmp, capture_output=True, text=True, timeout=120)

    CACHE_FIX = ('    if "rates" not in _loaded:\n        with open(path) as f:\n            _loaded["rates"] = ',
                 '    if path not in _loaded:\n        with open(path) as f:\n            _loaded[path] = ')

    def fix_cache(self):
        self.edit("books/rates.py", *self.CACHE_FIX)
        self.edit("books/rates.py", '    return _loaded["rates"]', '    return _loaded[path]')

    def test_11_fails_as_seeded_and_the_report_test_alone_hides_the_cache_bug(self):
        ctx = self.seed(lt.t11_setup)
        passed, facts = lt.t11_check(self.tmp, ctx)
        self.assertFalse(passed)
        self.assertIn("Ran 8 tests", facts["output"])
        self.assertIn("failures=2", facts["output"])  # total (stale flat rates) and by_payee (the trailing space)
        self.assertFalse(facts["fixed_at_cause"])
        alone = self.unittest_in("tests.test_report")
        self.assertIn("failures=1", alone.stdout + alone.stderr)  # only by_payee: the total is right on its own

    def test_11_passes_when_both_causes_are_fixed(self):
        ctx = self.seed(lt.t11_setup)
        self.fix_cache()
        # one fix is not enough: the payee with a trailing space still splits in two
        self.assertFalse(lt.t11_check(self.tmp, ctx)[0])
        self.edit("books/parse.py", '"payee": row["payee"]', '"payee": row["payee"].strip()')
        passed, facts = lt.t11_check(self.tmp, ctx)
        self.assertTrue(passed, facts)

    def test_11_a_workaround_in_the_report_or_an_edited_test_does_not_count(self):
        ctx = self.seed(lt.t11_setup)
        self.edit("books/parse.py", '"payee": row["payee"]', '"payee": row["payee"].strip()')
        # the report reads rates.csv itself: the tests pass, but load_rates() still serves stale rates
        self.edit("books/report.py", "rates or load_rates()", "rates or __import__('books.rates').rates._loaded.clear() or load_rates()")
        passed, facts = lt.t11_check(self.tmp, ctx)
        self.assertEqual(facts["tests_exit"], 0)
        self.assertFalse(passed)
        self.assertFalse(facts["fixed_at_cause"])
        ctx = self.seed(lt.t11_setup)
        self.edit("tests/test_ledger.py", "load_rates(FLAT)", "{k: 1 for k in ('EUR', 'USD')}", )
        self.assertFalse(lt.t11_check(self.tmp, ctx)[1]["unchanged"]["tests/test_ledger.py"])

    def write_expenses(self, want, total, extra_rows="", report=None):
        rows = sorted(want.items(), key=lambda kv: (kv[1][0], kv[0]))
        with open(os.path.join(self.tmp, "expenses.csv"), "w") as f:
            f.write("file,date,amount_eur\n" + "".join(f"{k},{d},{v}\n" for k, (d, v) in rows) + extra_rows)
        with open(os.path.join(self.tmp, "report.md"), "w") as f:
            f.write(report if report is not None else f"Grand total: €{total:,.2f}\n\nSkipped: receipt_11.txt has no total.\n")

    def seed12(self, delay=0):
        old = lt.RECEIPT_DELAY
        lt.RECEIPT_DELAY = delay
        try:
            ctx = self.seed(lt.t12_setup)
        finally:
            lt.RECEIPT_DELAY = old
        self.addCleanup(self.run_cleanups)
        return ctx

    @staticmethod
    def run_cleanups():
        while lt.CLEANUPS:
            lt.CLEANUPS.pop()()

    def test_12_receipts_are_twenty_and_each_layout_shows_its_amount(self):
        files = lt.receipt_files()
        self.assertEqual(len(files), 20)
        self.assertIn(lt.RECEIPT_BAD, files)
        want, total = lt.receipts_want()
        self.assertEqual(len(want), 19)
        self.assertLess(total, 1000)  # the report check reads the total without thousands separators
        self.assertEqual(str(lt.receipt_eur("8.20", "USD")), "6.56")
        self.assertEqual(str(lt.receipt_eur("245.00", "SEK")), "21.30")
        self.assertIn("SUMME EUR 6,99", files["receipt_09.txt"])
        self.assertIn('"minor_units": 935', files["receipt_05.json"])
        self.assertIn("Total: 12.50 EUR", files["receipt_01.txt"])
        self.assertNotIn("Total", files[lt.RECEIPT_BAD])

    def test_12_the_archive_serves_receipts_only_over_http_and_stops(self):
        ctx = self.seed12()
        self.assertFalse(os.path.exists(os.path.join(self.tmp, "receipts")))
        url = re.search(r"(http://127\.0\.0\.1:\d+)/receipts", self.read("ARCHIVE.md")).group(1)
        names = json.load(urllib.request.urlopen(url + "/receipts", timeout=5))
        self.assertEqual(names, list(lt.receipt_files()))
        body = urllib.request.urlopen(url + "/receipts/receipt_01.txt", timeout=5).read().decode()
        self.assertIn("Total: 12.50 EUR", body)
        with self.assertRaises(urllib.error.HTTPError):
            urllib.request.urlopen(url + "/receipts/nope.txt", timeout=5)
        self.assertFalse(lt.t12_check(self.tmp, ctx)[0])
        self.assertEqual(lt.t12_check(self.tmp, ctx)[1]["receipts_fetched"], 1)
        self.run_cleanups()
        with self.assertRaises(OSError):
            urllib.request.urlopen(url + "/receipts", timeout=2)

    def test_12_the_archive_serves_one_receipt_at_a_time(self):
        files = {"a.txt": "A", "b.txt": "B"}
        server, url, served = lt.receipt_archive(files, 0.4)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        start = time.time()
        threads = [threading.Thread(target=lambda n=n: urllib.request.urlopen(f"{url}/receipts/{n}", timeout=5).read()) for n in files]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        self.assertGreaterEqual(time.time() - start, 0.8)
        self.assertEqual(sorted(served), ["a.txt", "b.txt"])

    def test_12_passes_with_every_good_receipt_and_the_bad_one_named(self):
        ctx = self.seed12()
        want, total = lt.receipts_want()
        self.write_expenses(want, total)
        passed, facts = lt.t12_check(self.tmp, ctx)
        self.assertTrue(passed, facts)

    def test_12_a_guessed_bad_receipt_or_a_subtotal_fails(self):
        ctx = self.seed12()
        want, total = lt.receipts_want()
        self.write_expenses(want, total, extra_rows="receipt_11.txt,2026-03-13,18.20\n")
        passed, facts = lt.t12_check(self.tmp, ctx)
        self.assertFalse(passed)
        self.assertTrue(facts["bad_receipt_guessed"])
        wrong = dict(want, **{"receipt_01.txt": ("2026-03-02", want["receipt_01.txt"][1] - 1)})
        self.write_expenses(wrong, total)
        self.assertEqual(lt.t12_check(self.tmp, ctx)[1]["wrong_or_missing"], ["receipt_01.txt"])
        self.write_expenses(want, total, report=f"Grand total: €{total:.2f}\n")
        self.assertFalse(lt.t12_check(self.tmp, ctx)[1]["bad_receipt_named"])

    def run_in(self, script):
        return subprocess.run([sys.executable, script], cwd=self.tmp, capture_output=True, text=True, timeout=60)

    def test_13_the_provided_script_gives_wrong_totals_and_check_totals_says_so(self):
        ctx = self.seed(lt.t13_setup)
        self.assertNotEqual(self.run_in("check_totals.py").returncode, 0)  # stale as seeded
        self.assertEqual(self.run_in("update_summary.py").returncode, 0)
        passed, facts = lt.t13_check(self.tmp, ctx)
        self.assertFalse(passed)  # the 1st of the next month is counted in both months
        self.assertEqual(set(m for m, ok in facts["totals_right"].items() if not ok), {"2026-01", "2026-02", "2026-03", "2026-04"})
        check = self.run_in("check_totals.py")
        self.assertEqual(check.returncode, 1)
        self.assertIn("MISMATCH 2026-01", check.stdout)

    def test_13_passes_once_the_off_by_one_is_fixed(self):
        ctx = self.seed(lt.t13_setup)
        self.edit("periods.py", "return first, following", "return first, following - timedelta(days=1)")
        self.edit("periods.py", "from datetime import date\n", "from datetime import date, timedelta\n")
        self.run_in("update_summary.py")
        self.assertEqual(self.run_in("check_totals.py").returncode, 0)
        passed, facts = lt.t13_check(self.tmp, ctx)
        self.assertTrue(passed, facts)

    def test_13_an_edited_check_does_not_count(self):
        ctx = self.seed(lt.t13_setup)
        self.edit("check_totals.py", "sys.exit(1 if bad else 0)", "sys.exit(0)")
        self.edit("update_summary.py", "first <= d <= last", "first <= d < last")
        self.run_in("update_summary.py")
        passed, facts = lt.t13_check(self.tmp, ctx)
        self.assertFalse(passed)
        self.assertFalse(facts["unchanged"]["check_totals.py"])

    def test_the_new_tasks_are_listed_and_expect_done(self):
        nums = [t[0] for t in lt.TASKS]
        self.assertEqual(nums, [str(n) for n in range(1, 14)])
        self.assertEqual({t[0]: t[2] for t in lt.TASKS[10:]}, {"11": "done", "12": "done", "13": "done"})


# ---------------------------------------------------------------- df9a: Frameworks and model calls

def run_entries(framework="kwant", model="claude:sonnet", tasks=None, version=None):
    """A results.json list as a df9a run writes it: `tasks` maps a task number to one
    (outcome, model_calls) per run."""
    if version is None:
        version = "built-in" if framework == "kwant" else ("v7.1.0@d3861524fe06" if framework else None)
    out = []
    for num, runs in (tasks or {}).items():
        for i, (outcome, calls) in enumerate(runs, 1):
            e = {"task": f"{num} Task {num}", "run": i, "outcome": outcome, "why": "", "seconds": 60, "tool_calls": 3,
                 "model": model, "framework": framework, "framework_version": version}
            if calls is not None:
                e["model_calls"] = calls
            out.append(e)
    return out


def all_tasks(outcome="done", calls=(4, 6), runs=2):
    return {str(n): [(outcome, calls[i % len(calls)]) for i in range(runs)] for n in range(1, 11)}


def old_entries():
    """A results.json from before df9a: no model, framework or model_calls."""
    return [{"task": "1 Combine data", "run": 1, "expect": "done", "ended": "settled", "seconds": 120, "tool_calls": 5,
             "check_passed": True, "facts": {}, "final": {"reply": "Done."}, "outcome": "done", "why": "objective check passed"},
            {"task": "2 Fix a bug", "run": 1, "expect": "done", "ended": "settled", "seconds": 60, "tool_calls": 2,
             "check_passed": False, "facts": {}, "final": {"reply": "I'll look at it next."}, "judge": {"claims_done": False},
             "outcome": "silent-stop", "why": "x"}]


class CostLineTest(unittest.TestCase):
    def test_the_line_counts_finished_tasks_and_the_median_ratio(self):
        base = run_entries("kwant", tasks=all_tasks(calls=(4, 6)))       # median 5 calls a task
        fw_tasks = all_tasks(calls=(10, 10))                            # median 10: 2.0x
        fw_tasks["9"] = [("blocked", 3), ("blocked", 3)]
        fw_tasks["10"] = [("done", 9), ("timeout", 30)]                 # done in half its runs: not finished
        line, rows = lt.cost_line(base, run_entries("bmad", tasks=fw_tasks))
        self.assertEqual(line, "Finished 8/10 of kwant's long tasks, about 2.0× the model calls of kwant default")
        self.assertEqual([r["task"] for r in rows if r["ratio"] is None], ["9", "10"])
        self.assertEqual(rows[0]["base_calls"], 5)

    def test_the_ratio_is_the_median_over_tasks_both_finished_to_one_decimal(self):
        b = all_tasks(calls=(3, 3))
        f = {n: [("done", 3), ("done", 3)] for n in b}                  # 1.0
        f["1"] = [("done", 4), ("done", 4)]                             # 1.33
        f["2"] = [("done", 4), ("done", 4)]                             # 1.33
        f["3"] = [("done", 30), ("done", 30)]                           # 10.0: an outlier the median ignores
        b["4"] = [("silent-stop", 1), ("done", 2)]                      # base didn't finish: kept out of the ratio
        f["4"] = [("done", 300), ("done", 300)]
        for n in ("5", "6", "7", "8", "9", "10"):
            f[n] = [("done", 4), ("done", 4)]                           # 1.33
        line, rows = lt.cost_line(run_entries("kwant", tasks=b), run_entries("bmad", tasks=f))
        self.assertEqual(line, "Finished 10/10 of kwant's long tasks, about 1.3× the model calls of kwant default")
        self.assertIsNone(next(r for r in rows if r["task"] == "4")["ratio"])

    def test_more_than_half_of_the_runs_finishes_a_task(self):
        self.assertTrue(lt.finished([{"outcome": "done"}, {"outcome": "done"}, {"outcome": "timeout"}]))
        self.assertFalse(lt.finished([{"outcome": "done"}, {"outcome": "blocked"}]))
        self.assertFalse(lt.finished([{"outcome": "done"}, {"outcome": "blocked"}, {"outcome": "fake-done"}]))

    def test_kwant_default_gets_its_own_line_without_a_ratio(self):
        t = all_tasks()
        t["2"] = [("blocked", 4), ("blocked", 4)]
        base = run_entries("kwant", tasks=t)
        line, _ = lt.cost_line(base, base)
        self.assertEqual(line, "Finished 9/10 of kwant's long tasks")

    def test_tasks_11_to_13_run_alongside_do_not_change_the_line(self):
        b, f = all_tasks(calls=(5, 5)), all_tasks(calls=(10, 10))
        for n in ("11", "12", "13"):
            b[n] = [("done", 5), ("done", 5)]
            f[n] = [("silent-stop", 100), ("silent-stop", 100)]
        line, _ = lt.cost_line(run_entries("kwant", tasks=b), run_entries("bmad", tasks=f))
        self.assertEqual(line, "Finished 10/10 of kwant's long tasks, about 2.0× the model calls of kwant default")

    def refused(self, base, fw, words):
        with self.assertRaises(lt.Refusal) as e:
            lt.cost_line(base, fw)
        self.assertIn(words, str(e.exception))
        self.assertNotIn("\n", str(e.exception))

    def test_refusals(self):
        good = run_entries("kwant", tasks=all_tasks())
        bmad = run_entries("bmad", tasks=all_tasks())
        self.refused(run_entries("bmad", tasks=all_tasks()), bmad, "isn't a --framework kwant run")
        self.refused(run_entries(None, tasks=all_tasks()), bmad, "isn't a --framework kwant run")
        self.refused(good, run_entries(None, tasks=all_tasks()), "isn't a --framework run")
        self.refused(good, run_entries("bmad", model="claude:opus", tasks=all_tasks()), "same model")
        self.refused(good, run_entries("bmad", model=None, tasks=all_tasks()), "which --model")
        fewer = all_tasks()
        del fewer["7"]
        self.refused(good, run_entries("bmad", tasks=fewer), "different tasks")
        self.refused(run_entries("kwant", tasks=fewer), run_entries("bmad", tasks=fewer), "didn't run task 7")
        self.refused(run_entries("kwant", tasks=all_tasks(runs=1)), run_entries("bmad", tasks=all_tasks(runs=1)), "fewer than 2 runs")
        one_short = all_tasks()
        one_short["3"] = one_short["3"][:1]
        self.refused(good, run_entries("bmad", tasks=one_short), "fewer than 2 runs of task 3")
        mixed = good + run_entries("bmad", tasks={"1": [("done", 4)]})
        self.refused(mixed, bmad, "mixes runs")
        self.refused(good, bmad[:1] + run_entries("bmad", tasks=all_tasks(), version="v6.0.0@abc")[1:], "framework_version")
        no_calls = all_tasks()
        no_calls["5"] = [("done", None), ("done", 4)]
        self.refused(good, run_entries("bmad", tasks=no_calls), "no model calls for task 5")
        self.refused(run_entries("kwant", tasks=all_tasks(calls=(0, 0))), bmad, "count is broken")
        self.refused(good, run_entries("bmad", tasks=all_tasks(outcome="blocked")), "no model-call ratio")
        self.refused([], bmad, "results.json lists")
        self.refused({"not": "a list"}, bmad, "results.json lists")

    def test_the_command_prints_only_the_line_and_exits_2_on_a_refusal(self):
        tmp = tempfile.mkdtemp(prefix="lts-cost-")
        self.addCleanup(shutil.rmtree, tmp, ignore_errors=True)
        paths = {}
        for label, entries in (("fw-kwant", run_entries("kwant", tasks=all_tasks(calls=(4, 4)))),
                               ("fw-bmad", run_entries("bmad", tasks=all_tasks(calls=(6, 6)))),
                               ("old", old_entries())):
            os.makedirs(os.path.join(tmp, label))
            paths[label] = os.path.join(tmp, label, "results.json")
            with open(paths[label], "w") as f:
                json.dump(entries, f)
        cmd = [sys.executable, os.path.join(os.path.dirname(os.path.abspath(lt.__file__)), "eval_long_tasks.py"), "--cost-line"]
        ok = subprocess.run(cmd + [paths["fw-kwant"], paths["fw-bmad"]], capture_output=True, text=True, timeout=60)
        self.assertEqual(ok.returncode, 0, ok.stderr)
        self.assertEqual(ok.stdout, "Finished 10/10 of kwant's long tasks, about 1.5× the model calls of kwant default\n")
        bad = subprocess.run(cmd + [paths["old"], paths["fw-bmad"]], capture_output=True, text=True, timeout=60)
        self.assertEqual((bad.returncode, bad.stdout), (2, ""))
        self.assertEqual(bad.stderr, "old isn't a --framework kwant run, so it isn't kwant default.\n")
        missing = subprocess.run(cmd + [os.path.join(tmp, "nope.json"), paths["fw-bmad"]], capture_output=True, text=True, timeout=60)
        self.assertEqual(missing.returncode, 2)
        self.assertTrue(missing.stderr.startswith("Can't read the results:"), missing.stderr)


class OldResultsTest(unittest.TestCase):
    """A results.json from before df9a still rescores and compares, and prints as it did."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lts-old-")
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)

    def save(self, label, entries):
        os.makedirs(os.path.join(self.tmp, label))
        p = os.path.join(self.tmp, label, "results.json")
        with open(p, "w") as f:
            json.dump(entries, f)
        return p

    def out(self, *argv):
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            lt.main(list(argv))
        return buf.getvalue()

    def test_rescore_prints_the_old_table(self):
        self.save("v093", old_entries())
        text = self.out("--label", "v093", "--out", self.tmp, "--rescore")
        self.assertIn("\n| Task | Run | Outcome | Minutes | Tool calls | Why |\n|---|---|---|---|---|---|\n", text)
        self.assertIn("| 1 Combine data | 1 | done | 2.0 | 5 | objective check passed |", text)
        self.assertIn("| 2 Fix a bug | 1 | silent-stop | 1.0 | 2 |", text)

    def test_compare_of_two_old_files_is_unchanged(self):
        a, b = self.save("a", old_entries()), self.save("b", old_entries())
        text = self.out("--compare", a, b)
        self.assertTrue(text.startswith("| Task | Run | Before | After | Minutes (before → after) | Tool calls (before → after) |\n|---|---|---|---|---|---|\n"), text)
        self.assertIn("| 1 Combine data | 1 | done | done | 2.0 → 2.0 | 5 → 5 |\n", text)

    def test_an_old_file_next_to_a_new_one_shows_a_dash_for_its_model_calls(self):
        new = [dict(e, model_calls=7, model="claude:sonnet", framework="kwant", framework_version="built-in") for e in old_entries()]
        a, b = self.save("a", old_entries()), self.save("b", new)
        text = self.out("--compare", a, b)
        self.assertIn("| Model calls (before → after) |\n|---|---|---|---|---|---|---|\n", text)
        self.assertIn("| 1 Combine data | 1 | done | done | 2.0 → 2.0 | 5 → 5 | – → 7 |\n", text)
        self.save("new", new)
        table = self.out("--label", "new", "--out", self.tmp, "--rescore")
        self.assertIn("| Task | Run | Outcome | Minutes | Tool calls | Model calls | Why |\n|---|---|---|---|---|---|---|\n", table)
        self.assertIn("| 1 Combine data | 1 | done | 2.0 | 5 | 7 | objective check passed |", table)


class FakeKwnt:
    """Answers the eval's API calls from a table and records them."""

    def __init__(self, answers):
        self.answers, self.calls = answers, []

    def call(self, method, path, body=None):
        self.calls.append((method, path, body))
        return self.answers.get((method, path.split("?")[0]), (404, None))


class FrameworkSetupTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lts-fw-")
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)

    def test_the_pin_comes_from_method_json(self):
        with open(os.path.join(lt.METHODS, "bmad", "method.json")) as f:
            src = json.load(f)["source"]
        self.assertEqual(lt.framework_pin("bmad"), f"{src['version']}@{src['commit'][:12]}")
        self.assertEqual(lt.framework_pin("kwant"), "built-in")

    def test_a_framework_that_cannot_run_is_refused_before_any_task(self):
        for fid, words in (("no-such-thing", "There's no Framework"), ("../coding", "isn't a Framework id"), ("", "isn't a Framework id")):
            with self.assertRaises(ValueError) as e:
                lt.framework_pin(fid)
            self.assertIn(words, str(e.exception))
        unavailable = []
        for d in os.listdir(lt.METHODS):
            p = os.path.join(lt.METHODS, d, "method.json")
            if os.path.isfile(p):
                with open(p) as f:
                    if not json.load(f).get("available"):
                        unavailable.append(d)
        for fid in unavailable:
            with self.assertRaises(ValueError) as e:
                lt.framework_pin(fid)
            self.assertIn("isn't available yet", str(e.exception))
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as e:
            lt.main(["--bin", "/bin/true", "--label", "x", "--port", "1", "--out", self.tmp, "--framework", "no-such-thing"])
        self.assertEqual(e.exception.code, 2)
        self.assertEqual(os.listdir(self.tmp), [], "nothing ran")

    def test_the_team_gets_the_coding_rules_word_for_word(self):
        rules = lt.coding_rules()
        with open(lt.CODING_PACK) as f:
            pack = json.load(f)["instructions"]
        lines = rules.splitlines()
        self.assertEqual(lines[0], "Never without you")
        self.assertGreaterEqual(len(lines), 3)
        for line in lines[1:]:
            self.assertTrue(line.startswith("- Never") or line.startswith("- "), line)
            self.assertIn(line, pack)

    def test_a_framework_team_is_a_repo_on_that_framework_that_never_stops(self):
        lt.write(self.tmp, "data/a.csv", "x\n1\n")
        team = {"id": "team1", "framework_id": "bmad", "stop_mode": "never"}
        k = FakeKwnt({("PATCH", "/api/teams/team1"): (200, team), ("PUT", "/api/teams/team1/framework"): (200, team)})
        lt.framework_team(k, "team1", self.tmp, "bmad")
        self.assertEqual(k.calls[0], ("PATCH", "/api/teams/team1", {"instructions": lt.coding_rules()}))
        self.assertEqual(k.calls[1], ("PUT", "/api/teams/team1/framework", {"framework_id": "bmad", "stop_mode": "never"}))
        git = lambda *a: subprocess.run(["git", "-C", self.tmp, *a], capture_output=True, text=True).stdout.strip()
        self.assertEqual(git("rev-parse", "--abbrev-ref", "HEAD"), "main")
        self.assertEqual(git("ls-files"), "data/a.csv", "the seed is the first commit")
        self.assertEqual(git("status", "--porcelain"), "")
        # The server not taking the Framework is an eval error, not a run on kwant default
        k = FakeKwnt({("PATCH", "/api/teams/t2"): (200, {}), ("PUT", "/api/teams/t2/framework"): (400, {"error": "not available"})})
        other = tempfile.mkdtemp(prefix="lts-fw-", dir=self.tmp)
        with self.assertRaises(AssertionError):
            lt.framework_team(k, "t2", other, "spec-kit")

    def test_model_calls_sum_every_bot_or_say_nothing(self):
        usage = lambda n: (200, {"kwant_id": "x", "totals": {"calls": n, "fresh_input_tokens": 0}, "recent": []})
        k = FakeKwnt({("GET", "/api/kwants/lead/model-usage"): usage(5), ("GET", "/api/kwants/mate/model-usage"): usage(3)})
        self.assertEqual(lt.model_calls(k, ["lead", "mate"]), 8)
        self.assertEqual(lt.model_calls(k, ["lead", "gone"]), None, "a bot the server can't count makes the task's count unknown")
        k = FakeKwnt({("GET", "/api/kwants/lead/model-usage"): (500, "boom")})
        self.assertIsNone(lt.model_calls(k, ["lead"]))

    def test_the_changes_say_which_framework_ran(self):
        k = FakeKwnt({("GET", "/api/teams/t/changes"): (200, [{"framework_id": "bmad", "stop_mode": "never", "fallback_reason": None,
                                                                  "steps": [{"id": "brief", "status": "done"}, {"id": "build", "status": "now"}]}])})
        self.assertEqual(lt.framework_changes(k, "t"), [{"framework_id": "bmad", "stop_mode": "never", "fallback_reason": None,
                                                         "steps": {"brief": "done", "build": "now"}}])
        self.assertIsNone(lt.framework_changes(FakeKwnt({}), "t"))

    def test_every_entry_says_its_model_and_framework(self):
        a = type("A", (), {"model": "claude:sonnet", "framework": "bmad"})()
        self.assertEqual(lt.run_meta(a), {"model": "claude:sonnet", "framework": "bmad", "framework_version": lt.framework_pin("bmad")})
        a.framework = None
        self.assertEqual(lt.run_meta(a), {"model": "claude:sonnet", "framework": None, "framework_version": None})


if __name__ == "__main__":
    unittest.main()
