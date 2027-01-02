"""Tests for scripts/ci_changes.py and the job conditions that read it (ci-queue-relief, backend-prs-skip-screen-tests)."""
import io
import itertools
import json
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


# The page checks' parts (page-tests-in-two-jobs): `frontend` is green only when these are
SCREEN_JOBS = ("frontend-tests", "guest-page")
PARTS = ("frontend-build",) + SCREEN_JOBS


def job_text(name):
    """One job of ci.yml, from the line under its key to the next job."""
    text = re.sub(r"^  #.*\n", "", (WF / "ci.yml").read_text().split("\njobs:\n", 1)[1], flags=re.M)
    return re.search(rf"^  {name}:\n(.*?)(?=^  [\w-]+:\n|\Z)", text, re.S | re.M)[1]


def job_steps(name):
    """{step name, or its `run:`/`uses:` line: its text} for one job of ci.yml."""
    return {part.split("\n", 1)[0]: part for part in re.split(r"^      - (?:name: )?", job_text(name), flags=re.M)[1:]}


def run_block(step):
    """The script of a step's `run: |`."""
    lines = []
    for line in step.split("        run: |\n", 1)[1].split("\n"):
        if line.strip() and not line.startswith(" " * 10):
            break
        lines.append(line[10:])
    return "\n".join(lines)


def needs(job):
    return [n.strip() for n in job.get("needs", "").strip("[]").split(",") if n.strip()]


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
        self.assertEqual(run("lin-x", ["src/main.rs"]), {"red_proof": "false", "docs_only": "false", "full": "true", "screen_tests": "false"})

    def test_red_proof(self):
        self.assertEqual(run("lin-x-red", ["src/main.rs"]), {"red_proof": "true", "docs_only": "false", "full": "false", "screen_tests": "false"})

    def test_site_only(self):
        self.assertEqual(run("kit-site-clips", ["site/index.html"]),
                         {"red_proof": "false", "docs_only": "true", "full": "false", "screen_tests": "false"})


class ScreenTests(unittest.TestCase):
    """screen_tests=false only when every changed path is known not to reach the screen tests."""

    def screen_tests(self, head_ref, *paths):
        return run(head_ref, paths)["screen_tests"]

    def test_backend_only(self):
        self.assertEqual(self.screen_tests("lin-x", "src/life/mod.rs", "tests/delegation_test.rs", "Cargo.lock",
                                           "changelog.d/1-x.md", "packs/coding/pack.json", "docker/kwnt.Dockerfile"), "false")

    def test_frontend(self):
        for p in ("frontend/src/App.tsx", "frontend/tests/pwa.test.mjs", "frontend/package-lock.json", "frontend/README.md"):
            self.assertEqual(self.screen_tests("pixel-x", "src/main.rs", p), "true", p)

    def test_an_outside_file_the_tests_read(self):
        for p in ("src/pocket/made/versions.rs", "src/teams/presets.json", "tests/fixtures/tool_words.json",
                  "site/docs/phone.html", "apps/mac/loading/places.html", "CHANGELOG.md"):
            self.assertEqual(self.screen_tests("lin-x", "src/main.rs", p), "true", p)

    def test_ci_itself(self):
        for p in (".github/workflows/ci.yml", ".github/workflows/mac.yml", "scripts/ci_changes.py"):
            self.assertEqual(self.screen_tests("lin-x", p), "true", p)

    def test_red_proofs_follow_the_paths(self):
        self.assertEqual(self.screen_tests("lin-x-red", "tests/delegation_test.rs"), "false")
        self.assertEqual(self.screen_tests("pixel-x-red", "frontend/tests/pwa.test.mjs"), "true")

    def test_release_and_batch_branches_run_everything(self):
        for ref in ("release-0.12.35", "rel01235-batch-1", "rel01236-batch-12"):
            self.assertEqual(self.screen_tests(ref, "src/main.rs"), "true", ref)
        self.assertEqual(self.screen_tests("lin-release-gate", "src/main.rs"), "false")

    def test_cannot_tell_runs_everything(self):
        self.assertEqual(self.screen_tests("lin-x"), "true")
        self.assertEqual(self.screen_tests("", "src/main.rs"), "true")
        for p in ("package.json", ".browserslistrc", "newfolder/x.rs", "\"src/odd\\tname.rs\""):
            self.assertEqual(self.screen_tests("lin-x", "src/main.rs", p), "true", p)


