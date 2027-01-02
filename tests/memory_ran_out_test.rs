//! kwant says when memory ran out (kwant-says-how-its-last-run-ended): after a restart, to the
//! person and to the bot whose reply it cut off, and to a bot during whose command it happened.
//!
//! The commands' tests count in a file of their own ([`count`]): nothing else can make the system's
//! count rise without using up the computer's memory. That holds for this whole program, so every
//! test sets it before anything reads a count.

mod common;

use common::*;
use kwnt::db::continuity::RunningTurn;
use kwnt::db::dev_prepush::{CHECKING, CLEAR};
use kwnt::server::{continuity::SelfScope, dev::prepush, mcp_runtime, parked, routes};
use kwnt::tools::shell::{execute_shell, MEMORY_RAN_OUT, OOM_KILLED};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::OnceLock;

const BOT_LINE: &str = "Start fewer programs at once this time.";
const WHY: &str = ", probably because the computer ran out of memory";

/// The file this program's kwnts count in.
fn count() -> &'static Path {
    static FILE: OnceLock<std::path::PathBuf> = OnceLock::new();
    FILE.get_or_init(|| {
        let file = tempfile::tempdir().unwrap().keep().join("memory.events");
        std::fs::write(&file, "oom 0\noom_kill 0\n").unwrap();
        assert!(kwnt::tools::shell::count_kills_in_for_test(file.clone()), "nothing has read a count yet");
        file
    })
}

/// Held while a test needs the count to itself.
static COUNTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A shell line after which the system has stopped one program more.
fn memory_runs_out() -> String {
    let f = count().display();
    format!("n=$(sed -n 's/^oom_kill //p' {f}); echo \"oom_kill $((n + 1))\" > {f}.new; mv {f}.new {f}")
}

/// A reply of `env.a` in its own chat that the last run was in the middle of.
async fn cut_off(env: &Env, prompt: Option<&str>) {
    let steps = json!([{"id": "s", "name": "Bash", "args": "{\"command\":\"tests/all.sh\"}", "read_only": false, "done": false}]);
    let turn = RunningTurn {
        turn_id: uuid::Uuid::new_v4().to_string(),
        kwant_id: env.a.clone(),
        kwant_name: "Ada".into(),
        direct_kwant_id: Some(env.a.clone()),
        started_at: chrono::Utc::now(),
        asks: Some(true),
        prompt: prompt.map(str::to_string),
        steps: Some(steps.to_string()),
        ..Default::default()
    };
    env.state.db.add_running_turn(&turn).await.unwrap();
}

/// kwant's own lines in the bot's chat.
async fn lines(env: &Env) -> Vec<String> {
    messages(env, &env.a).await.into_iter().filter(|m| m.sender_role == "system").map(|m| m.text).collect()
}

