"""Tests for scripts/windows_paths.py, the gate that keeps windows.yml off pull requests that can't affect Windows
(kwant Lane ln4). Standard library only; they run in ci.yml's `site` job (unittest discover -s scripts).

- listed build/packaging/workflow paths turn Windows on; docs, frontend and site paths don't;
- a changed .rs file under src/ or tests/ turns Windows on only when its text at the head has platform code, so a
  NEW file with cfg(windows) counts the day it's added, and a deleted .rs file counts because it can't be read;
- the installer turns on only for apps/mac/, the Windows packaging, the crate's build files and the workflows;
- windows.yml keeps the job names "rust (windows)" and "app (windows installer)", gates them on the `changes` job,
  always runs on non-PR events and win-*/release-* heads, and never uses continue-on-error.
"""
import io
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout, redirect_stderr
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import windows_paths as wp  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = ROOT / ".github" / "workflows" / "windows.yml"


class Scratch:
    """A scratch checkout with the given files, for the content scan."""

    def __init__(self, files):
        self.files = files

    def __enter__(self):
        self.dir = tempfile.TemporaryDirectory()
        root = Path(self.dir.name)
        for rel, text in self.files.items():
            (root / rel).parent.mkdir(parents=True, exist_ok=True)
            (root / rel).write_text(text)
        return root

    def __exit__(self, *exc):
        self.dir.cleanup()


class Paths(unittest.TestCase):
    TABLE = [
        # (path, windows, installer)
        ("Cargo.toml", True, True),
        ("Cargo.lock", True, True),
        ("build.rs", True, True),
        ("rust-toolchain.toml", True, True),
        (".cargo/config.toml", True, True),
        (".github/workflows/windows.yml", True, True),
        (".github/workflows/windows-release.yml", True, True),
        ("scripts/windows_paths.py", True, True),
        ("packaging/winget/kwant.yaml", True, True),
        ("packaging/scoop/kwant.json", True, True),
        ("tests/shell_tool_test.rs", True, False),
        ("src/server/dev/floor.rs", True, False),
        ("src/server/gitfile.rs", True, False),
        ("apps/mac/src/nudge_windows.rs", False, True),
        ("apps/mac/tauri.windows.conf.json", False, True),
        ("apps/mac/Cargo.lock", False, True),
        # never Windows
        ("docs/mission-control.md", False, False),
        ("frontend/src/App.tsx", False, False),
        ("frontend/package-lock.json", False, False),
        ("site/index.html", False, False),
        ("CHANGELOG.md", False, False),
        ("README.md", False, False),
        (".github/workflows/ci.yml", False, False),
        (".github/workflows/mac.yml", False, False),
        ("packaging/homebrew/kwant.rb", False, False),
        ("scripts/perf_budget.py", False, False),
        # look-alikes of listed files are not those files
        ("Cargo.toml.orig", False, False),
        ("docs/Cargo.toml", False, False),
        ("src/server/dev/git.rs.md", False, False),
    ]

    def test_the_path_table(self):
        with Scratch({}) as root:
            for path, windows, installer in self.TABLE:
                with self.subTest(path=path):
                    w, i, _ = wp.classify([path], root)
                    self.assertEqual((w, i), (windows, installer))

    def test_no_paths_and_blank_lines_run_nothing(self):
        self.assertEqual(wp.classify([], ROOT)[:2], (False, False))
        self.assertEqual(wp.classify(["", "  "], ROOT)[:2], (False, False))

    def test_one_windows_path_among_many_turns_it_on(self):
        with Scratch({}) as root:
            w, i, reasons = wp.classify(["docs/a.md", "frontend/src/x.ts", "Cargo.lock"], root)
        self.assertEqual((w, i), (True, True))
        self.assertEqual({p for p, _, _ in reasons}, {"Cargo.lock"})


