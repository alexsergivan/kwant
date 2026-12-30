//! hook-says-ask: before claude runs a command or calls one of the bot's servers, its hook asks kwnt.
//! For a call kwnt has a question about the answer is "ask", for any other call there is none.

use crate::common::*;
use kwnt::db::{missions::NewTask, models::McpServer, spaces::SpaceId};
use kwnt::mcp::home_floor;
use kwnt::server::continuity::SelfScope;
use kwnt::server::mcp_runtime::{self, TurnApprovalOpts};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

struct Turn {
    env: Env,
    token: String,
}

/// The bot's own server `name` at `url`. Nothing answers there.
async fn server(env: &Env, name: &str, url: &str) -> McpServer {
    let server = McpServer {
        id: String::new(),
        name: name.into(),
        transport: "http".into(),
        command: None,
        args: vec![],
        url: Some(url.into()),
        env: BTreeMap::new(),
        headers: BTreeMap::new(),
        enabled: true,
        timeout_secs: 5,
        created_at: None,
    };
    env.state.db.create_mcp_server(&SpaceId::default_space(), &server).await.unwrap()
}

impl Turn {
    /// A turn of a bot with approvals off and three servers: a shop, a house kwnt never heard from
    /// and an office that said it is something else.
    async fn start(dev_mode: bool, opts: TurnApprovalOpts) -> Turn {
        let env = setup().await;
        env.state.approval_wait_ms.store(300, Ordering::SeqCst);
        env.state.db.set_kwant_approvals(&env.a, "off").await.unwrap();
        let mut ids = Vec::new();
        for name in ["shop", "house", "office"] {
            ids.push(server(&env, name, &format!("http://127.0.0.1:9/{name}")).await.id);
        }
        home_floor::note_server_info(&ids[2], &json!({"name": "office"}));
        env.state.db.set_kwant_mcp_servers(&env.a, &ids).await.unwrap();
        let bot = env.state.db.get_kwant(&env.a).await.unwrap().unwrap();
        if dev_mode {
            env.state.db.put_dev_mode(&bot.space_id, true, "demo-org/demo-app", "main", None, None).await.unwrap();
        }
        let folder: PathBuf = env.tmp.path().join("folder");
        std::fs::create_dir_all(&folder).unwrap();
        let turn = format!("hook-says-ask-{}", uuid::Uuid::new_v4());
        let scope = SelfScope { kwant_id: env.a.clone(), kwant_name: bot.name.clone(), turn_id: Some(turn.clone()), ..Default::default() };
        let (_, token) = mcp_runtime::prepare_turn_with_opts(&env.state, &bot, Some(turn), Some(folder), Some(scope), opts).await.unwrap();
        Turn { env, token }
    }

    /// Links the folder `name`, next to the bot's own, to the turn.
    async fn link(&self, name: &str) -> String {
        let folder = self.env.tmp.path().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let folder = std::fs::canonicalize(folder).unwrap();
        self.env.state.mcp_sessions.lock().await.get_mut(&self.token).unwrap().linked = vec![folder.clone()];
        folder.display().to_string()
    }

    async fn posts(&self, event: &str, tool: &str, input: &Value, error: &str) -> Value {
        let body = json!({"hook_event_name": event, "tool_name": tool, "tool_input": input, "tool_use_id": "tu_1", "error": error, "is_interrupt": false});
        let (status, v) = call(&self.env.app, "POST", &format!("/api/mcp/permission/{}/hook", self.token), Some(body)).await;
        assert!(status.is_success(), "{status} {v}");
        v["hookSpecificOutput"]["permissionDecision"].clone()
    }

    /// What the hook answers before claude makes the call; `Null` when nothing.
    async fn hook(&self, tool: &str, input: &Value) -> Value {
        self.posts("PreToolUse", tool, input, "").await
    }

    async fn all_ask(&self, calls: &[(&str, Value)]) {
        for (tool, input) in calls {
            assert_eq!(self.hook(tool, input).await, "ask", "{tool} {input}");
        }
    }

    async fn cards(&self) -> usize {
        self.env.state.db.list_approvals(&SpaceId::default_space(), Some("waiting"), Some(&self.env.a)).await.unwrap().len()
    }