FRONTEND = ROOT / "frontend"
# Reads site/ to serve it, and CI doesn't run it (test_the_skipped_script_is_not_run_in_ci)
NOT_IN_CI = FRONTEND / "guest/e2e/tg-apps.mjs"
QUOTED = re.compile(r"""(['"`])((?:(?!\1)[^\\\n])+)\1""")
JOINED = re.compile(r"""\b(?:join|resolve)\(([^\n]*?)((?:,\s*['"][^'"\n]*['"])+)\s*\)""")
# One argument of join(): 'a', or one folder with a changing end such as `.page-${process.pid}`
PIECES = r"""((?:,\s*(?:['"][^'"\n]*['"]|`[\w.-]*\w[\w.-]*\$\{[\w.]+\}`))+)"""
# const here = path.dirname(fileURLToPath(import.meta.url)), and const x = path.join(here, 'a', 'b')
FOLDER = re.compile(r"\b(?:const|let|var)\s+(\w+)\s*=\s*(?:path\.)?(?:dirname\(\s*fileURLToPath\(\s*import\.meta\.url\s*\)\s*\)"
                    r"|(?:join|resolve)\(\s*(\w+)" + PIECES + r"\s*\))\s*(?:;|$)", re.M)
# writeFileSync(path.join(x, 'entry.tsx'), `
WRITTEN = re.compile(r"\bwriteFile(?:Sync)?\(\s*(?:path\.)?(?:join|resolve)\(\s*(\w+)" + PIECES + r"\s*\)\s*,\s*`")
IMPORT = re.compile(r"\b(?:import|from)\s*$")


def outside(target):
    """`target` as a repo path when it exists outside frontend/, else None. The repo root itself is ""."""
    path = pathlib.Path(os.path.normpath(target))
    if path != ROOT and ROOT not in path.parents or path == FRONTEND or FRONTEND in path.parents or not path.exists():
        return None
    rel = "" if path == ROOT else path.relative_to(ROOT).as_posix()
    return rel + "/" if rel and path.is_dir() else rel


def strings(args):
    return [m[1] or m[2] or "" for m in re.finditer(r"""['"]([^'"\n]*)['"]|`([^`\n]*)`""", args)]


def named_folders(file, text):
    """{name: folder} for the constants that hold the file's own folder, or a fixed path from it. A name set twice is left out."""
    names = {}
    for m in FOLDER.finditer(text):
        base = names.get(m[2]) if m[2] else file.parent
        if base and len(re.findall(rf"(?<![\w.$]){m[1]}\s*=(?![=>])", text)) == 1:
            names[m[1]] = pathlib.Path(os.path.normpath(base.joinpath(*strings(m[3] or ""))))
    return names


def template_end(text, i):
    """Where the template literal whose text starts at i ends, with ${ } and the templates inside it; None if it doesn't."""
    inside = ["`"]
    while i < len(text):
        c = text[i]
        if c == "\\":
            i += 1
        elif inside[-1] == "`":
            if c == "`":
                inside.pop()
                if not inside:
                    return i
            elif text.startswith("${", i):
                inside.append("{")
                i += 1
        elif c in "`{":
            inside.append(c)
        elif c == "}":
            inside.pop()
        elif c in "'\"":
            end = re.compile(rf"(?:\\.|[^\\{c}\n])*{c}").match(text, i + 1)
            if not end:
                return None
            i = end.end() - 1
        i += 1
    return None


def written_sources(text, names):
    """(start, end, folder) of each template that is written straight into a file in a named folder."""
    for m in WRITTEN.finditer(text):
        end = template_end(text, m.end())
        if m[1] in names and end:
            yield m.end(), end, names[m[1]].joinpath(*strings(m[2])).parent


