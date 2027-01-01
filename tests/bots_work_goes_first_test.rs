//! When memory runs out, Linux ends what a bot started before kwnt (bots-work-goes-first-really).
//!
//! Its own binary: every test here first hardens this process as `kwnt serve` does, and that holds
//! for the whole process. Without it the tests prove nothing: a process that isn't hardened may
//! write the score before exec, which kwnt may not. Two more things would hide a fault, so both
//! are a missing precondition (a failure in CI): running as root, who may write it anyway, and a
//! test run that already has the highest score, which everything it starts would inherit.
#![cfg(target_os = "linux")]

#[path = "common/exe.rs"]
mod exe;
#[path = "support/skip.rs"]
mod skip;

use kwnt::{
    db::models::{Kwant, McpServer},
    drivers::{CliDriver, Driver, TurnInput},
    mcp::McpClient,
    tools::shell::execute_shell,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use tempfile::tempdir;

/// Shell lines that say, a second after the start, the program's own score and that of something
/// it starts then.
const SCORES: &str = "sleep 1; read own < /proc/$$/oom_score_adj; echo \"$own $(cat /proc/self/oom_score_adj)\"";

/// Hardens this process; false when a test would pass whatever the code does.
fn hardened() -> bool {
    // SAFETY: geteuid(2) only returns a number
    if unsafe { libc::geteuid() } == 0 {
        skip::skip_or_fail("an ordinary user", "run the tests as a user other than root");
        return false;
    }
    if std::fs::read_to_string("/proc/self/oom_score_adj").unwrap().trim() == "1000" {
        skip::skip_or_fail("a score below the highest one", "start the tests from a shell whose /proc/self/oom_score_adj is below 1000");
        return false;
    }
    kwnt::harden_process();
    assert_eq!(std::fs::metadata("/proc/self/oom_score_adj").unwrap().uid(), 0, "this process is hardened");
    true
}

#[tokio::test]
async fn a_shell_command_and_what_it_starts_go_first() {
    if !hardened() {
        return;
    }
    let tmp = tempdir().unwrap();
    let v = execute_shell(tmp.path(), &json!({ "command": SCORES })).await.unwrap();
    assert_eq!(v["stdout"], "1000 1000\n", "{v}");
}

/// What a command starts as its first act can be there before kwnt has written the command's own
/// score, and its parent can be gone by then.
#[tokio::test]
async fn what_a_command_starts_at_once_goes_first_too() {
    if !hardened() {
        return;
    }
    let tmp = tempdir().unwrap();
    for command in [
        "(sleep 1; cat /proc/self/oom_score_adj) & wait",
        "((sleep 1; cat /proc/self/oom_score_adj) &); sleep 2",
    ] {
        let runs = (0..8).map(|_| {
            let dir = tmp.path().to_path_buf();
            async move { execute_shell(&dir, &json!({ "command": command })).await.unwrap() }
        });
        for v in futures::future::join_all(runs).await {
            assert_eq!(v["stdout"], "1000\n", "{v}");
        }
    }
}

#[tokio::test]
async fn a_cli_and_what_it_starts_go_first() {
    if !hardened() {
        return;
    }
    for (engine, no_tools, starts) in [("claude", false, 1), ("codex", false, 1), ("grok", true, 2)] {
        let tmp = tempdir().unwrap();
        let out = tmp.path().join("scores");
        let bin = tmp.path().join(engine);
        // A no-tools grok turn first lists the MCP servers grok would load: a start of its own. codex's
        // list and version question don't go through goes_first, so they aren't asked for a score
        exe::write_executable(
            &bin,
            format!(
                "#!/bin/sh\ncase \"{engine} $1\" in 'codex mcp') echo '[]'; exit ;; 'codex --version') exit ;; esac\n({SCORES}) >> {}\n[ \"$1\" != mcp ] || echo '[]'\n",
                out.display()
            ),
        );
        let home = tmp.path().join("grok-home");
        std::fs::create_dir_all(&home).unwrap();
        let driver = CliDriver::new(Some(bin.to_string_lossy().into_owned()), Some(engine.into())).with_grok_home(home);
        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
        // The fake answers nothing, so how the turn ends doesn't matter here
        let _ = driver.stream_turn(turn(engine, no_tools, tmp.path()), tx).await;
        drain.await.unwrap();
        let scores = std::fs::read_to_string(&out).unwrap_or_default();
        assert!(scores.lines().count() >= starts && scores.lines().all(|l| l == "1000 1000"), "{engine}: {scores:?}");
    }
}

#[tokio::test]
async fn an_mcp_server_and_what_it_starts_go_first() {
    if !hardened() {
        return;
    }
    let tmp = tempdir().unwrap();
    let out = tmp.path().join("scores");
    let server = McpServer {
        id: "s1".into(),
        name: "echo".into(),
        transport: "stdio".into(),
        command: Some("bash".into()),
        args: vec![
            "-c".into(),
            format!("({SCORES}) > \"$1\"; exec \"$2\" mcp-echo-server"),
            "bash".into(),
            out.to_string_lossy().into_owned(),
            env!("CARGO_BIN_EXE_kwnt").into(),
        ],
        url: None,
        env: BTreeMap::new(),
        headers: BTreeMap::new(),
        enabled: true,
        timeout_secs: 30,
        created_at: None,
    };
    let mut client = McpClient::connect(&server, None).await.unwrap();
    client.shutdown().await;
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "1000 1000\n");
}

fn turn(engine: &str, no_tools: bool, folder: &Path) -> TurnInput {
    TurnInput {
        linked_dirs: Vec::new(),
        fresh_eyes: false,
        expects: String::new(),
        continuity: String::new(),
        skills: String::new(),
        person: Default::default(),
        store: None,
        browser_api_url: None,
        thread_id: "t1".into(),
        kwant: Kwant {
            prompt_mode: Default::default(),
            memory_mode: Default::default(),
            browser_mode: Default::default(),
            space_id: kwnt::db::spaces::DEFAULT_SPACE_ID.into(),
            id: "k1".into(),
            name: "Ada".into(),
            title: "Lead".into(),
            persona_prompt: "p".into(),
            soul: String::new(),
            avatar_sprite: "s".into(),
            driver_type: "cli".into(),
            preferred_model: engine.into(),
            temperature: 0.7,
            max_tokens: 1000,
            level: 1,
            turns_completed: 0,
            created_at: None,
        },
        prompt: "hi".into(),
        history: vec![],
        model_override: None,
        model: None,
        effort_level: Some("low".into()),
        team_context: None,
        workspace_dir: Some(folder.to_path_buf()),
        sandbox_id: None,
        teammates: vec![],
        mcp: None,
        no_tools,
        read_only: false,
        delivery: None,
        plan_lock: None,
        prompt_message: None,
    }
}
