"""Tests for scripts/ci_changes.py and the job conditions that read it (ci-queue-relief)."""
import io
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import ci_changes  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
WF = ROOT / ".github" / "workflows"


def run(head_ref, paths):
    buf = io.StringIO()
    with mock.patch.object(sys, "stdin", io.StringIO("\n".join(paths) + "\n")), redirect_stdout(buf):
        ci_changes.main(["--head-ref", head_ref])
    return dict(line.split("=", 1) for line in buf.getvalue().split())


def jobs(name):
    """{job id: {"if": ..., "needs": ...}} from a workflow's top-level job keys (no YAML library on the runner's python)."""
    text = (WF / name).read_text().split("\njobs:\n", 1)[1]
    out = {}
    for m in re.finditer(r"^  ([\w-]+):\n(.*?)(?=^  [\w-]+:\n|\Z)", text, re.S | re.M):
        out[m.group(1)] = {k: v.strip() for k, v in re.findall(r"^    (if|needs): (.*)$", m.group(2), re.M)}
    return out


class RedProof(unittest.TestCase):
    def test_red_proof_branch_names(self):
        for ref in ("pixel-errors-once-pixel-red", "lin-octal-escapes-red-proof", "kit-guard-redproof"):
            self.assertTrue(ci_changes.is_red_proof(ref), ref)

    def test_other_branch_names(self):
        for ref in ("", "main", "lin-ci-queue-relief", "red", "fix-red-button", "credit-redproofing", "lin-red-proof-x"):
            self.assertFalse(ci_changes.is_red_proof(ref), ref)


class DocsOnly(unittest.TestCase):
    def test_site_blog_markdown_and_media(self):
        paths = ["site/index.html", "site/assets/media/clip.webm", "site/blog/x.html", "blog/post.md", "docs/approvals.md",
                 "docs/teams-api.md", "docs/img/shot.png"]
        self.assertTrue(ci_changes.is_docs_only(paths))

    def test_files_a_build_or_test_reads_are_not_docs(self):
        for p in ("CHANGELOG.md", "README.md", "docs/dev-mode.md", "docs/manual/start.md", "src/quizmaster/skill.md", "packs/coding/README.md",
                  "tests/fixtures/letters/letter-page2.png", "frontend/public/login-hero.png",
                  "site/oauth/client.json", "site-src/x.md", ".github/workflows/ci.yml", "scripts/README.md"):
            self.assertFalse(ci_changes.is_docs_only([p]), p)

    def test_one_code_file_makes_it_a_full_run(self):
        self.assertFalse(ci_changes.is_docs_only(["site/index.html", "src/main.rs"]))

    def test_no_paths_runs_everything(self):
        self.assertFalse(ci_changes.is_docs_only([]))
        self.assertFalse(ci_changes.is_docs_only(["", "  "]))


class Outputs(unittest.TestCase):
    def test_ordinary_pr_is_full(self):
        self.assertEqual(run("lin-x", ["src/main.rs"]), {"red_proof": "false", "docs_only": "false", "full": "true"})

    def test_red_proof(self):
        self.assertEqual(run("lin-x-red", ["src/main.rs"]), {"red_proof": "true", "docs_only": "false", "full": "false"})

    def test_site_only(self):
        self.assertEqual(run("kit-site-clips", ["site/index.html"]),
                         {"red_proof": "false", "docs_only": "true", "full": "false"})