class ContentScan(unittest.TestCase):
    def test_a_new_file_with_cfg_windows_counts(self):
        with Scratch({"src/brand_new.rs": "#[cfg(windows)]\nfn f() {}\n"}) as root:
            w, i, reasons = wp.classify(["src/brand_new.rs"], root)
        self.assertEqual((w, i), (True, False))
        self.assertIn("cfg(windows", reasons[0][2])

    def test_every_platform_marker_counts(self):
        for code in ['#[cfg(unix)]', '#[cfg(not(windows))]', '#[cfg( not( unix ) )]', '#[cfg(target_os = "windows")]',
                     '#[cfg(target_os = "macos")]', '#[cfg(target_family = "unix")]',
                     '#[cfg(all(unix, test))]', '#[cfg(any(windows, target_os = "macos"))]', 'if cfg!(windows) {',
                     '#[cfg_attr(windows, ignore)]',
                     'use std::os::unix::fs::PermissionsExt;', 'std::os::windows::process::CommandExt',
                     'unsafe { libc::kill(pid, 9) }', 'windows_sys::Win32::Foundation::HANDLE']:
            with self.subTest(code=code), Scratch({"tests/x_test.rs": f"fn a() {{}}\n{code}\n"}) as root:
                self.assertTrue(wp.classify(["tests/x_test.rs"], root)[0])

    def test_plain_rust_without_platform_code_does_not_count(self):
        text = ('//! windows, unix: words in a comment are not cfg\nfn win() { let unix_time = 1; let _ = "cfg"; }\n'
                '#[cfg(test)]\nmod tests { #[test] fn windows_like_name() {} }\n#[cfg(feature = "unixy")]\nfn x() {}\n')
        with Scratch({"src/plain.rs": text, "tests/plain_test.rs": text}) as root:
            self.assertEqual(wp.classify(["src/plain.rs", "tests/plain_test.rs"], root)[:2], (False, False))

    def test_a_deleted_rust_file_counts_because_it_cannot_be_read(self):
        with Scratch({}) as root:
            w, _, reasons = wp.classify(["src/gone.rs"], root)
        self.assertTrue(w)
        self.assertIn("not at the head", reasons[0][2])

    def test_only_rust_files_in_the_scanned_folders_are_read(self):
        marker = "#[cfg(windows)]\n"
        with Scratch({"docs/x.rs": marker, "src/notes.md": marker, "apps/mac/src/lib.rs": marker}) as root:
            self.assertFalse(wp.classify(["docs/x.rs", "src/notes.md"], root)[0])
            self.assertEqual(wp.classify(["apps/mac/src/lib.rs"], root)[:2], (False, True))
            self.assertFalse(wp.classify(["frontend/src/missing.rs"], root)[0])

    def test_the_real_tree_has_the_known_windows_files(self):
        # Files with cfg(windows) code on main when ln4 was written; each must still count while it has it
        for path in ["src/tools/shell.rs", "src/fsx.rs", "src/helper_process.rs", "src/setup.rs"]:
            with self.subTest(path=path):
                if "windows" in (ROOT / path).read_text():
                    self.assertTrue(wp.classify([path], ROOT)[0])


class Cli(unittest.TestCase):
    def run_cli(self, stdin, *args):
        return subprocess.run([sys.executable, "-I", str(ROOT / "scripts" / "windows_paths.py"), *args],
                              input=stdin, capture_output=True, text=True, check=True)

    def test_prints_github_output_lines(self):
        out = self.run_cli("docs/a.md\nfrontend/src/b.ts\n")
        self.assertEqual(out.stdout, "windows=false\ninstaller=false\n")
        out = self.run_cli("apps/mac/src/main.rs\n")
        self.assertEqual(out.stdout, "windows=false\ninstaller=true\n")

    def test_why_names_the_path_on_stderr_only(self):
        out = self.run_cli("Cargo.lock\n", "--why")
        self.assertEqual(out.stdout, "windows=true\ninstaller=true\n")
        self.assertIn("windows: Cargo.lock: listed (Cargo.lock)", out.stderr)
        self.assertIn("no Windows-relevant path", self.run_cli("docs/a.md\n", "--why").stderr)


class Workflow(unittest.TestCase):
    """windows.yml wires the gate the way ln4 says (read as text: no YAML parser in the standard library)."""

    @classmethod
    def setUpClass(cls):
        cls.text = WORKFLOW.read_text()
        cls.jobs = {}
        current = None
        for line in cls.text.split("\n"):
            if line.startswith("  ") and not line.startswith("   ") and line.rstrip().endswith(":"):
                current = line.strip()[:-1]
                cls.jobs[current] = []
            elif current and (line.startswith("    ") or not line.strip()):
                cls.jobs[current].append(line)
            elif not line.startswith(" "):
                current = None
        cls.jobs = {k: "\n".join(v) for k, v in cls.jobs.items()}

    def test_the_windows_job_names_are_kept(self):
        self.assertIn("    name: rust (windows)\n", self.jobs["rust"] + "\n")
        self.assertIn("    name: app (windows installer)\n", self.jobs["app"] + "\n")

    def test_frontend_does_not_share_a_name_with_ci_ymls_required_frontend_check(self):
        # main's ruleset requires the checks "rust" and "frontend" (ci.yml); a skipped windows.yml job named
        # "frontend" could stand in for a red one
        self.assertNotRegex(self.jobs["frontend"], r"(?m)^    name: frontend$")

    def test_the_jobs_wait_for_the_gate_and_skip_only_when_it_says_false(self):
        # != 'false', not == 'true': if the gate fails its outputs are empty, and everything must run
        frontend = self.jobs["frontend"]
        self.assertIn("needs: changes", frontend)
        self.assertIn("!cancelled() && needs.changes.outputs.full != 'false' && (needs.changes.outputs.windows != "
                      "'false' || needs.changes.outputs.installer != 'false')", frontend)
        for job, output in (("rust", "windows"), ("app", "installer")):
            self.assertIn("needs: [changes, frontend]", self.jobs[job])
            self.assertIn("!cancelled() && needs.frontend.result == 'success' && "
                          f"needs.changes.outputs.{output} != 'false'", self.jobs[job])

    def test_the_gate_gives_all_three_outputs(self):
        for output in ("full", "windows", "installer"):
            self.assertIn(f"{output}: ${{{{ steps.gate.outputs.{output} }}}}", self.jobs["changes"])
        self.assertIn("fetch-depth: 2", self.jobs["changes"])
        self.assertIn("branches: [main, 'win-*']", self.text)

    def test_no_continue_on_error_and_no_retries(self):
        self.assertNotIn("continue-on-error", self.text)