def outside_reads(file, text):
    """The repo paths outside frontend/ that one frontend file names, as {path}.

    Seen: a quoted '../' path or import, from the file's folder or (as an existing file) from frontend/, where npm test runs;
    join(x, '..', 'a', 'b'); and a template such as `../../${p}`, which counts every quoted repo path in that file, or the
    folder before the ${ when there is none. Not seen: a path put together in another way. The run on main is for that.

    join() starts from frontend/, or from the file's own folder when it names it (import.meta, or a constant that holds it).
    An import in source the file writes elsewhere (writeFileSync(join(tmp, 'entry.tsx'), `...`)) starts from that folder;
    when the folder isn't known, from the file's own.
    """
    found = set()
    names = named_folders(file, text)
    written = list(written_sources(text, names))
    matches = list(QUOTED.finditer(text))
    quoted = [m[2] for m in matches]
    for m in matches:
        lit = m[2]
        if not lit.startswith(("../", "./../")) and lit != "..":
            continue
        fixed = lit.split("${", 1)[0]
        if fixed != lit:
            fixed = fixed.rpartition("/")[0]
        base = file.parent
        if IMPORT.search(text, max(0, m.start() - 20), m.start()):
            base = next((folder for start, end, folder in written if start <= m.start() < end), base)
        path = outside(base / fixed)
        if path == "" and fixed != lit:
            named = {outside(ROOT / q) for q in quoted if "/" in q and not q.startswith((".", "/"))} - {None, ""}
            found |= named or {""}
        elif path is not None:
            found.add(path)
        elif fixed == lit and (FRONTEND / lit).is_file():
            found.add(outside(FRONTEND / lit))
    for m in JOINED.finditer(text):
        parts = strings(m[2])
        if ".." in parts:
            name = re.search(r"(?<![\w.$])(\w+)\s*$", m[1])
            base = file.parent if "import.meta" in m[1] else names.get(name[1] if name else "", FRONTEND)
            path = outside(base.joinpath(*parts))
            if path is not None:
                found.add(path)
    return found - {None}


def frontend_reads():
    """{repo path outside frontend/: the frontend files that name it}"""
    reads = {}
    for folder, dirs, names in os.walk(FRONTEND):
        dirs[:] = [d for d in dirs if d not in ("node_modules", "dist")]
        for name in names:
            file = pathlib.Path(folder) / name
            if file.suffix in (".mjs", ".js", ".ts", ".mts", ".tsx", ".css", ".html", ".json") and file != NOT_IN_CI:
                for path in outside_reads(file, file.read_text(encoding="utf-8")):
                    reads.setdefault(path, set()).add(file.relative_to(ROOT).as_posix())
    return reads