class Workflows(unittest.TestCase):
    """The skips fail open: each one tests the output against the value that skips, so an empty output runs."""

    def test_ci_rust_and_frontend_still_run_for_red_proofs(self):
        ci = jobs("ci.yml")
        self.assertNotIn("if", ci["frontend"])
        self.assertIn("needs.changes.outputs.docs_only != 'true'", ci["rust"]["if"])
        self.assertNotIn("red_proof", ci["rust"]["if"])

    def test_ci_heavy_jobs_skip_unless_full(self):
        ci = jobs("ci.yml")
        for name in ("docker-tests", "fresh-machine", "perf-release", "ui-perf"):
            cond = ci[name]["if"]
            self.assertIn("needs.changes.outputs.full != 'false'", cond, name)
            self.assertIn("!cancelled()", cond, name)
            self.assertIn("needs.frontend.result == 'success'", cond, name)
        self.assertIn("needs.changes.outputs.red_proof != 'true'", ci["web-stage"]["if"])
        self.assertNotIn("if", ci["site"])

    def test_windows_and_mac_local_skip_through_their_first_job(self):
        win = jobs("windows.yml")
        self.assertIn("needs.changes.outputs.full != 'false'", win["frontend"]["if"])
        for name in ("rust", "app"):
            self.assertEqual(win[name]["needs"], "[changes, frontend]", name)
            self.assertIn("needs.frontend.result == 'success'", win[name]["if"], name)
        mac_local = jobs("mac-local.yml")
        self.assertIn("-red-proof", mac_local["frontend"]["if"])
        self.assertEqual(mac_local["mac-local"]["needs"], "frontend")

    def test_kwnt_linux_skips_red_proofs_only_on_pull_requests(self):
        cond = jobs("kwnt-linux.yml")["binary"]["if"]
        self.assertIn("github.event_name != 'pull_request'", cond)
        self.assertIn("-redproof", cond)


class CiGateStep(unittest.TestCase):
    """Runs ci.yml's own `changes` step in a scratch repo whose HEAD^1..HEAD is the pull request's change."""

    BASE = {"src/quizmaster/skill.md": "a skill the binary includes\n", "docs/a.md": "a\n"}

    @classmethod
    def setUpClass(cls):
        job = (WF / "ci.yml").read_text().split("\n  changes:\n", 1)[1]
        block = job.split("      - id: c\n", 1)[1].split("        run: |\n", 1)[1]
        lines = []
        for line in block.split("\n"):
            if line.strip() and not line.startswith(" " * 10):
                break
            lines.append(line[10:])
        cls.script = "\n".join(lines)

    def gate(self, change):
        """The step's outputs after `change(repo)` is committed on top of BASE."""
        with tempfile.TemporaryDirectory() as tmp:
            repo, out = pathlib.Path(tmp) / "repo", pathlib.Path(tmp) / "out"
            for path, text in self.BASE.items():
                (repo / path).parent.mkdir(parents=True, exist_ok=True)
                (repo / path).write_text(text)
            (repo / "scripts").mkdir()
            shutil.copy(ROOT / "scripts" / "ci_changes.py", repo / "scripts" / "ci_changes.py")
            env = {"PATH": os.environ["PATH"], "HOME": tmp, "GIT_CONFIG_NOSYSTEM": "1", "LC_ALL": "C.UTF-8",
                   "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t", "GIT_COMMITTER_NAME": "t",
                   "GIT_COMMITTER_EMAIL": "t@t", "GITHUB_EVENT_NAME": "pull_request", "HEAD_REF": "lin-x",
                   "GITHUB_OUTPUT": str(out)}

            def run(*cmd):
                done = subprocess.run(cmd, cwd=repo, env=env, capture_output=True, text=True)
                self.assertEqual(done.returncode, 0, done.stderr)

            run("git", "init", "-q")
            run("git", "add", "-A")
            run("git", "commit", "-qm", "base")
            change(repo)
            run("git", "add", "-A")
            run("git", "commit", "-qm", "change")
            run("bash", "-e", "-c", self.script)
            return dict(line.split("=", 1) for line in out.read_text().splitlines())

    def test_a_docs_edit_is_docs_only(self):
        out = self.gate(lambda repo: (repo / "docs/a.md").write_text("b\n"))
        self.assertEqual(out, {"red_proof": "false", "docs_only": "true", "full": "false"})

    def test_a_file_rust_reads_moved_into_docs_is_not_docs_only(self):
        # With git's rename detection only docs/skill.md is listed, and the required rust check would be skipped
        out = self.gate(lambda repo: (repo / "src/quizmaster/skill.md").rename(repo / "docs/skill.md"))
        self.assertEqual(out, {"red_proof": "false", "docs_only": "false", "full": "true"})


if __name__ == "__main__":
    unittest.main()
