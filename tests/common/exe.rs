//! Fake CLIs that a test writes and then runs.
//!
//! `std::fs::write` followed by running the file is racy in a test binary: while this process
//! has the file open for writing, any other test thread that spawns a process forks a child
//! holding a copy of that write descriptor until the child execs, and running a file that some
//! process still has open for writing fails with ETXTBSY ("Text file busy"). So the bytes go to a
//! sibling file and `install`, its own process whose descriptors no fork of ours can inherit,
//! makes the executable, which is then renamed into place (a new inode, even when replacing).
//!
//! kwnt gives `claude` and `codex` a turn's prompt on stdin. Most fakes look for it in their
//! arguments, so a fake with one of those names first reads stdin and puts what it got after its
//! arguments. (That kwnt itself keeps it out of them is tested in `src/drivers/cli.rs`.)

use std::path::{Path, PathBuf};

/// Only for a turn (kwnt's first argument is one of these): `auth login` keeps stdin open.
/// The `x` keeps the prompt's last line breaks, which `$(…)` drops.
const SH_PROMPT: &str = r#"case "$1" in --model|--effort|exec)
  kwnt_prompt=$(cat; echo x); kwnt_prompt=${kwnt_prompt%x}
  [ -z "$kwnt_prompt" ] || set -- "$@" "$kwnt_prompt" ;;
esac
"#;
const PYTHON_PROMPT: &str = r#"import sys
if sys.argv[1:2] and sys.argv[1] in ("--model", "--effort", "exec"):
    sys.argv += [p for p in [sys.stdin.read()] if p]
"#;

/// `body` with the lines above after its `#!` line, for a fake `claude` or `codex`.
fn with_prompt_as_argument(name: &str, body: &[u8]) -> Vec<u8> {
    let end = body.iter().position(|b| *b == b'\n').map_or(body.len(), |i| i + 1);
    let (first, rest) = body.split_at(end);
    let prelude = match String::from_utf8_lossy(first).trim_end() {
        _ if !["claude", "codex"].contains(&name) => "",
        "#!/bin/sh" | "#!/bin/bash" | "#!/usr/bin/env bash" => SH_PROMPT,
        "#!/usr/bin/env python3" => PYTHON_PROMPT,
        _ => "",
    };
    [first, prelude.as_bytes(), rest].concat()
}

pub fn write_executable(path: impl AsRef<Path>, body: impl AsRef<[u8]>) {
    let path = path.as_ref();
    let body = with_prompt_as_argument(&path.file_name().unwrap_or_default().to_string_lossy(), body.as_ref());
    let with_suffix = |s: &str| -> PathBuf {
        let mut p = path.as_os_str().to_owned();
        p.push(s);
        p.into()
    };
    let (src, staged) = (with_suffix(".body"), with_suffix(".staged"));
    std::fs::write(&src, body).unwrap();
    let status = std::process::Command::new("install").arg("-m").arg("755").arg(&src).arg(&staged).status().unwrap();
    assert!(status.success(), "install {} failed: {status}", staged.display());
    std::fs::rename(&staged, path).unwrap();
    std::fs::remove_file(&src).unwrap();
}