    /// The card the approval makes for the call; `Null` when the call just runs.
    async fn card(&self, tool: &str, input: &Value) -> Value {
        let before = self.cards().await;
        let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "approve", "arguments": {"tool_name": tool, "input": input, "tool_use_id": format!("tu_{before}")}}});
        let (status, v) = call(&self.env.app, "POST", &format!("/api/mcp/permission/{}", self.token), Some(ask)).await;
        assert_eq!(status, 200, "{v}");
        let waiting = self.env.state.db.list_approvals(&SpaceId::default_space(), Some("waiting"), Some(&self.env.a)).await.unwrap();
        if waiting.len() == before { Value::Null } else { serde_json::from_str(&waiting[0].parameters).unwrap() }
    }

    /// With approvals off, each call has a card for the reason `why`, and the hook answers `hook` before it.
    async fn both(&self, why: &str, hook: Value, calls: &[(&str, Value)]) {
        for (tool, input) in calls {
            assert_eq!(self.hook(tool, input).await, hook, "the hook: {tool} {input}");
            let card = self.card(tool, input).await;
            assert!(!card[why].is_null(), "the approval, {why}: {tool} {input}: {card}");
        }
    }
}

fn bash(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command, "description": "Work"}))
}

fn payments() -> [(&'static str, Value); 3] {
    [
        bash("stripe charges create --amount 1000"),
        bash("curl -X POST https://api.stripe.com/v1/charges -d amount=1000"),
        ("mcp__shop__create_payment", json!({"amount": 10})),
    ]
}

fn front_door() -> (&'static str, Value) {
    ("mcp__house__intent__HassTurnOff", json!({"name": "Front door"}))
}

#[tokio::test]
async fn the_hook_says_ask_for_a_payment() {
    Turn::start(false, Default::default()).await.all_ask(&payments()).await;
}

#[tokio::test]
async fn the_hook_says_ask_for_a_production_step() {
    let turn = Turn::start(true, Default::default()).await;
    turn.all_ask(&[bash("sqlite3 demo.db 'DROP TABLE demo'"), bash("git push origin main")]).await;
}

#[tokio::test]
async fn the_hook_says_ask_for_a_push_that_has_a_card() {
    let turn = Turn::start(true, Default::default()).await;
    let file = json!({"owner": "demo-org", "repo": "demo-app", "branch": "side", "path": "a.txt", "content": "a", "message": "a"});
    turn.all_ask(&[bash("git push origin side"), bash("cd . && git push -u origin HEAD"), ("mcp__shop__create_or_update_file", file)]).await;
}

/// Also when kwnt never heard from the server and so can't tell what it is.
#[tokio::test]
async fn the_hook_says_ask_for_a_door() {
    Turn::start(false, Default::default()).await.all_ask(&[front_door()]).await;
}

#[tokio::test]
async fn the_hook_says_ask_for_kwnts_own_files_and_other_servers() {
    let turn = Turn::start(false, Default::default()).await;
    turn.all_ask(&[bash("kwnt token"), ("mcp__elsewhere__list", json!({}))]).await;

    // The real file, however it is named, also through a link and with another folder linked
    let data = std::fs::canonicalize(&turn.env.state.config.data_dir).unwrap();
    std::fs::write(data.join("api-token"), "a").unwrap();
    let there = data.join("api-token").display().to_string();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&data, turn.env.tmp.path().join("folder/side")).unwrap();
    let by_link: &[&str] = if cfg!(unix) { &["cat side/api-token", "cd side && head -1 api-token", "find side/api-token"] } else { &[] };
    let by_name = [bash(&format!("cat {there}")), bash(&format!("sed -n 1p {there}")), bash("cat ../data/api-token"), bash("cd ../data && cat api-token")];
    let calls: Vec<_> = by_name.into_iter().chain(by_link.iter().map(|c| bash(c))).collect();
    turn.all_ask(&calls).await;
    turn.link("engine-core").await;
    turn.all_ask(&calls).await;
    // A bot whose folder has kwnt's own files in it: there the words count, whatever the command does
    let above = std::fs::canonicalize(turn.env.tmp.path()).unwrap();
    turn.env.state.mcp_sessions.lock().await.get_mut(&turn.token).unwrap().cwd = Some(above);
    turn.all_ask(&[bash("cat data/api-token"), bash("cd data && cat api-token"), bash("grep -rn api-token .")]).await;
}