class ScreenReads(unittest.TestCase):
    """SCREEN_READS can't go stale: every path in frontend/ that leaves it is on the list."""

    @classmethod
    def setUpClass(cls):
        cls.reads = frontend_reads()

    def test_every_outside_path_is_on_the_list(self):
        missing = {p: sorted(by) for p, by in self.reads.items() if not ci_changes.is_screen_read(p)}
        self.assertEqual(missing, {}, "add these to SCREEN_READS in scripts/ci_changes.py")

    def test_the_scan_sees_what_a_traced_run_read(self):
        # Every file outside frontend/ that npm test and the guest page checks opened, traced on Dec 22 2026 (impl.md)
        for path in ("CHANGELOG.md", ".github/workflows/ci.yml", "apps/mac/loading/", "apps/mac/loading/creatures.js",
                     "apps/mac/loading/nudge.html", "apps/mac/loading/places.html", "apps/mac/src/main.rs",
                     "apps/mac/src/switcher.rs", "docs/agents-connect.md", "scripts/release_required_checks.txt",
                     "site/docs/phone.html", "site/tg/index.html", "site/tg/launch.js", "src/db/models.rs",
                     "src/pocket/guest.rs", "src/pocket/made/pocket.css", "src/pocket/made/versions.rs",
                     "src/pocket/queue.rs", "src/server/mcp_oauth.rs", "src/server/profile_turn.rs",
                     "src/teams/presets.json", "tests/fixtures/mention_handles.json", "tests/fixtures/tool_words.json"):
            self.assertIn(path, self.reads)

    def test_the_scan_catches_each_way_of_leaving_frontend(self):
        file = FRONTEND / "tests/new.test.mjs"
        for text, path in (
            ("readFileSync(new URL('../../src/serve.rs', import.meta.url))", "src/serve.rs"),
            ('import x from "../../scripts/perf_budget.json";', "scripts/perf_budget.json"),
            ("readFileSync('../Cargo.toml')", "Cargo.toml"),
            ("path.join(root, '..', 'src', 'serve.rs')", "src/serve.rs"),
            ("join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'proto')", "proto/"),
            ("const rs = (p) => read(new URL(`../../${p}`, import.meta.url)); rs('src/serve.rs')", "src/serve.rs"),
            ("read(new URL(`../../${p}`, import.meta.url))", ""),
            ("read(new URL(`../../docs/${name}.md`, import.meta.url))", "docs/"),
        ):
            self.assertEqual(outside_reads(file, text), {path}, text)
            self.assertFalse(ci_changes.is_screen_read(path), text)
        self.assertEqual(outside_reads(file, "read('../src/App.tsx'); id = '../../etc/passwd'"), set())

    # How Life's browser tests build their page: a temporary folder in frontend/e2e/ and an entry.tsx written into it
    PAGE = """const here = path.dirname(fileURLToPath(import.meta.url));
const front = path.resolve(here, '..');
const root = path.join(front, 'e2e', '.life-x');
fs.writeFileSync(
  path.join(root, 'entry.tsx'),
  `${styles.map((s) => `import '../../src/${s}';`).join('\\n')}
import { TodayPage } from '../../src/life';
`);
"""

    def test_a_page_built_in_a_temporary_folder_stays_in_frontend(self):
        file = FRONTEND / "e2e/new.mjs"
        self.assertEqual(outside_reads(file, self.PAGE), set())
        self.assertEqual(outside_reads(file, self.PAGE.replace("path.", "")), set())
        self.assertEqual(outside_reads(file, self.PAGE.replace("'.life-x'", "`.life-x-${process.pid}`")), set())

    def test_a_real_outside_read_next_to_a_built_page_is_found(self):
        file = FRONTEND / "e2e/new.mjs"
        for text, path in (
            ("readFileSync(new URL('../../src/serve.rs', import.meta.url))", "src/serve.rs"),
            ("import x from '../../src/teams/presets.json';", "src/teams/presets.json"),
            ("const src = `\nimport '../../src/${s}';`;", "src/"),
            ("path.join(here, '..', '..', 'src', 'serve.rs')", "src/serve.rs"),
            ("path.join(front, '..', 'src', 'serve.rs')", "src/serve.rs"),
            ("path.join(root, '..', '..', '..', 'proto')", "proto/"),
            ("path.join(other, '..', 'src', 'serve.rs')", "src/serve.rs"),
            ("fs.writeFileSync(path.join(root, 'b.ts'), `\nimport '../../../src/${s}';`);", "src/"),
            ("fs.writeFileSync(path.join(root, 'b.ts'), `\nimport '../../../proto';`);", "proto/"),
            ("fs.writeFileSync(path.join(root, 'b.ts'), `\n${read('../../src/serve.rs')}\n`);", "src/serve.rs"),
            ("fs.writeFileSync(path.join(tmp, 'b.ts'), `\nimport '../../src/${s}';`);", "src/"),
        ):
            self.assertEqual(outside_reads(file, self.PAGE + text), {path}, text)
        # A folder that isn't known: the file's own is the base again
        self.assertEqual(outside_reads(file, self.PAGE.replace("'.life-x'", "`${name}`")), {"src/", "src/life/"})
        # Set twice, so it may be another folder: frontend/ is the base again
        self.assertEqual(outside_reads(file, "let here = dirname(fileURLToPath(import.meta.url));\nhere = other;\n"
                                             "join(here, '..', 'src', 'serve.rs')"), {"src/serve.rs"})

    def test_the_skipped_script_is_not_run_in_ci(self):
        self.assertTrue(NOT_IN_CI.exists())
        checks = "".join(job_text(name) for name in PARTS + ("frontend",))
        self.assertIn("guest/e2e/csp.mjs", checks)
        self.assertNotIn(NOT_IN_CI.name, checks)


