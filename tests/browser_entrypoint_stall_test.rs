//! Script-level proof for `docker/browser-entrypoint.sh`'s self-heal: a fork inside the
//! container's own cgroup can be refused by the `--pids-limit` cap while Chromium and socat both
//! stay up and answering - it's the zygote's own renderer fork that gets refused, not either of
//! the two supervised processes. Before this, the plain `kill -0` liveness loop never noticed:
//! 9222 kept answering `Browser.getVersion` while every new page hung on `Page.enable` forever.
//!
//! Runs the real script against stand-in `chromium`/`socat` binaries on `PATH` and a fake
//! `pids.events` file (`KWNT_PIDS_EVENTS_FILE`, a test-only seam the script reads instead of the
//! real cgroup path), so this needs no Docker, no cgroups and no real Chromium.
//!
//! Red proof: on a checkout without the fix, the unfixed script has no pids.events awareness at
//! all, so it just loops on `kill -0` forever against the stand-ins (which never die on their
//! own) - this test hangs until the outer `timeout` kills it and fails, both on the exit code and
//! on the missing stderr line.
#![cfg(unix)]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

#[path = "support/skip.rs"]
mod skip;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

/// A `PATH` entry with a `name` script that just execs `sleep infinity`: a stand-in for a
/// healthy, long-lived Chromium/socat process, from the entrypoint's point of view (alive,
/// answering to nothing, never exiting by itself).
fn stub_bin(dir: &Path, name: &str) {
    let path = dir.join(name);
    fs::write(&path, "#!/bin/sh\nexec sleep infinity\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn have(bin: &str) -> bool {
    Command::new(bin).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

#[test]
fn a_stalled_fork_under_the_pids_cap_exits_so_docker_can_restart() {
    if !have("timeout") {
        return skip::skip_or_fail("the `timeout` command", "install coreutils (every Linux CI image has it)");
    }

    let tmp = tempfile::tempdir().unwrap();
    stub_bin(tmp.path(), "chromium");
    stub_bin(tmp.path(), "socat");
    let pids_events = tmp.path().join("pids.events");
    fs::write(&pids_events, "max 3\n").unwrap();

    // Flips the fake counter once the loop has had time to read its starting value: a fork
    // refused partway through this run, same as a zygote that can't start a renderer.
    std::thread::spawn({
        let pids_events = pids_events.clone();
        move || {
            std::thread::sleep(Duration::from_millis(2000));
            fs::write(&pids_events, "max 4\n").unwrap();
        }
    });

    let path = format!("{}:{}", tmp.path().display(), std::env::var("PATH").unwrap_or_default());
    let script = repo_root().join("docker/browser-entrypoint.sh");
    let out = Command::new("timeout")
        .args(["20", "sh", script.to_str().unwrap()])
        .env("PATH", path)
        .env("KWNT_PIDS_EVENTS_FILE", &pids_events)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("runs the entrypoint under `timeout`");

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(1),
        "the entrypoint must exit 1 so Docker's restart policy fires once a fork stalls; got {:?} (stderr: {stderr})",
        out.status.code()
    );
    assert!(stderr.contains("pids.max was hit"), "stderr should name the pids cap as the cause, got: {stderr}");
    assert!(stderr.contains("3 -> 4"), "stderr should show the before/after counts, got: {stderr}");
    assert!(!stderr.contains("chromium died") && !stderr.contains("bridge (socat) died"), "a stalled fork is not either process dying, got: {stderr}");
}

/// A regression guard for the surrounding signal handling, untouched by this change: a plain
/// SIGTERM (what Docker sends on `docker stop`/`compose down`) still exits 0 and never gets
/// mistaken for a stall, even though it kills both stand-ins the same way an exhausted pids cap's
/// own cleanup does.
#[test]
fn a_signalled_shutdown_still_exits_zero_and_is_never_called_a_stall() {
    let tmp = tempfile::tempdir().unwrap();
    stub_bin(tmp.path(), "chromium");
    stub_bin(tmp.path(), "socat");
    let pids_events = tmp.path().join("pids.events");
    fs::write(&pids_events, "max 0\n").unwrap(); // never rises: this run isn't a stall

    let path = format!("{}:{}", tmp.path().display(), std::env::var("PATH").unwrap_or_default());
    let script = repo_root().join("docker/browser-entrypoint.sh");
    let mut child = Command::new("sh")
        .arg(&script)
        .env("PATH", path)
        .env("KWNT_PIDS_EVENTS_FILE", &pids_events)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("starts the entrypoint");

    std::thread::sleep(Duration::from_millis(500));
    let pid = child.id();
    let killed = Command::new("kill").args(["-TERM", &pid.to_string()]).status().expect("signals the entrypoint");
    assert!(killed.success(), "kill -TERM must reach the entrypoint's own pid");

    let out = child.wait_with_output().expect("the entrypoint exits after SIGTERM");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "a signalled shutdown is not a failure; stderr: {stderr}");
    assert!(stderr.is_empty(), "a clean shutdown logs nothing on stderr, got: {stderr}");
}
