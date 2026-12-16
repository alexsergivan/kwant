#!/usr/bin/env bash
# The tests that need Docker and kwant's own images: the agents-in-VM security tests, the VM
# browser container, the parallel harness and HTTPS by itself (Pebble). CI's docker-tests job
# builds the images and runs them strict (CI=true); the rust job skips them by name, because it
# has no images.
#
#   scripts/ci_docker_tests.sh images      build the executor, agent and browser images, pull oha
#   scripts/ci_docker_tests.sh run         run the Docker tests (strict: a missing image fails)
#   scripts/ci_docker_tests.sh rust-build  build what rust-tests runs (cargo nextest run --no-run)
#   scripts/ci_docker_tests.sh rust-tests  the rust job's tests under cargo-nextest, without the Docker tests
#   scripts/ci_docker_tests.sh rust-archive        pack what rust-build built into one nextest archive
#   scripts/ci_docker_tests.sh rust-tests-part K N  run part K of N of rust-tests from that archive
#   scripts/ci_docker_tests.sh doc-tests   the doc tests, which nextest doesn't run (cargo test --doc)
#   scripts/ci_docker_tests.sh tools       install what the strict rust job's tests need (apt)
#   scripts/ci_docker_tests.sh both-ways   a browser test with Chrome hidden: fails with CI=true, skips without
#
# Run it from the repo root. Locally, `images` then `KWNT_TEST_REQUIRE=1 scripts/ci_docker_tests.sh run`.
set -euo pipefail

AGENT_VM_UNIT_TEST=sandbox::agent_vm::tests::in_a_real_container_a_hook_cant_be_written_but_git_commit_works
# Tests in the default run that skip (or fail, in CI) without Docker and the agent image.
DOCKER_TESTS=(
  the_three_attacks_fail_in_a_shell_and_in_the_agents_own_bash
  nothing_the_bot_started_outlives_the_containers_last_turn
  an_approval_goes_through_kwnt_and_both_answers_work
  every_failure_is_a_notice_and_nothing_runs_on_this_computer
  "$AGENT_VM_UNIT_TEST"
)

# Image tags come from the code, so a bump there needs no edit here.
const() { sed -n "s/.*pub const $1: &str = \"\\([^\"]*\\)\".*/\\1/p" "$2" | head -1; }
CLAUDE_VERSION=$(const CLAUDE_VERSION src/sandbox/agent_vm/mod.rs)
AGENT_IMAGE="kwnt-agent:v1-claude-$CLAUDE_VERSION"
BROWSER_IMAGE=$(const BROWSER_IMAGE src/sandbox/service.rs)
EXECUTOR_IMAGE=$(const EXECUTOR_IMAGE src/sandbox/manager.rs)
OHA_IMAGE=$(const OHA_IMAGE src/parallel/harness.rs)
PEBBLE_IMAGE=$(const PEBBLE_IMAGE tests/https_pebble_test.rs)
CHALLTESTSRV_IMAGE=$(const CHALLTESTSRV_IMAGE tests/https_pebble_test.rs)
for v in CLAUDE_VERSION BROWSER_IMAGE EXECUTOR_IMAGE OHA_IMAGE PEBBLE_IMAGE CHALLTESTSRV_IMAGE; do
  [ -n "${!v}" ] || { echo "ci_docker_tests.sh: could not read $v from the source" >&2; exit 1; }
done