class GateStep(unittest.TestCase):
    """Runs windows.yml's own gate step in a scratch repo whose HEAD^1..HEAD is the pull request's change."""

    BASE = {"Cargo.toml": "[package]\n", "packaging/scoop/kwnt.json": "{}\n", "docs/a.md": "a\n",
            "src/plain.rs": "fn a() {}\n", "src/ünix.rs": "fn b() {}\n", "README.md": "r\n"}

    @classmethod
    def setUpClass(cls):
        step = WORKFLOW.read_text().split("        id: gate\n", 1)[1].split("        run: |\n", 1)[1]
        lines = []
        for line in step.split("\n"):
            if line.strip() and not line.startswith(" " * 10):
                break
            lines.append(line[10:])
        cls.script = "\n".join(lines)

    def gate(self, change, head_ref="lin-x", event="pull_request"):
        """The step's outputs after `change(repo)` is committed on top of BASE."""
        with tempfile.TemporaryDirectory() as tmp:
            repo, temp = Path(tmp) / "repo", Path(tmp) / "temp"
            temp.mkdir()
            for path, text in self.BASE.items():
                (repo / path).parent.mkdir(parents=True, exist_ok=True)
                (repo / path).write_text(text)
            (repo / "scripts").mkdir()
            for name in ("ci_changes.py", "windows_paths.py"):
                shutil.copy(ROOT / "scripts" / name, repo / "scripts" / name)
            env = {"PATH": os.environ["PATH"], "HOME": tmp, "GIT_CONFIG_NOSYSTEM": "1", "LC_ALL": "C.UTF-8",
                   "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t", "GIT_COMMITTER_NAME": "t",
                   "GIT_COMMITTER_EMAIL": "t@t", "GITHUB_EVENT_NAME": event, "HEAD_REF": head_ref,
                   "RUNNER_TEMP": str(temp), "GITHUB_OUTPUT": str(temp / "out"),
                   "GITHUB_STEP_SUMMARY": str(temp / "summary")}

            def run(*cmd):
                done = subprocess.run(cmd, cwd=repo, env=env, capture_output=True, text=True)
                self.assertEqual(done.returncode, 0, done.stderr)

            run("git", "init", "-q")
            run("git", "add", "-A")
            run("git", "commit", "-qm", "base")
            change(repo)
            run("git", "add", "-A")
            run("git", "commit", "-qm", "change", "--allow-empty")
            run("bash", "-e", "-c", self.script)
            out = dict(line.split("=", 1) for line in (temp / "out").read_text().splitlines())
            return tuple(out[k] == "true" for k in ("full", "windows", "installer"))

    @staticmethod
    def write(path, text="changed\n"):
        return lambda repo: (repo / path).write_text(text)

    @staticmethod
    def move(old, new):
        return lambda repo: (repo / old).rename(repo / new)

    def test_what_each_kind_of_pull_request_runs(self):
        for name, change, want in [
            ("plain Rust", self.write("src/plain.rs"), (True, False, False)),
            ("Windows Rust", self.write("src/plain.rs", "#[cfg(windows)]\nfn a() {}\n"), (True, True, False)),
            ("the build", self.write("Cargo.toml"), (True, True, True)),
            ("docs only", self.write("docs/a.md"), (False, False, False)),
            ("README, which a Rust test reads", self.write("README.md"), (True, False, False)),
        ]:
            with self.subTest(name):
                self.assertEqual(self.gate(change), want)

    def test_a_red_proof_is_not_full_even_when_it_touches_the_build(self):
        self.assertFalse(self.gate(self.write("Cargo.toml"), head_ref="lin-x-red")[0])

    def test_everything_runs_off_the_pr_path_and_for_release_and_win_heads(self):
        docs = self.write("docs/a.md")
        for event, head_ref in [("push", ""), ("workflow_dispatch", ""), ("pull_request", "release-0.12.15"),
                                ("pull_request", "win-lin-x")]:
            with self.subTest(event=event, head_ref=head_ref):
                self.assertEqual(self.gate(docs, head_ref, event), (True, True, True))

    def test_moving_a_windows_file_away_still_counts(self):
        # With git's rename detection only the new path is listed, and docs/ says nothing about Windows (F1)
        self.assertEqual(self.gate(self.move("packaging/scoop/kwnt.json", "docs/kwnt.json")), (True, True, True))
        self.assertEqual(self.gate(self.move("Cargo.toml", "docs/Cargo.toml")), (True, True, True))

    def test_a_non_ascii_name_is_read_not_guessed(self):
        # A quoted path can't be opened, so it would count as deleted (F2)
        self.assertEqual(self.gate(self.write("src/ünix.rs")), (True, False, False))


if __name__ == "__main__":
    unittest.main()