async fn asked(env: &Env) -> Vec<String> {
    let (_, away) = call(&env.app, "GET", "/api/away", None).await;
    let waiting = away["waiting"].as_array().unwrap();
    waiting.iter().filter(|i| i["kind"] == "stopped").map(|i| i["title"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn a_reply_that_goes_on_after_memory_ran_out_says_so_and_tells_the_bot() {
    count();
    for (memory, begins) in [(true, "The computer probably ran out of memory, so kwant restarted while Ada was replying"), (false, "kwant restarted while Ada was replying")] {
        let env = setup_with(|s| s.memory_ran_out = memory).await;
        let marker = format!("GOESON{}", uuid::Uuid::new_v4().simple());
        cut_off(&env, Some(&marker)).await;
        assert_eq!(routes::interrupt_running_turns(&env.state).await, 1);
        let said = lines(&env).await;
        assert!(said.len() == 1 && said[0].starts_with(begins), "{said:?}");
        assert!(asked(&env).await.is_empty());
        assert_eq!(parked::run_due(&env.state, chrono::Utc::now()).await, 1);
        wait_for("the bot to go on", || async { !invocations_with(&marker).is_empty() }).await;
        let told = invocations_with(&marker).remove(0);
        assert_eq!(told.contains(BOT_LINE), memory, "{told}");
        wait_turns_over(&env).await;
    }
}

#[tokio::test]
async fn a_reply_that_does_not_go_on_says_it_in_the_chat_and_in_needs_you() {
    count();
    let cases = [(true, WHY, "Ada's reply was cut off: the computer probably ran out of memory."), (false, "", "Ada's reply was cut off when kwant restarted.")];
    for (memory, why, ask) in cases {
        let env = setup_with(|s| s.memory_ran_out = memory).await;
        cut_off(&env, None).await;
        assert_eq!(routes::interrupt_running_turns(&env.state).await, 1);
        assert_eq!(lines(&env).await, [format!("This reply from Ada was interrupted by a restart{why}. Send your message again to retry.")]);
        let asked = asked(&env).await;
        assert!(asked.len() == 1 && asked[0].starts_with(ask), "{asked:?}");
    }
}

#[cfg(target_os = "linux")]
fn config_of(env: &Env) -> kwnt::config::Config {
    let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    kwnt::config::Config { port: free(), pocket_port: Some(free()), laya_managed: false, ..env.state.config.clone() }
}

/// `kwnt serve` on `env`'s folder, until it answers; then it is told to stop. The note right after
/// that, while it still tidies up.
#[cfg(target_os = "linux")]
async fn served_once(env: &Env) -> Value {
    let config = config_of(env);
    let health = format!("http://127.0.0.1:{}/api/health", config.port);
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let mut kwnt = Box::pin(kwnt::serve::run(config, async move {
        let _ = stopped.await;
    }));
    tokio::select! {
        ended = &mut kwnt => panic!("nobody told it to stop: {ended:?}"),
        _ = wait_for("kwnt to answer", || async { reqwest::get(&health).await.is_ok() }) => {}
    }
    let running = note(env);
    assert_eq!((&running["ended"], running["kills"].as_i64() >= Some(0)), (&json!(false), true), "{running}");
    stop.send(()).unwrap();
    // One step of it: it has heard the stop, and waits for its jobs, which can't end in between
    tokio::task::yield_now().await;
    assert!(futures::poll!(&mut kwnt).is_pending(), "it still tidies up");
    let told = note(env);
    kwnt.await.unwrap();
    told
}

/// Leaves `env`'s folder as a run that did or didn't end in order left it, below any server's count.
#[cfg(target_os = "linux")]
fn leave(env: &Env, ended: bool, boot_id: &str) -> Value {
    let left = json!({"ended": ended, "kills": -1, "boot_id": boot_id});
    std::fs::write(env.tmp.path().join("data").join(kwnt::last_run::FILE), left.to_string()).unwrap();
    left
}

#[cfg(target_os = "linux")]
fn note(env: &Env) -> Value {
    serde_json::from_str(&std::fs::read_to_string(env.tmp.path().join("data").join(kwnt::last_run::FILE)).unwrap()).unwrap()
}

/// The whole way, from the note in the data folder to the chat.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn kwnt_reads_at_its_start_how_the_last_run_ended_and_notes_its_own_end() {
    count();
    let boot = kwnt::last_run::Seen::now().boot_id.unwrap();
    for (ended, boot_id, why) in [(false, boot.as_str(), WHY), (true, &boot, ""), (false, "another boot", "")] {
        let env = setup().await;
        cut_off(&env, None).await;
        let left = leave(&env, ended, boot_id);
        served_once(&env).await;
        assert_eq!(lines(&env).await, [format!("This reply from Ada was interrupted by a restart{why}. Send your message again to retry.")], "{left}");
        assert_eq!(note(&env)["ended"], true, "told to stop, it ended in order");
    }
}

/// A slow update: Docker ends kwnt 10 s after the word to stop, tidied up or not.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn told_to_stop_it_notes_its_end_before_it_tidies_up() {
    count();
    let env = setup().await;
    assert_eq!(served_once(&env).await["ended"], true);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn told_to_stop_while_it_still_starts_it_ends_in_order() {
    count();
    let env = setup().await;
    cut_off(&env, None).await;
    let left = leave(&env, false, &kwnt::last_run::Seen::now().boot_id.unwrap());
    let stop = async {
        assert_eq!(note(&env), left, "the stop is listened for before anything starts");
        // As soon as this run has its own note: the chats haven't been told yet
        while note(&env) == left {
            tokio::task::yield_now().await;
        }
    };
    kwnt::serve::run(config_of(&env), stop).await.unwrap();
    assert!(lines(&env).await.is_empty(), "it left the rest of the start undone");
    assert_eq!(note(&env)["ended"], true);
    // The next start takes it for what it was, whatever was stopped for memory since
    served_once(&env).await;
    assert_eq!(lines(&env).await, ["This reply from Ada was interrupted by a restart. Send your message again to retry."]);
}

#[tokio::test]
async fn a_command_during_which_memory_ran_out_says_so_whatever_its_exit_code() {
    count();
    let _alone = COUNTING.lock().await;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let run = |command: String, secs: u64| async move { execute_shell(dir, &json!({"command": command, "timeout_secs": secs})).await };
    let out = memory_runs_out();
    for (code, said) in [(0, ""), (3, "half\n")] {
        let v = run(format!("printf '{said}' >&2; {out}; exit {code}"), 30).await.unwrap();
        assert_eq!((v["exit_code"].as_i64(), v["success"].as_bool()), (Some(code), Some(code == 0)), "{v}");
        assert_eq!(v["stderr"], format!("{said}{MEMORY_RAN_OUT}\n"), "{v}");
    }
    let v = run("echo fine".into(), 30).await.unwrap();
    assert_eq!((v["stdout"].as_str(), v["stderr"].as_str()), (Some("fine\n"), Some("")), "nothing was stopped this time");
    // A command that was itself stopped keeps the line that says it for certain, and only that
    let v = run(format!("{out}; kill -9 $$"), 30).await.unwrap();
    assert_eq!(v["stderr"], format!("{OOM_KILLED}\n"), "{v}");
    let late = run(format!("{out}; sleep 20"), 1).await.unwrap_err().to_string();
    assert!(late.contains("timed out after 1s") && late.ends_with(MEMORY_RAN_OUT), "{late}");
    let late = run("sleep 20".into(), 1).await.unwrap_err().to_string();
    assert!(late.ends_with("with everything it started"), "{late}");
}

/// One claude turn of `env.a`, as its hooks and its permission question see it.
struct Claude {
    env: Env,
    token: String,
}

impl Claude {
    async fn turn() -> Self {
        let env = setup().await;
        env.state.db.set_kwant_approvals(&env.a, "off").await.unwrap();
        let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
        let folder = env.tmp.path().join("folder");
        std::fs::create_dir_all(&folder).unwrap();
        let turn = uuid::Uuid::new_v4().to_string();
        let scope = SelfScope { kwant_id: env.a.clone(), kwant_name: bot.name.clone(), turn_id: Some(turn.clone()), ..Default::default() };
        let (_, token) = mcp_runtime::prepare_turn_with_opts(&env.state, &bot, Some(turn), Some(folder), Some(scope), Default::default()).await.unwrap();
        Self { env, token }
    }

    /// What claude is told at one of its `event`s; `Null` when nothing.
    async fn hook(&self, event: &str, tool: &str, id: &str) -> Value {
        self.hook_of(event, tool, id, &format!("npm test {id}")).await
    }

    async fn hook_of(&self, event: &str, tool: &str, id: &str, command: &str) -> Value {
        let body = json!({"hook_event_name": event, "tool_name": tool, "tool_input": {"command": command}, "tool_use_id": id,
                          "error": "Exit code 1", "is_interrupt": false, "tool_response": {"stdout": "", "stderr": ""}});
        let (status, v) = call(&self.env.app, "POST", &format!("/api/mcp/permission/{}/hook", self.token), Some(body)).await;
        assert!(status.is_success(), "{status} {v}");
        v["hookSpecificOutput"].clone()
    }

    async fn allowed(&self, id: &str) {
        self.allowed_of(id, &format!("npm test {id}")).await
    }

    async fn allowed_of(&self, id: &str, command: &str) {
        let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve",
            "arguments": {"tool_name": "Bash", "input": {"command": command}, "tool_use_id": id}}});
        let (_, v) = call(&self.env.app, "POST", &format!("/api/mcp/permission/{}", self.token), Some(ask)).await;
        assert!(v["result"]["content"][0]["text"].as_str().unwrap().contains("\"allow\""), "{v}");
    }

    /// A push of `branch` whose card is clear, but kwant's review didn't read one file: the command,
    /// and the note the bot gets once that push has run.
    async fn push_with_a_note(&self, branch: &str) -> (String, String) {
        let (db, folder) = (&self.env.state.db, self.env.tmp.path().join("folder").canonicalize().unwrap());
        let git = |args: &[&str]| {
            let who = ["-c", "user.name=Ada (kwant bot)", "-c", "user.email=ada-bot@users.noreply.example.com", "-c", "commit.gpgsign=false"];
            let out = std::process::Command::new("git").arg("-C").arg(&folder).args(who).args(args).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        let space = db.get_kwant(&self.env.a).await.unwrap().unwrap().space_id;
        if !folder.join(".git").exists() {
            git(&["init", "-q", "-b", "main"]);
            db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
        }
        git(&["checkout", "-q", "-B", branch]);
        git(&["commit", "-q", "--allow-empty", "-m", branch]);
        let card = db.insert_prepush_card(&space, &self.env.a, folder.to_str().unwrap(), branch, &git(&["rev-parse", "HEAD"]), CHECKING, None, false).await.unwrap().unwrap();
        let unread = json!({"findings": [], "blockers": [], "unread": {"files": 2, "read": 1, "code": 1, "tests": 0, "names": [format!("src/{branch}.rs")]}});
        db.finish_prepush_card(&card.id, CLEAR, &unread.to_string()).await.unwrap().unwrap();
        let command = format!("git push origin {branch}");
        let note = prepush::check_command(&self.env.state, &self.env.a, &command, &folder).await.unwrap().note.unwrap().text;
        assert!(note.contains(&format!("src/{branch}.rs")), "{note}");
        (command, note)
    }
}