class Workflows(unittest.TestCase):
    """The skips fail open: each one tests the output against the value that skips, so an empty output runs."""

    def test_ci_rust_and_frontend_still_run_for_red_proofs(self):
        ci = jobs("ci.yml")
        # The build needs nothing; the rest of the page checks wait for `changes` but run even when it fails
        self.assertEqual(ci["frontend-build"], {})
        screen = {"needs": "changes", "if": "${{ !cancelled() && needs.changes.outputs.screen_tests != 'false' }}"}
        for name in SCREEN_JOBS:
            self.assertEqual(ci[name], screen, name)
        self.assertEqual(ci["frontend"], {"needs": f"[changes, {', '.join(PARTS)}]", "if": "${{ !cancelled() }}"})
        self.assertIn("needs.changes.outputs.docs_only != 'true'", ci["rust"]["if"])
        self.assertNotIn("red_proof", ci["rust"]["if"])

    def test_frontend_always_builds_and_skips_only_the_screen_jobs(self):
        build = job_steps("frontend-build")
        self.assertIn("npm run build", build["Type-check and build"])
        upload = build["uses: actions/upload-artifact@v7"]
        self.assertIn("name: frontend-dist\n", upload)
        self.assertNotIn(" if:", job_text("frontend-build"))
        # Only one job uploads it; the jobs behind `frontend` download that one
        ci = (WF / "ci.yml").read_text()
        self.assertEqual(len(re.findall(r"upload-artifact@v\d+\n        with:\n          name: frontend-dist\n", ci)), 1)

    def test_every_screen_job_builds_before_it_checks(self):
        # The tests read dist/, and one skips without a word when it is missing (pwa.test.mjs)
        for name, check in (("frontend-tests", "Tests"), ("guest-page", "Guest page under the pocket CSP")):
            steps = job_steps(name)
            order = list(steps)
            self.assertIn("npm run build", steps["Type-check and build"], name)
            self.assertLess(order.index("Type-check and build"), order.index(check), name)
            for step in ("Type-check and build", check):
                self.assertNotIn(" if:", steps[step], f"{name}: {step}")
        self.assertIn("\n        if: always()\n", job_steps("guest-page")["Guest page shots"])

    def test_the_two_halves_add_up_to_npm_test(self):
        scripts = json.loads((FRONTEND / "package.json").read_text())["scripts"]
        self.assertEqual(scripts["test"], scripts["test:shard"] + " tests/*.test.mjs")
        job = job_text("frontend-tests")
        self.assertIn("\n      fail-fast: false\n      matrix:\n        part: [1, 2]\n", job)
        # Node reads --test-shard only before the file names; after them it is ignored
        self.assertIn("\n        run: npm run test:shard -- --test-shard=${{ matrix.part }}/2 tests/*.test.mjs\n",
                      job_steps("frontend-tests")["Tests"])

    def test_no_part_of_frontend_can_fail_and_read_as_passed(self):
        # continue-on-error turns a failed job's result into success, and a skipped step leaves its job green
        for name in PARTS + ("frontend",):
            self.assertNotIn("continue-on-error", job_text(name), name)
        gate = job_text("frontend")
        self.assertEqual(list(job_steps("frontend")), ["The build, both test halves and the guest page passed"])
        self.assertEqual(re.findall(r"^ +if:.*$", gate, re.M), ["    if: ${{ !cancelled() }}"])

    def test_every_job_behind_the_skipped_parts_has_its_own_condition(self):
        # Without a status function GitHub skips a job when anything before it, however far back, was skipped
        ci = jobs("ci.yml")
        behind = set(SCREEN_JOBS)
        while True:
            more = {name for name, job in ci.items() if behind & set(needs(job))} - behind
            if not more:
                break
            behind |= more
        behind -= set(SCREEN_JOBS)
        self.assertLessEqual({"frontend", "rust", "rust-build", "rust-tests", "ui-perf", "docker-tests"}, behind)
        for name in behind:
            self.assertIn("!cancelled()", ci[name].get("if", ""), name)
            if name != "frontend":
                self.assertIn("needs.frontend.result == 'success'", ci[name]["if"], name)

    def test_kwnt_linux_starts_on_every_site_page_the_binary_holds(self):
        # build_manual.rs lists site-src/ in one place, docs(), and reads changelog.html by name
        manual = (ROOT / "build_manual.rs").read_text()
        self.assertEqual(re.findall(r'manifest\.join\("(site-src[^"]*)"\)', manual), ["site-src", "site-src/changelog.html"])
        self.assertIn('(name.starts_with("docs-") && name.ends_with(".html")) || name == "pocket-apps.html"', manual)
        paths = re.findall(r'^      - "(site-src/[^"]*)"$', (WF / "kwnt-linux.yml").read_text(), re.M)
        self.assertEqual(paths, ["site-src/docs-*.html", "site-src/pocket-apps.html", "site-src/changelog.html"])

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

    def test_a_release_never_installs_clis_or_builds_laya(self):
        # Both download from outside (npm, x.ai, PyPI, Hugging Face), so an outage there must not hold a release
        name = "kwnt-image-clis.yml"
        triggers = (WF / name).read_text().split("\non:\n", 1)[1].split("\npermissions:\n", 1)[0]
        self.assertEqual(re.findall(r"^  (\w+):", triggers, re.M), ["pull_request", "schedule", "workflow_dispatch"])
        for file in WF.glob("*.yml"):
            self.assertNotIn(f"uses: ./.github/workflows/{name}", file.read_text(), file.name)
        # mac.yml calls kwnt-linux.yml, also when someone starts it by hand on a tag
        self.assertTrue(jobs("kwnt-linux.yml")["laya"]["if"].startswith("${{ !startsWith(github.ref, 'refs/tags/') && ("))