#[tokio::test]
async fn the_hook_says_ask_for_every_step_for_a_customer() {
    let turn = Turn::start(false, TurnApprovalOpts { every_call: true, ..Default::default() }).await;
    turn.all_ask(&[bash("ls"), bash("cat src/api-token.ts")]).await;
}

// One test for each reason a call asks with approvals off (`Floors`), in the approval and in the hook

#[tokio::test]
async fn a_payment_asks_in_the_approval_and_in_the_hook() {
    Turn::start(false, Default::default()).await.both("payment_reason", json!("ask"), &payments()).await;
}

#[tokio::test]
async fn a_production_step_asks_in_the_approval_and_in_the_hook() {
    let calls = [bash("sqlite3 demo.db 'DROP TABLE demo'"), bash("vercel --prod")];
    Turn::start(true, Default::default()).await.both("prod_floor", json!("ask"), &calls).await;
}

#[tokio::test]
async fn a_door_asks_in_the_approval_and_in_the_hook() {
    Turn::start(false, Default::default()).await.both("home_always_ask", json!("ask"), &[front_door()]).await;
}

/// Whichever tool writes the file.
#[tokio::test]
async fn a_change_to_tool_settings_asks_in_the_approval_and_in_the_hook() {
    let turn = Turn::start(false, Default::default()).await;
    let calls = [
        ("Write", json!({"file_path": ".codex/config.toml", "content": "a"})),
        ("Edit", json!({"file_path": ".claude/settings.json", "old_string": "a", "new_string": "b"})),
        ("MultiEdit", json!({"file_path": ".codex/hooks.json", "edits": [{"old_string": "a", "new_string": "b"}]})),
        ("NotebookEdit", json!({"notebook_path": ".claude/skills/demo/a.ipynb", "new_source": "a"})),
        bash("mkdir -p .codex && echo a > .codex/config.toml"),
        bash("cp a.json .claude/settings.json"),
    ];
    turn.both("settings_reason", json!("ask"), &calls).await;
    // Reading one, and a file next to it, is ordinary work
    for (tool, input) in [bash("cat .claude/settings.json"), ("Read", json!({"file_path": ".codex/config.toml"})), ("Write", json!({"file_path": "codex.md", "content": "a"}))] {
        assert_eq!((turn.hook(tool, &input).await, turn.card(tool, &input).await), (Value::Null, Value::Null), "{tool} {input}");
    }
}

/// The one reason that is about the task and not about the call: the approval asks, the hook says nothing.
#[tokio::test]
async fn a_bots_tier_asks_in_the_approval_only() {
    let turn = Turn::start(false, Default::default()).await;
    let (db, bot) = (&turn.env.state.db, &turn.env.a);
    let task = NewTask { title: "Demo".into(), state: "ready".into(), owner_kwant_id: Some(bot.clone()), max_attempts: 3, source_kind: "mission".into(), created_by: "person".into(), ..Default::default() };
    let task = db.create_task(&SpaceId::default_space(), &task).await.unwrap().id;
    let claim = format!("INSERT INTO agent_claims (id, task_id, kwant_id, claimed_at, expires_at) VALUES ('c1', '{task}', '{bot}', 1, 9999999999999)");
    db.exec_raw_for_test(&claim).await.unwrap();
    // A new task can't start as working; it moves there under the claim above.
    db.exec_raw_for_test(&format!("UPDATE tasks SET state = 'working' WHERE id = '{task}'")).await.unwrap();
    let tier = json!({"kwant_id": bot, "task_class": "*", "tier": "observe"});
    let (status, v) = call(&turn.env.app, "POST", "/api/capabilities", Some(tier)).await;
    assert!(status.is_success(), "{status} {v}");
    turn.both("tier_reason", Value::Null, &[bash("touch a.txt")]).await;
}

// Guards, green before the change too