async fn one_more() {
    assert!(tokio::process::Command::new("sh").arg("-c").arg(memory_runs_out()).status().await.unwrap().success());
}

#[tokio::test]
async fn claude_is_told_when_memory_ran_out_during_its_command() {
    count();
    let _alone = COUNTING.lock().await;
    let claude = Claude::turn().await;
    for event in ["PostToolUse", "PostToolUseFailure"] {
        // Two at once: nobody knows whose program it was, so both are told
        for id in ["one", "two"] {
            claude.hook("PreToolUse", "Bash", id).await;
        }
        claude.hook("PreToolUse", "Read", "look").await;
        one_more().await;
        for id in ["one", "two"] {
            assert_eq!(claude.hook(event, "Bash", id).await, json!({"hookEventName": event, "additionalContext": MEMORY_RAN_OUT}));
        }
        assert_eq!(claude.hook(event, "Read", "look").await, Value::Null, "not a command");
        claude.hook("PreToolUse", "Bash", "three").await;
        assert_eq!(claude.hook(event, "Bash", "three").await, Value::Null, "nothing was stopped during this one");
        assert_eq!(claude.hook(event, "Bash", "never seen").await, Value::Null);
    }
}

#[tokio::test]
async fn what_ran_out_while_the_person_decided_is_not_the_commands() {
    count();
    let _alone = COUNTING.lock().await;
    let claude = Claude::turn().await;
    claude.hook("PreToolUse", "Bash", "asked").await;
    one_more().await;
    claude.allowed("asked").await;
    assert_eq!(claude.hook("PostToolUse", "Bash", "asked").await, Value::Null);
    claude.hook("PreToolUse", "Bash", "asked").await;
    claude.allowed("asked").await;
    one_more().await;
    assert_eq!(claude.hook("PostToolUse", "Bash", "asked").await["additionalContext"], MEMORY_RAN_OUT);
}