class CiGateStep(unittest.TestCase):
    """Runs ci.yml's own `changes` step in a scratch repo whose HEAD^1..HEAD is the pull request's change."""

    BASE = {"src/quizmaster/skill.md": "a skill the binary includes\n", "docs/a.md": "a\n",
            "frontend/src/a.ts": "export const a = 1;\n"}

    @classmethod
    def setUpClass(cls):
        job = (WF / "ci.yml").read_text().split("\n  changes:\n", 1)[1]
        cls.script = run_block(job.split("      - id: c\n", 1)[1])

    def gate(self, change, event="pull_request"):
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
                   "GIT_COMMITTER_EMAIL": "t@t", "GITHUB_EVENT_NAME": event, "HEAD_REF": "lin-x",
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
        self.assertEqual(out, {"red_proof": "false", "docs_only": "true", "full": "false", "screen_tests": "false"})

    def test_a_file_rust_reads_moved_into_docs_is_not_docs_only(self):
        # With git's rename detection only docs/skill.md is listed, and the required rust check would be skipped
        out = self.gate(lambda repo: (repo / "src/quizmaster/skill.md").rename(repo / "docs/skill.md"))
        self.assertEqual(out, {"red_proof": "false", "docs_only": "false", "full": "true", "screen_tests": "false"})

    def test_a_push_runs_the_screen_tests(self):
        out = self.gate(lambda repo: (repo / "docs/a.md").write_text("b\n"), event="push")
        self.assertEqual(out, {"red_proof": "false", "docs_only": "false", "full": "true", "screen_tests": "true"})

    def test_a_screen_file_moved_away_runs_the_screen_tests(self):
        out = self.gate(lambda repo: (repo / "frontend/src/a.ts").rename(repo / "src/a.ts"))
        self.assertEqual(out["screen_tests"], "true")


class FrontendGate(unittest.TestCase):
    """Runs ci.yml's own `frontend` step with each way its parts can end."""

    RESULTS = ("success", "failure", "cancelled", "skipped")

    @classmethod
    def setUpClass(cls):
        step = job_steps("frontend")["The build, both test halves and the guest page passed"]
        cls.script = run_block(step)
        cls.env = dict(re.findall(r"^          ([A-Z_]+): (.*)$", step.split("        run: |\n", 1)[0], re.M))

    def gate(self, build, tests, guest, screen_tests="true", webkit=""):
        with tempfile.TemporaryDirectory() as tmp:
            env = {"PATH": os.environ["PATH"], "BUILD": build, "TESTS": tests, "GUEST": guest,
                   "SCREEN_TESTS": screen_tests, "WEBKIT": webkit, "GITHUB_STEP_SUMMARY": f"{tmp}/summary"}
            return subprocess.run(("bash", "-e", "-c", self.script), env=env, capture_output=True, text=True)

    def test_it_reads_each_part(self):
        self.assertEqual(self.env, {
            "SCREEN_TESTS": "${{ needs.changes.outputs.screen_tests }}",
            "BUILD": "${{ needs.frontend-build.result }}",
            "TESTS": "${{ needs.frontend-tests.result }}",
            "GUEST": "${{ needs.guest-page.result }}",
            "WEBKIT": "${{ needs.guest-page.outputs.webkit }}"})

    def test_only_these_are_green(self):
        # screen_tests is "" when `changes` failed: then the screen jobs run and have to pass
        green = {("true", "success", "success", "success"), ("", "success", "success", "success"),
                 ("false", "success", "skipped", "skipped")}
        for case in itertools.product(("true", "false", ""), self.RESULTS, self.RESULTS, self.RESULTS):
            screen_tests, build, tests, guest = case
            done = self.gate(build, tests, guest, screen_tests)
            self.assertEqual(done.returncode == 0, case in green, f"{case}: {done.returncode} {done.stdout}{done.stderr}")

    def test_it_repeats_the_webkit_warning(self):
        # The release kit looks for it on the `frontend` check
        done = self.gate("success", "success", "success", webkit="left-out")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("::warning::WebKit left out", done.stdout)
        self.assertNotIn("WebKit", self.gate("success", "success", "success").stdout)
        guest = job_text("guest-page")
        self.assertIn("\n      webkit: ${{ steps.guest.outputs.webkit }}\n", guest)
        step = job_steps("guest-page")["Guest page under the pocket CSP"]
        self.assertIn("\n        id: guest\n", step)
        self.assertIn('echo "webkit=left-out" >> "$GITHUB_OUTPUT"', step)


if __name__ == "__main__":
    unittest.main()