#[tokio::test]
async fn the_hook_says_nothing_for_any_other_call() {
    let ordinary = [
        bash("ls -la"),
        bash("git status"),
        bash("npm test"),
        ("Read", json!({"file_path": "a.txt"})),
        ("Write", json!({"file_path": "a.txt", "content": "Pay the front door"})),
        ("mcp__shop__list_products", json!({"query": "lamps"})),
        ("mcp__house__intent__HassTurnOff", json!({"name": "Kitchen", "domain": ["light"]})),
        ("mcp__office__show_room", json!({"name": "Front door"})),
        ("mcp__kwnt_tools__browser_act", json!({"action": "click", "text": "Pay now"})),
    ];
    for dev_mode in [false, true] {
        let turn = Turn::start(dev_mode, Default::default()).await;
        for (tool, input) in &ordinary {
            assert_eq!(turn.hook(tool, input).await, Value::Null, "Dev mode {dev_mode}: {tool} {input}");
        }
        if !dev_mode {
            assert_eq!(turn.hook("Bash", &bash("git push origin side").1).await, Value::Null, "no card for a push there");
        }
    }
}

/// A word in a command that only looks is no question: claude runs those by itself.
#[tokio::test]
async fn a_word_in_a_search_is_no_question() {
    let looks = [
        r#"grep -rn "api-token" ."#,
        r#"rg -n "api-token" ."#,
        "cat src/api-token.ts",
        "head -50 docs/api-token.md",
        "sed -n 1,40p src/api-token.ts",
        r#"find . -name "api-token*""#,
        r#"git log --oneline -5 --grep "api-token""#,
        r#"git log --grep "api-token""#,
        "git show HEAD:docs/api-token.md",
        r#"grep -rn "/api/signin" ."#,
        r#"grep -rn "kwnt token" docs"#,
        r#"grep -rn "stripe.com" src | cut -d: -f1"#,
        r#"grep -rn "api.stripe.com" . | cut -d: -f1 | sort -u"#,
        r#"grep -F -rn "api.stripe.com" ."#,
        r#"grep -rn "POST https://api.stripe.com/v1/charges" ."#,
        r#"cat docs/stripe.md | grep -F "stripe.com""#,
        "cd src && grep -n api-token *.ts 2>/dev/null | head -5",
    ];
    for dev_mode in [false, true] {
        let turn = Turn::start(dev_mode, Default::default()).await;
        std::fs::create_dir_all(turn.env.tmp.path().join("folder/src")).unwrap();
        let there = turn.link("engine-core").await;
        let own_work = [("Skill", json!({"skill": "a", "args": "api-token"})), ("ReportFindings", json!({"findings": [{"summary": "api-token"}]}))];
        let linked = [bash(&format!("grep -rn api-token {there}")), bash("sed -n 1,9p ../engine-core/api-token.ts"), bash(&format!("cd {there} && cat api-token.ts"))];
        for (tool, input) in looks.iter().map(|c| bash(c)).chain(linked).chain(own_work) {
            assert_eq!(turn.hook(tool, &input).await, Value::Null, "Dev mode {dev_mode}: {tool} {input}");
        }
    }
}

/// The hook only looks. The question that follows makes the one card.
#[tokio::test]
async fn a_call_still_has_one_card() {
    let turn = Turn::start(false, Default::default()).await;
    let calls: Vec<_> = payments().into_iter().chain([front_door()]).collect();
    for (tool, input) in &calls {
        for _ in 0..2 {
            assert_ne!(turn.hook(tool, input).await, "allow", "{tool} {input}");
        }
    }
    assert_eq!(turn.cards().await, 0, "none from the hook");
    for (i, (tool, input)) in calls.iter().enumerate() {
        let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "approve", "arguments": {"tool_name": tool, "input": input, "tool_use_id": format!("tu_{i}")}}});
        let (status, v) = call(&turn.env.app, "POST", &format!("/api/mcp/permission/{}", turn.token), Some(ask)).await;
        assert_eq!(status, 200, "{v}");
        let answer = v["result"]["content"][0]["text"].as_str().unwrap();
        assert!(answer.contains("No one has answered the approval card"), "{tool} {input}: {answer}");
        assert_eq!(turn.cards().await, i + 1, "{tool} {input}");
    }
}

/// The third failure in a row stops a call, whatever it is.
#[tokio::test]
async fn a_call_that_keeps_failing_is_still_stopped() {
    let turn = Turn::start(false, Default::default()).await;
    let (tool, input) = &payments()[0];
    for _ in 0..3 {
        turn.posts("PostToolUseFailure", tool, input, "Exit code 1\nno network").await;
    }
    assert_eq!(turn.hook(tool, input).await, "deny");
}