/// The line and what kwant says after a push come in one answer, and neither costs the other.
#[tokio::test]
async fn after_a_push_claude_gets_both_the_line_and_the_pushs_note() {
    count();
    let _alone = COUNTING.lock().await;
    let claude = Claude::turn().await;
    let (one, two, three) = (claude.push_with_a_note("one").await, claude.push_with_a_note("two").await, claude.push_with_a_note("three").await);
    let pushed = |id: &'static str, command: String, memory: bool, event: &'static str| {
        let claude = &claude;
        async move {
            claude.hook_of("PreToolUse", "Bash", id, &command).await;
            claude.allowed_of(id, &command).await;
            if memory {
                one_more().await;
            }
            claude.hook_of(event, "Bash", id, &command).await
        }
    };
    let both = pushed("a", one.0, true, "PostToolUse").await;
    assert_eq!(both, json!({"hookEventName": "PostToolUse", "additionalContext": format!("{MEMORY_RAN_OUT}\n\n{}", one.1)}));
    let calm = pushed("b", two.0.clone(), false, "PostToolUse").await;
    assert_eq!(calm, json!({"hookEventName": "PostToolUse", "additionalContext": two.1}));
    // The bot has that note already, or the push didn't go: the line alone
    let again = pushed("c", two.0, true, "PostToolUse").await;
    assert_eq!(again, json!({"hookEventName": "PostToolUse", "additionalContext": MEMORY_RAN_OUT}));
    let failed = pushed("d", three.0, true, "PostToolUseFailure").await;
    assert_eq!(failed, json!({"hookEventName": "PostToolUseFailure", "additionalContext": MEMORY_RAN_OUT}));
}

#[tokio::test]
async fn a_command_that_ended_is_told_once_and_then_forgotten() {
    count();
    let _alone = COUNTING.lock().await;
    let claude = Claude::turn().await;
    claude.hook("PreToolUse", "Bash", "told").await;
    one_more().await;
    assert_eq!(claude.hook("PostToolUse", "Bash", "told").await["additionalContext"], MEMORY_RAN_OUT);
    assert_eq!(claude.hook("PostToolUse", "Bash", "told").await, Value::Null, "once");
    // One that ended calmly is forgotten as well: what runs out later isn't its
    claude.hook("PreToolUse", "Bash", "calm").await;
    assert_eq!(claude.hook("PostToolUse", "Bash", "calm").await, Value::Null);
    one_more().await;
    assert_eq!(claude.hook("PostToolUse", "Bash", "calm").await, Value::Null);
}