# Runs a step and records how long it took, in the job summary too when there is one.
timed() {
  local name=$1 start end rc=0; shift
  start=$(date +%s)
  "$@" || rc=$?
  end=$(date +%s)
  echo "$name: $((end - start)) s (exit $rc)"
  [ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "| $name | $((end - start)) s | exit $rc |" >> "$GITHUB_STEP_SUMMARY"
  return "$rc"
}

images() {
  [ -z "${GITHUB_STEP_SUMMARY:-}" ] || printf '| step | time | result |\n|---|---|---|\n' >> "$GITHUB_STEP_SUMMARY"
  local all
  all=$(date +%s)
  timed "$EXECUTOR_IMAGE" docker build --progress plain -t "$EXECUTOR_IMAGE" -f docker/executor.Dockerfile docker
  timed "$AGENT_IMAGE" docker build --progress plain -t "$AGENT_IMAGE" --build-arg "CLAUDE_VERSION=$CLAUDE_VERSION" \
    -f docker/agent.Dockerfile docker
  timed "$BROWSER_IMAGE" docker build --progress plain -t "$BROWSER_IMAGE" -f docker/browser.Dockerfile docker
  timed "oha (pull)" docker pull --quiet "$OHA_IMAGE"
  timed "pebble (pull)" docker pull --quiet "$PEBBLE_IMAGE"
  timed "pebble-challtestsrv (pull)" docker pull --quiet "$CHALLTESTSRV_IMAGE"
  echo "all images: $(( $(date +%s) - all )) s"
  [ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "| all images | $(( $(date +%s) - all )) s | |" >> "$GITHUB_STEP_SUMMARY"
}

run() {
  export KWNT_TEST_REQUIRE=1
  [ -z "${GITHUB_STEP_SUMMARY:-}" ] || printf '| tests | time | result |\n|---|---|---|\n' >> "$GITHUB_STEP_SUMMARY"
  local failed=()
  # Every group runs even when an earlier one fails; the script fails at the end
  each() { local name=$1; shift; timed "$name" "$@" || failed+=("$name"); }
  each "agents-in-VM tests" cargo test --locked --no-fail-fast --test agents_in_vm_adversarial_test \
    --test agents_in_vm_fail_closed_test
  each "agent_vm unit test" cargo test --locked --lib -- --exact "$AGENT_VM_UNIT_TEST"
  # Ignored in the default run because they start containers; here the images exist
  each "browser container tests" cargo test --locked --no-fail-fast --test browser_container_test \
    --test browser_container_download_test -- --ignored
  each "browser stream (live Chromium)" cargo test --locked --test browser_stream_test -- --ignored --exact \
    live_chromium_stream_and_isolated_sessions
  each "parallel harness" cargo test --locked --test parallel_test -- --ignored
  # kwnt serve --domain against Let's Encrypt's test server: issue, https, 301, renewal, near miss
  each "https by itself (Pebble)" cargo test --locked --test https_pebble_test -- --ignored --nocapture
  if [ ${#failed[@]} -gt 0 ]; then
    printf 'ci_docker_tests.sh: failed: %s\n' "${failed[@]}" >&2
    exit 1
  fi
}

# Some ubuntu-26.04 runners (image 20261207.23.1 on AWS) boot with an empty ubuntu.sources
# (actions/runner-images#15501): apt then reads only packages.microsoft.com and can't locate
# ffmpeg. When apt knows no Ubuntu archive and that file is empty or missing, write the archive
# back (through the image's mirror list when it has one). Anything else is left alone and fails.
UBUNTU_SOURCES=/etc/apt/sources.list.d/ubuntu.sources
# Captured first: grep -q closing the pipe early would fail apt-cache under pipefail.
apt_knows_ubuntu() { grep -q 'o=Ubuntu,' <<<"$(apt-cache policy 2>/dev/null)"; }
restore_ubuntu_sources() {
  local codename uri
  if [ -s "$UBUNTU_SOURCES" ]; then
    echo "tools: apt knows no Ubuntu archive, but $UBUNTU_SOURCES isn't empty; not touching it" >&2
    return 1
  fi
  codename=$(. /etc/os-release && echo "${VERSION_CODENAME:-}")
  [ -n "$codename" ] || { echo "tools: no VERSION_CODENAME in /etc/os-release" >&2; return 1; }
  uri=http://archive.ubuntu.com/ubuntu/
  [ ! -s /etc/apt/apt-mirrors.txt ] || uri=mirror+file:/etc/apt/apt-mirrors.txt
  echo "::warning::$UBUNTU_SOURCES is empty or missing (actions/runner-images#15501); writing the $codename archive back ($uri)"
  printf 'Types: deb\nURIs: %s\nSuites: %s %s-updates %s-backports %s-security\nComponents: main universe restricted multiverse\nSigned-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n' \
    "$uri" "$codename" "$codename" "$codename" "$codename" | sudo tee "$UBUNTU_SOURCES" >/dev/null
  sudo apt-get update -q
  apt_knows_ubuntu || { echo "tools: still no Ubuntu archive after writing $UBUNTU_SOURCES" >&2; return 1; }
}

# Chrome, git and python3 are on GitHub's Ubuntu image; ffmpeg and Xvfb may not be. Without them
# the video and window tests fail in a strict run, so install what's missing, and fail here, not
# 30 minutes later, if any of them is still missing.
tools() {
  local need=() missing=()
  command -v ffmpeg >/dev/null || need+=(ffmpeg)
  command -v Xvfb >/dev/null || need+=(xvfb)
  if [ ${#need[@]} -gt 0 ]; then
    timed "apt-get update" sudo apt-get update -q
    apt_knows_ubuntu || timed "restore Ubuntu sources" restore_ubuntu_sources
    timed "apt install ${need[*]}" sudo apt-get install -y -q --no-install-recommends "${need[@]}"
  fi
  for t in google-chrome git python3 ffmpeg Xvfb; do
    printf '%s: %s\n' "$t" "$(command -v "$t" || echo MISSING)"
    command -v "$t" >/dev/null || missing+=("$t")
  done
  if [ ${#missing[@]} -gt 0 ]; then
    echo "tools: missing ${missing[*]}" >&2
    exit 1
  fi
}

# Both branches of skip_or_fail on a real browser test, with Chrome hidden (empty PATH, empty HOME,
# no KWNT_CHROME_PATH): with CI=true it must fail and name the fix; without CI it must pass, saying
# it skipped. Runs the binary `rust-tests` already built.
PROOF_TEST=browser_keys_test
PROOF_NAME=a_bots_enter_submits_the_form_and_other_keys_still_type
both_ways() {
  local bin home out rc
  bin=$(cargo test --locked "${test_cfg[@]}" --no-run --message-format=json --test "$PROOF_TEST" 2>/dev/null | python3 -c '
import json, sys
for line in sys.stdin:
    m = json.loads(line)
    if m.get("reason") == "compiler-artifact" and m.get("executable") and m["target"]["name"] == sys.argv[1]:
        print(m["executable"])' "$PROOF_TEST")
  [ -x "$bin" ] || { echo "both-ways: no $PROOF_TEST binary" >&2; exit 1; }
  home=$(mktemp -d)
  echo "== CI=true, no Chrome: must FAIL"
  rc=0; out=$(env -i HOME="$home" PATH=/nonexistent CI=true "$bin" --exact "$PROOF_NAME" 2>&1) || rc=$?
  echo "$out"; echo "exit $rc"
  [ "$rc" -ne 0 ] || { echo "both-ways: the strict run passed without Chrome" >&2; exit 1; }
  grep -q "Chrome or Chromium is missing, and this run is strict" <<<"$out" \
    || { echo "both-ways: the strict run failed for another reason" >&2; exit 1; }
  echo "== no CI, no Chrome: must SKIP (pass, saying so)"
  rc=0; out=$(env -i HOME="$home" PATH=/nonexistent "$bin" --exact "$PROOF_NAME" --nocapture 2>&1) || rc=$?
  echo "$out"; echo "exit $rc"
  [ "$rc" -eq 0 ] && grep -q "skipped: Chrome or Chromium is missing" <<<"$out" \
    || { echo "both-ways: the local run didn't skip" >&2; exit 1; }
  rm -rf "$home"
  echo "both-ways: strict fails, local skips"
}

# The Docker tests as a nextest filterset: not (test(~a) | test(~b) ...). `~` is a substring match,
# the same as `cargo test -- --skip`, so exactly the same tests are left out. Tests from every
# binary run at once, each in its own process; .config/nextest.toml's `ci` profile has no retries
# and keeps the tests that must run alone in a one-thread group.
docker_tests_filter() {
  local or=""
  for t in "${DOCKER_TESTS[@]}"; do or+="${or:+ | }test(~$t)"; done
  printf 'not (%s)' "$or"
}
NEXTEST_PROFILE=${NEXTEST_PROFILE:-ci}
# Dependencies (every package outside the workspace) are built at opt-level 1 for tests; kwnt itself
# stays at 0, so its compile time and debug info don't change. Debug-built sqlite, hashing and JSON
# are much of what the server tests spend their CPU on. A --config override, not a Cargo.toml
# profile: local `cargo test` is unchanged. Every cargo call that builds tests here passes the same
# override, or it would rebuild every dependency. TEST_DEPS_OPT_LEVEL= (empty) turns it off.
TEST_DEPS_OPT_LEVEL=${TEST_DEPS_OPT_LEVEL-1}
test_cfg=()
[ -n "$TEST_DEPS_OPT_LEVEL" ] && test_cfg=(--config "profile.test.package.\"*\".opt-level=$TEST_DEPS_OPT_LEVEL")

rust_build() {
  cargo nextest run --locked "${test_cfg[@]}" --profile "$NEXTEST_PROFILE" --no-run
}

rust_tests() {
  cargo nextest run --locked "${test_cfg[@]}" --profile "$NEXTEST_PROFILE" --no-fail-fast -E "$(docker_tests_filter)"
}

# CI splits rust-tests over two runners (nextest-partitions): the rust-build job builds the tests once and
# packs them with rust-archive; each rust-tests (K/2) job unpacks that archive into its own checkout and runs
# part K. Unpacking into the checkout puts target/ where the build runner had it, so paths compiled into
# the tests (CARGO_MANIFEST_DIR, CARGO_BIN_EXE_kwnt) still point at real files. `hash:` puts each test in a
# part by its name, so a new test doesn't move any other test to the other part.
NEXTEST_ARCHIVE=${NEXTEST_ARCHIVE:-target/nextest-archive.tar.zst}

rust_archive() {
  # --zstd-long: the test binaries share most of their code (each links kwnt and its dependencies), and
  # long-distance matching finds those repeats across files
  cargo nextest archive --locked "${test_cfg[@]}" --profile "$NEXTEST_PROFILE" --zstd-long --archive-file "$NEXTEST_ARCHIVE"
  ls -l "$NEXTEST_ARCHIVE"
  [ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "nextest archive: $(du -h "$NEXTEST_ARCHIVE" | cut -f1)" >> "$GITHUB_STEP_SUMMARY"
}

rust_tests_part() {
  local k=${1:-} n=${2:-}
  [[ "$k" =~ ^[1-9][0-9]*$ && "$n" =~ ^[1-9][0-9]*$ && "$k" -le "$n" ]] \
    || { echo "rust-tests-part: need K and N with 1 <= K <= N, got '$k' '$n'" >&2; exit 2; }
  [ -f "$NEXTEST_ARCHIVE" ] || { echo "rust-tests-part: no archive at $NEXTEST_ARCHIVE" >&2; exit 1; }
  cargo nextest run --archive-file "$NEXTEST_ARCHIVE" --extract-to . --extract-overwrite --workspace-remap . \
    --profile "$NEXTEST_PROFILE" --no-fail-fast --partition "hash:$k/$n" -E "$(docker_tests_filter)"
}

doc_tests() {
  cargo test --locked "${test_cfg[@]}" --doc
}

case "${1:-}" in
  images) images ;;
  run) run ;;
  rust-build) rust_build ;;
  rust-tests) rust_tests ;;
  rust-archive) rust_archive ;;
  rust-tests-part) rust_tests_part "${2:-}" "${3:-}" ;;
  doc-tests) doc_tests ;;
  tools) tools ;;
  both-ways) both_ways ;;
  list) printf '%s\n' "${DOCKER_TESTS[@]}" ;;
  *) sed -n '2,16p' "$0" >&2; exit 2 ;;
esac
