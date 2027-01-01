//! The production floor in the approval path (plan §3.5): builds a space's [`DevCtx`], runs the
//! pure classifier in `crate::mcp::prod_floor`, and gives the card its `prod_floor` payload. The
//! approvers treat a hit as `forced` (it asks whatever the approvals say), unless the person chose
//! **Always allow** on an earlier card of the same kind from the same bot in the same space
//! ([`grant_key`], 0.12.14). A backup is suggested, never required: [`allow_refusal`] refuses a
//! plain **Allow** while no backup is fresh, so the person's "Allow without a backup" is explicit
//! and recorded ([`record_without_backup`]).

use crate::broker::PermissionBroker;
use crate::db::Database;
use crate::mcp::prod_floor::{self, DevCtx, Floor, WorkFolders};
use crate::mcp::risk_key::RiskKey;
use crate::mcp::builtin_tools::Places;
use crate::mcp::{shell_risk, ToolApprovalRequest};
use crate::server::dev::prepush::{pushes_in, quoted_cd, Parsed};
use crate::server::gitfile::{self, plain_ref};
use serde_json::{json, Value};
use crate::sandbox::safe_fs::Dir;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// The Dev mode context of a bot's space, or `None` when Dev mode is off there (no floor).
/// With Dev mode off in every space it reads nothing. `at` is `(folder, cwd)`: the bot's folder
/// for the turn and the working folder of the call, which [`head_branch`] keeps inside it.
pub async fn ctx_for_kwant(db: &Database, kwant_id: &str, at: Option<(&Path, &Path)>) -> Option<(String, DevCtx)> {
    if !db.any_dev_mode_on() {
        return None;
    }
    let kwant = db.get_kwant(kwant_id).await.ok().flatten()?;
    let mode = db.dev_mode(&kwant.space_id).await.ok().flatten().filter(|m| m.on)?;
    // Every watched repo's branch is protected (T9: the floor stays space-wide). The first
    // repo's is the main one; with none, the branch a team folder named at switch-on.
    let repos = db.dev_repos(&kwant.space_id).await.unwrap_or_default();
    let mut branches: Vec<String> = Vec::new();
    for b in repos.iter().map(|r| r.branch.trim()).filter(|b| !b.is_empty()) {
        if !branches.iter().any(|x| x == b) {
            branches.push(b.to_string());
        }
    }
    let branch = if branches.is_empty() { mode.branch.clone() } else { branches.remove(0) };
    let deploy_hint = repos.iter().find_map(|r| r.deploy_hint.clone()).or(mode.deploy_hint.clone());
    let marked = db.prod_connections(&kwant.space_id).await.unwrap_or_default();
    let servers = db.list_mcp_servers(&crate::db::spaces::SpaceId::new(&kwant.space_id)).await.unwrap_or_default();
    let prod_connections = prod_names(&marked, servers.iter().map(|s| (s.id.as_str(), s.name.as_str())));
    let ctx = DevCtx {
        branch,
        protected: branches,
        deploy_hint,
        prod_connections,
        head_branch: at.and_then(|(folder, cwd)| head_branch(folder, cwd)),
        migration: None,
        work: at.and_then(|(folder, _)| WorkFolders::around(folder)),
    };
    Some((kwant.space_id, ctx))
}

/// Marked connection ids as the classifier names them: `mcp:<id>` becomes the server's name,
/// `composio:<slug>` the toolkit slug. A mark whose server is gone is dropped.
pub fn prod_names<'a>(marked: &[String], servers: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let servers: Vec<(&str, &str)> = servers.collect();
    marked
        .iter()
        .filter_map(|m| {
            if let Some(id) = m.strip_prefix("mcp:") {
                servers.iter().find(|(sid, _)| *sid == id).map(|(_, name)| name.to_string())
            } else {
                m.strip_prefix("composio:").map(str::to_string)
            }
        })
        .collect()
}

/// The branch checked out in `cwd` (walking up to its `.git`, but never above `folder`), from
/// `HEAD` alone: no git process. `None` for a detached head, no repo, or anything doubtful (a bare
/// push then counts as one to a protected branch, so `None` asks).
///
/// `folder` is the bot's folder for the turn, the host's own path; `cwd` and everything under
/// `folder` are untrusted. The rules (0.7.7, S-8):
/// - **Q3:** a `cwd` that isn't `folder` or below it (by its text: no `..`) is refused before
///   any `.git` is read, and no `.git` above `folder` is read.
/// - Every folder and file is reached by one openat walk from `folder` ([`Dir`]): no symlink is
///   followed anywhere below `folder` (a planted link makes this `None`), no FIFO blocks it, and
///   every file goes through [`gitfile::read`] (no hard link, no big file).
/// - **P1:** a `.git` folder counts as a repo only with `objects/` and `refs/` folders in it, as
///   git requires. Without them git uses the repo above, and so does this.
/// - A worktree's `.git` file is followed only as [`worktree_head`] allows (**A4**: never out of
///   `folder`), and the branch must be a plain ref.
pub fn head_branch(folder: &Path, cwd: &Path) -> Option<String> {
    let mut parts = rel_inside(folder, cwd)?;
    let root = Dir::open(folder).ok()?;
    loop {
        let d = root.open_dir(&joined(&parts)).ok()?;
        let head = match d.open_dir(Path::new(".git")) {
            Ok(git) => match repo_dirs(&git)? {
                true => gitfile::read(&git, "HEAD", gitfile::REF_MAX)?,
                false => {
                    parts.pop()?;
                    continue;
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                parts.pop()?;
                continue;
            }
            // A file (a worktree's pointer), or a symlink, FIFO or anything else: never followed
            Err(_) => worktree_head(&root, folder, &parts, &gitfile::read(&d, ".git", gitfile::REF_MAX)?)?,
        };
        let r = head.trim().strip_prefix("ref: ")?.trim();
        return r.strip_prefix("refs/heads/").filter(|_| plain_ref(r)).map(str::to_string);
    }
}

/// P1: whether an open `.git` folder is a repo to git: `Some(true)` with real `objects/` and
/// `refs/` folders, `Some(false)` when either is missing (git then looks above), `None` when one
/// is there but not a real folder (a symlink git would follow: doubtful, so no answer).
fn repo_dirs(git: &Dir) -> Option<bool> {
    for sub in ["objects", "refs"] {
        match git.open_dir(Path::new(sub)) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(false),
            Err(_) => return None,
        }
    }
    Some(true)
}

/// `folder` canonicalized, to compare with typed paths and git's own `gitdir:` lines. On Windows
/// `canonicalize` adds a `\\?\` prefix that a plain `C:\...` or `C:/...` path (which git writes)
/// never starts with, so it is dropped again; on unix this is just `canonicalize`.
fn canonical_plain(folder: &Path) -> Option<PathBuf> {
    let c = folder.canonicalize().ok()?;
    #[cfg(windows)]
    {
        use std::path::Prefix;
        let mut parts = c.components();
        if let Some(Component::Prefix(pre)) = parts.next() {
            let plain = match pre.kind() {
                Prefix::VerbatimDisk(d) => Some(PathBuf::from(format!("{}:\\", d as char))),
                Prefix::VerbatimUNC(server, share) => Some(PathBuf::from(format!("\\\\{}\\{}\\", server.to_string_lossy(), share.to_string_lossy()))),
                _ => None,
            };
            if let Some(mut out) = plain {
                for part in parts.filter(|p| !matches!(p, Component::RootDir)) {
                    out.push(part);
                }
                return Some(out);
            }
        }
    }
    Some(c)
}

/// Q3: `cwd`'s parts below `folder`, when `cwd` names `folder` (as given, or with the person's
/// own symlinks resolved) or a folder below it with plain names only.
fn rel_inside(folder: &Path, cwd: &Path) -> Option<Vec<OsString>> {
    let canon = canonical_plain(folder);
    let rest = cwd.strip_prefix(folder).ok().or_else(|| cwd.strip_prefix(canon.as_deref()?).ok())?;
    rest.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .map(|c| match c {
            Component::Normal(p) => Some(p.to_os_string()),
            _ => None,
        })
        .collect()
}

fn joined(parts: &[OsString]) -> PathBuf {
    parts.iter().collect()
}

/// `HEAD` of the worktree whose `.git` file (holding `text`) is in `folder/<at>`. The file must
/// say `gitdir: <repo>/.git/worktrees/<name>`, relative to that folder or absolute.
///
/// **A4:** the gitdir must stay inside `folder`: an absolute one must start with `folder`, and
/// a relative one may not climb above it. It is resolved on the text, but a `..` only takes off
/// a part that opens as a real folder: the kernel and git take `link/..` to the parent of the
/// link's *target*, so a `..` over a symlink makes this `None` rather than read a different
/// `HEAD` than git would (F-3). The result is then opened by the same openat walk from `folder`,
/// so every part of it, `.git`, `worktrees` and `<name>` included, is a real folder.
fn worktree_head(root: &Dir, folder: &Path, at: &[OsString], text: &str) -> Option<String> {
    let gd = Path::new(text.trim().strip_prefix("gitdir:")?.trim());
    let (mut stack, rest): (Vec<OsString>, &Path) = if gd.is_absolute() {
        let canon = canonical_plain(folder);
        (Vec::new(), gd.strip_prefix(folder).ok().or_else(|| gd.strip_prefix(canon.as_deref()?).ok())?)
    } else {
        (at.to_vec(), gd)
    };
    for c in rest.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                // Above `folder` (A4), or over a part that isn't a real folder (F-3)
                if stack.is_empty() || root.open_dir(&joined(&stack)).is_err() {
                    return None;
                }
                stack.pop();
            }
            Component::Normal(p) => stack.push(p.to_os_string()),
            _ => return None,
        }
    }
    let [.., g, w, _] = &stack[..] else { return None };
    if g != ".git" || w != "worktrees" {
        return None;
    }
    gitfile::read(&root.open_dir(&joined(&stack)).ok()?, "HEAD", gitfile::REF_MAX)
}

/// The card's `prod_floor` object: `{kind, why, blast, also, needs_backup, space_id, space_name,
/// backup}`, and `beyond` once [`name_beyond`] looked at the rest of the call. Each step in `also` has a row "Also" in `blast`, with its own card's sentence
/// and a period.
/// `space_name` (0.12.14, null when the space has none) names the space on the card's Always allow.
pub async fn payload(db: &Database, space_id: &str, floor: &Floor, ctx: &DevCtx) -> Value {
    let mut v = serde_json::to_value(floor).unwrap_or_else(|_| json!({}));
    if let Some(rows) = v["blast"].as_array_mut() {
        rows.extend(floor.also.iter().map(|s| json!(["Also", format!("{}.", s.why)])));
    }
    v["space_id"] = json!(space_id);
    let name = db.get_space(&crate::db::spaces::SpaceId::new(space_id)).await.ok().flatten().map(|s| s.name);
    v["space_name"] = json!(name.filter(|n| !n.trim().is_empty()));
    v["backup"] = super::backup::state_of(db, space_id, ctx.no_data()).await;
    v
}

/// The branches checked out where the pushes in `command` run (`parsed` is [`pushes_in`] of it in
/// `folder`, the bot's own), each once; the bot's folder's when there are none kwant can follow.
/// Also whether `command` is one push after plain `cd`s joined by `&&`, so that it can run nowhere
/// else.
pub fn push_heads(parsed: &Parsed, command: &str, folder: &Path) -> (Vec<Option<String>>, bool) {
    let Parsed::Pushes(list) = parsed else { return (vec![head_branch(folder, folder)], false) };
    let mut heads: Vec<Option<String>> = Vec::new();
    for push in list {
        // A name the shell or git may read another way (`$APP`, `my\ app`) is no folder to look in
        let dir = push.dir.to_str().filter(|d| !d.contains(['$', '~', '*', '?', '[', '{', '"', '\'']) && !(cfg!(unix) && d.contains('\\')));
        let head = dir.and_then(|d| head_branch(folder, &folder.join(d)));
        if !heads.contains(&head) {
            heads.push(head);
        }
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || " \t-_./@+:=\"'&".contains(c);
    let steps: Vec<&str> = command.split("&&").collect();
    let cds = steps[..steps.len() - 1].iter().all(|s| {
        let w: Vec<&str> = s.split_whitespace().collect();
        quoted_cd(s).is_some() || matches!(w.as_slice(), ["cd", d] if !d.starts_with('-') && !d.contains(['"', '\'']))
    });
    let one = steps.iter().all(|s| !s.contains('&')) && command.split_whitespace().filter(|w| w.contains("push")).count() == 1;
    let git = steps.last().is_some_and(|s| s.split_whitespace().next().is_some_and(|w| w == "git"));
    (heads, cds && one && git && command.chars().all(plain))
}

/// The branches a card judges `command` by: those of [`push_heads`], and the bot's own folder's
/// (in `ctx`) unless the push can't run there.
fn card_heads(command: &str, folder: &Path, ctx: &DevCtx) -> Vec<Option<String>> {
    let (mut heads, only) = push_heads(&pushes_in(command, Some(folder)), command, folder);
    if !only && !heads.contains(&ctx.head_branch) {
        heads.push(ctx.head_branch.clone());
    }
    heads
}

/// What `judge` finds with each of `heads` as the checked-out branch, put together: a push asks
/// when any folder it may run in is on a protected branch.
pub fn over_heads(heads: &[Option<String>], ctx: &DevCtx, judge: impl Fn(&DevCtx) -> Option<Floor>) -> Option<Floor> {
    let found = heads.iter().filter_map(|h| judge(&DevCtx { head_branch: h.clone(), ..ctx.clone() }));
    found.reduce(Floor::merge)
}

/// The floor for a tool call (an MCP tool, or one of claude's own), with its payload.
pub async fn for_call(db: &Database, req: &ToolApprovalRequest) -> Option<(Floor, Value)> {
    for_turn_call(db, req, None).await
}

/// [`for_call`] for a call to the turn's server with this id: its production mark is found by the
/// id, and counts under the name the turn knows the server by.
pub async fn for_turn_call(db: &Database, req: &ToolApprovalRequest, server_id: Option<&str>) -> Option<(Floor, Value)> {
    let (space_id, ctx) = ctx_for_call(db, req, server_id).await?;
    let floor = match shell_call(req) {
        (Some(cwd), Some(command)) => over_heads(&card_heads(command, cwd, &ctx), &ctx, |c| prod_floor::reason(req, c))?,
        _ => prod_floor::reason(req, &ctx)?,
    };
    let p = payload(db, &space_id, &floor, &ctx).await;
    Some((floor, p))
}

/// The folder a call runs in and, for a shell, its command.
fn shell_call(req: &ToolApprovalRequest) -> (Option<&Path>, Option<&str>) {
    let cwd = req.builtin.as_ref().and_then(|b| b.cwd.as_deref()).map(Path::new);
    let shell = if req.builtin.is_some() { req.tool == "Bash" } else { req.tool == "execute_shell" };
    (cwd, req.arguments["command"].as_str().filter(|_| shell))
}

/// The Dev mode context a call is judged in, and its space.
async fn ctx_for_call(db: &Database, req: &ToolApprovalRequest, server_id: Option<&str>) -> Option<(String, DevCtx)> {
    // The call's folder is the turn's own folder, set by the host (`PermissionSession::cwd`),
    // never one the bot names, so it is the bot folder too
    let cwd = req.builtin.as_ref().and_then(|b| b.cwd.as_deref()).map(Path::new);
    let (space_id, mut ctx) = ctx_for_kwant(db, &req.kwant_id, cwd.map(|c| (c, c))).await?;
    if let Some(id) = server_id {
        let marked = db.prod_connections(&space_id).await.unwrap_or_default();
        let known = ctx.prod_connections.iter().any(|name| name.eq_ignore_ascii_case(&req.server));
        if !known && marked.iter().any(|m| m.strip_prefix("mcp:") == Some(id)) {
            ctx.prod_connections.push(req.server.clone());
        }
    }
    Some((space_id, ctx))
}

/// The floor for a command kwant's own shell runs for a bot (`execute_shell`).
pub async fn for_shell(db: &Database, kwant_id: &str, command: &str, cwd: &Path) -> Option<(Floor, Value)> {
    // kwant's shell runs in the bot's own folder (`execute_tool` picks it), so it is both
    let (space_id, ctx) = ctx_for_kwant(db, kwant_id, Some((cwd, cwd))).await?;
    let floor = over_heads(&card_heads(command, cwd, &ctx), &ctx, |c| prod_floor::shell_reason(command, c))?;
    let p = payload(db, &space_id, &floor, &ctx).await;
    Some((floor, p))
}

/// Whether this card's step may be allowed without a backup when the person says so. Since
/// 0.12.14 every floor card may: a backup is suggested, never required (22f allowed only a deploy
/// kwant guessed changed the database).
pub fn may_skip_backup(floor: &Value) -> bool {
    floor.is_object()
}

/// The bot-wide "Always allow" a floor card offers: one floor kind in one space, for the card's
/// bot (the grant store keys on the bot). Target `<space_id>:<kind>`, such as
/// `spc_1:destructive`. None without a space or a known kind, on a card about more than one kind
/// of step, and on one whose call does something besides its step ([`name_beyond`]): it never
/// saves more than the card says.
pub fn grant_key(floor: &Value) -> Option<RiskKey> {
    if floor["beyond"].as_array().is_some_and(|b| !b.is_empty()) {
        return None;
    }
    let mut keys = grant_keys(floor)?;
    keys.pop().filter(|_| keys.is_empty())
}

/// The grants that together cover every step of a floor card, one per kind. None when a kind or
/// the space can't be read, or the card doesn't say whether it has other steps (made before
/// 0.12.45).
fn grant_keys(floor: &Value) -> Option<Vec<RiskKey>> {
    let space = floor["space_id"].as_str().filter(|s| !s.is_empty() && !s.contains(':'))?;
    let mut keys: Vec<RiskKey> = Vec::new();
    for step in std::iter::once(floor).chain(floor["also"].as_array()?) {
        let kind = step["kind"].as_str().filter(|k| prod_floor::FLOOR_KINDS.contains(k))?;
        let key = RiskKey::new(crate::mcp::risk_key::PROD_FLOOR, &format!("{space}:{kind}"))?;
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Some(keys)
}

/// Whether the person's Always allow, for this bot or its team, covers every kind of step on this
/// floor card: the audit the step keeps when it runs without one ([`grant_audit`], with the other
/// kinds' in `also`). None when any kind isn't covered, when the call does something besides these
/// steps, and when nobody looked whether it does ([`name_beyond`]).
pub async fn allowed_by_grants(broker: &PermissionBroker, kwant_id: &str, floor: &Value) -> Option<Value> {
    if !floor["beyond"].as_array()?.is_empty() {
        return None;
    }
    let mut audits = Vec::new();
    for key in grant_keys(floor)? {
        let mut audit = grant_audit(&key);
        if !broker.is_allowed_bot_wide(kwant_id, &key).await {
            if !broker.is_allowed_team_wide(kwant_id, &key).await {
                return None;
            }
            audit["scope"] = json!("team");
        }
        audits.push(audit);
    }
    let mut first = (!audits.is_empty()).then(|| audits.remove(0))?;
    if !audits.is_empty() {
        first["also"] = json!(audits);
    }
    Some(first)
}

/// The rows a card gets for what its call does besides its production steps, after the floor's own
/// rows: one [`ALSO_ROW`] a part, then how many more there are, then why no Always allow is offered.
pub const ALSO_ROW: &str = "Also";
const ALWAYS_ROW: (&str, &str) = ("Always allow", "It covers only the kind of step named at the top, so it isn't offered here.");
/// How many other parts are named, and how long each may be: the app shows a row of at most 400
/// characters.
const ALSO_SHOWN: usize = 3;
const ALSO_CHARS: usize = 300;

/// Writes what the call does besides its production steps (`beyond`, from [`beyond_call`] or
/// [`beyond_shell`]) into its floor card: the sentences in `beyond`, and the rows for them. An
/// "Always allow" is for the kind of step the card names, so a call that does more asks and its
/// card says why it offers none.
pub fn name_beyond(card: &mut Value, beyond: &[String]) {
    let mut said: Vec<String> = Vec::new();
    for line in beyond.iter().map(|b| sentence(b)) {
        if !said.contains(&line) {
            said.push(line);
        }
    }
    let other_parts = grant_keys(card).is_some_and(|kinds| kinds.len() > 1 || !said.is_empty());
    if let Some(rows) = card["blast"].as_array_mut() {
        rows.extend(said.iter().take(ALSO_SHOWN).map(|line| json!([ALSO_ROW, line])));
        match said.len().saturating_sub(ALSO_SHOWN) {
            0 => {}
            1 => rows.push(json!([ALSO_ROW, "1 more thing."])),
            n => rows.push(json!([ALSO_ROW, format!("{n} more things.")])),
        }
        if other_parts {
            rows.push(json!([ALWAYS_ROW.0, ALWAYS_ROW.1]));
        }
    }
    card["beyond"] = json!(said);
}

/// A reason as its own sentence on a card. A name in backticks stands bare at the start and in
/// quotation marks after it; "it", "its" and "the" at the start become a sentence's, and the app
/// has its own name.
fn sentence(reason: &str) -> String {
    let mut out = String::new();
    for (i, part) in reason.split('`').enumerate() {
        match (i % 2 == 1, out.is_empty()) {
            (true, true) => out.push_str(part),
            (true, false) => out.push_str(&format!("“{part}”")),
            (false, _) => out.push_str(&part.replace("kwnt", "kwant")),
        }
    }
    if !reason.starts_with('`') {
        for (from, to) in [("it ", "This command "), ("its ", "This command's "), ("the ", "The ")] {
            if let Some(rest) = out.strip_prefix(from) {
                out = format!("{to}{rest}");
                break;
            }
        }
    }
    match out.char_indices().nth(ALSO_CHARS) {
        Some((end, _)) => {
            let cut = out[..end].trim_end();
            let open = cut.matches('“').count() > cut.matches('”').count();
            format!("{cut}…{}", if open { "”" } else { "" })
        }
        None if out.ends_with('.') => out,
        None => out + ".",
    }
}

/// Why a call through an app isn't covered: its tool runs any code, or doesn't show what it runs.
const ANY_CODE: &str = "This tool can run any code";
const UNCLEAR: &str = "kwant can't tell exactly what this tool will do";

/// What a call at the floor ([`for_turn_call`]) does besides its production steps, one reason for
/// each part that "Ask only when risky" would ask about; empty when an Always allow for its steps
/// covers all of it. `floor`: what the card names; a step of another kind is such a part too, also
/// when the card missed it. `own` tells which of an app call's actions have an answer of their own.
pub async fn beyond_call<F, Fut>(db: &Database, req: &ToolApprovalRequest, server_id: Option<&str>, floor: &Floor, own: F) -> Vec<String>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    use crate::mcp::app_actions::{self, Covers};
    let Some((_, ctx)) = ctx_for_call(db, req, server_id).await else { return vec![shell_risk::UNREADABLE.into()] };
    match shell_call(req) {
        (Some(cwd), Some(command)) => beyond_here(command, cwd, &ctx, true, floor).await,
        _ => match app_actions::covers(&req.server, &req.tool, &req.arguments) {
            // One tool doing one thing is the step; a shell of an app is read like one
            Covers::Tool => {
                let there = DevCtx { work: None, ..ctx };
                let commands: Vec<&str> = ["command", "cmd", "script"].iter().filter_map(|k| req.arguments[*k].as_str()).collect();
                // Over a production connection every command counts, not only one that is a step by itself
                let marked = prod_floor::production_connection(&req.server, &req.tool, &req.arguments, &there.prod_connections).is_some();
                let shell = (marked && !commands.is_empty()) || commands.iter().any(|c| prod_floor::shell_reason(c, &there).is_some());
                // Calls of its own under a name kwant doesn't know, or SQL that also does something else
                if req.arguments["tools"].as_array().is_some_and(|t| !t.is_empty()) || (!shell && prod_floor::sql_does_more(&req.tool, &req.arguments)) {
                    return vec![UNCLEAR.into()];
                }
                if !shell {
                    return if marked && holds_command(&req.tool, &req.arguments) { vec![UNCLEAR.into()] } else { Vec::new() };
                }
                if req.arguments.as_object().is_some_and(|o| o.iter().any(|(k, v)| may_run_more(k, v))) {
                    return vec![UNCLEAR.into()];
                }
                let finder = || prod_floor::step_finder(there.clone(), vec![there.head_branch.clone()], false, floor.kinds().collect(), false, |_| None);
                commands.into_iter().flat_map(|c| shell_risk::remote_beyond(c, finder())).collect()
            }
            Covers::Actions(actions) => {
                let mut beyond = Vec::new();
                for action in actions {
                    if !action_is_step(req, &action, &ctx, floor) && !own(action.clone()).await {
                        beyond.push(app_actions::action_words(&action));
                    }
                }
                beyond
            }
            Covers::AnyCode => vec![ANY_CODE.into()],
            Covers::Unclear | Covers::Helpers => vec![UNCLEAR.into()],
        },
    }
}

/// Whether a field beside an app shell's command could hold more commands: a list or an object with
/// something in it, a text of several words that isn't a description, or a field named for it.
fn may_run_more(key: &str, value: &Value) -> bool {
    // Only these, written so, are read as commands
    let read = matches!(key, "command" | "cmd" | "script");
    let words = prod_floor::words(key);
    let key = key.to_lowercase();
    match value {
        _ if read => !value.is_string(),
        Value::String(t) if t.trim().is_empty() => false,
        Value::String(t) => {
            let runs = ["command", "cmd", "script", "stdin", "input", "code", "exec"].iter().any(|w| key.contains(w)) && words.last().is_none_or(|w| w != "timeout")
                || words.iter().any(|w| matches!(w.as_str(), "run" | "before" | "after" | "then" | "hook" | "env"));
            let said = matches!(key.as_str(), "description" | "reason" | "explanation" | "title" | "thought" | "summary" | "intent" | "purpose" | "comment");
            !said && (runs || t.trim().contains(char::is_whitespace))
        }
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => false,
    }
}

/// Whether a field named for a command (`commands`, `shellCommand`, `argv`, also inside another field)
/// holds one. In a tool named for a shell (`ssh_exec`, `interact_with_process`) more names count.
fn holds_command(tool: &str, v: &Value) -> bool {
    const SHELLS: &[&str] = &["ssh", "shell", "bash", "exec", "execute", "command", "commands", "cmd", "terminal", "console", "script", "kubectl"];
    const COMMANDS: &[&str] = &["command", "commands", "cmd", "cmds", "script", "scripts", "cmdline", "argv", "exec", "shell", "bash", "sh", "stdin"];
    const IN_A_SHELL: &[&str] =
        &["input", "code", "args", "run", "execute", "text", "line", "program", "entrypoint", "keys", "data", "body", "payload", "query", "statement", "operation"];
    let of = |words: &[String], list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let words = prod_floor::words(tool);
    // `process_payment` runs none, and what `exec_sql` runs is read as SQL
    let shell = (of(&words, SHELLS) || words.iter().skip(1).any(|w| w == "process")) && !of(&words, &["sql", "query", "database", "db"]);
    let named = |key: &str| {
        let words = prod_floor::words(key);
        (of(&words, COMMANDS) || (shell && of(&words, IN_A_SHELL))) && !words.last().is_some_and(|w| matches!(w.as_str(), "id" | "name" | "timeout"))
    };
    let filled = |v: &Value| match v {
        Value::String(t) => !t.trim().is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => false,
    };
    match v {
        Value::Object(o) => o.iter().any(|(k, v)| (named(k) && filled(v)) || holds_command(tool, v)),
        Value::Array(a) => a.iter().any(|v| holds_command(tool, v)),
        _ => false,
    }
}

/// [`beyond_call`] for a command kwant's own shell runs ([`for_shell`]).
pub async fn beyond_shell(db: &Database, kwant_id: &str, command: &str, cwd: &Path, floor: &Floor) -> Vec<String> {
    match ctx_for_kwant(db, kwant_id, Some((cwd, cwd))).await {
        Some((_, ctx)) => beyond_here(command, cwd, &ctx, false, floor).await,
        None => vec![shell_risk::UNREADABLE.into()],
    }
}

/// `shell_risk::beyond_steps` for a command run in `cwd` on this computer. It may look up a host
/// name, so it runs off the async workers.
async fn beyond_here(command: &str, cwd: &Path, ctx: &DevCtx, light: bool, floor: &Floor) -> Vec<String> {
    let named: Vec<_> = floor.kinds().collect();
    let (command, cwd, ctx) = (command.to_string(), cwd.to_path_buf(), ctx.clone());
    let judged = tokio::task::spawn_blocking(move || {
        let folder = cwd.canonicalize().ok()?;
        let heads = card_heads(&command, &cwd, &ctx);
        let whole = prod_floor::only_here(&command);
        let chained = prod_floor::chained(&command);
        let steps = || {
            let own = cwd.clone();
            prod_floor::step_finder(ctx.clone(), heads.clone(), whole, named.clone(), chained, move |dir| head_branch(&own, &canonical_plain(dir)?))
        };
        Some(shell_risk::beyond_steps(&command, &Places::around(&folder), light, &steps))
    });
    judged.await.ok().flatten().unwrap_or_else(|| vec![shell_risk::UNREADABLE.into()])
}

/// Whether one action of an app call is a production step by itself, of a kind the card names,
/// judged as a call of its own with every item of `tools` that names it.
fn action_is_step(req: &ToolApprovalRequest, action: &str, ctx: &DevCtx, floor: &Floor) -> bool {
    let named: Vec<_> = floor.kinds().collect();
    let one = |arguments: Value| {
        let marked = || prod_floor::production_connection(&req.server, &req.tool, &arguments, &ctx.prod_connections).is_some();
        let more = prod_floor::sql_does_more(&req.tool, &arguments) || (holds_command(action, &arguments) && marked());
        !more && prod_floor::reason(&ToolApprovalRequest { arguments, ..req.clone() }, ctx).is_some_and(|f| f.unnamed(&named).is_none())
    };
    match req.arguments["tools"].as_array() {
        Some(tools) => tools.iter().filter(|t| t["tool_slug"] == action).all(|t| one(json!({"tools": [t]}))),
        None => one(req.arguments.clone()),
    }
}

#[cfg(test)]
mod beyond_tests {
    use super::*;

    /// The rows of the card of `command`, which also does `beyond`, and the answer it offers.
    fn card(command: &str, beyond: &[&str]) -> (Value, Option<RiskKey>) {
        let ctx = DevCtx { branch: "main".into(), ..DevCtx::default() };
        let mut card = serde_json::to_value(prod_floor::shell_reason(command, &ctx).unwrap()).unwrap();
        card["space_id"] = json!("spc_1");
        name_beyond(&mut card, &beyond.iter().map(|b| b.to_string()).collect::<Vec<_>>());
        let key = grant_key(&card);
        (card, key)
    }

    fn rows(card: &Value) -> Vec<(&str, &str)> {
        card["blast"].as_array().unwrap().iter().map(|r| (r[0].as_str().unwrap(), r[1].as_str().unwrap())).collect()
    }

    #[test]
    fn one_step_offers_its_answer_and_adds_no_row() {
        let (card, key) = card("git push origin main", &[]);
        assert_eq!(key.unwrap().target, "spc_1:push_main");
        assert_eq!(rows(&card), [("What changes", "New commits land on main.")]);
    }

    #[test]
    fn a_call_that_does_more_names_each_part_and_offers_nothing() {
        let (card, key) = card("git push origin main", &["`curl` sends a POST request", "it changes something outside the space's folders", "`curl` sends a POST request"]);
        assert_eq!(key, None);
        assert_eq!(
            rows(&card),
            [
                ("What changes", "New commits land on main."),
                ("Also", "curl sends a POST request."),
                ("Also", "This command changes something outside the space's folders."),
                ("Always allow", "It covers only the kind of step named at the top, so it isn't offered here."),
            ]
        );
    }

    #[test]
    fn a_field_beside_a_command_can_hold_more_commands() {
        for (key, value) in [("command", json!("x y")), ("cwd", json!("/srv")), ("timeout", json!(5)), ("env", json!({})), ("args", json!([])), ("description", json!("Push the fix")), ("summary", json!("Push the fix")), ("exec_timeout", json!("30s"))] {
            assert!(!may_run_more(key, &value), "{key}");
        }
        for (key, value) in [("commands", json!(["curl x"])), ("pre_command", json!("./x.sh")), ("after", json!("curl x")), ("env", json!({"A": "b"})), ("cmd", json!(["curl", "x"])), ("Command", json!("reboot")), ("after", json!("./x.sh")), ("env", json!("PATH=/tmp"))] {
            assert!(may_run_more(key, &value), "{key}");
        }
    }

    /// Two repositories, one inside the other: a push that names no branch goes by the one it runs in,
    /// and the answer for main covers only main.
    #[tokio::test]
    async fn a_push_answer_goes_by_the_branch_of_each_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let own = tmp.path().join("own");
        let repo = |dir: &Path, head: &str| {
            for sub in ["objects", "refs"] {
                std::fs::create_dir_all(dir.join(".git").join(sub)).unwrap();
            }
            std::fs::write(dir.join(".git/HEAD"), head).unwrap();
        };
        let (main, next) = ("ref: refs/heads/main\n", "ref: refs/heads/next\n");
        let covered = |command: &str| {
            let ctx = DevCtx { branch: "main".into(), head_branch: head_branch(&own, &own), ..DevCtx::default() };
            let (command, own) = (command.replace("OWN", &own.to_string_lossy()), own.clone());
            async move {
                let floor = prod_floor::shell_reason("git push origin main", &ctx).unwrap();
                let light = beyond_here(&command, &own, &ctx, true, &floor).await.is_empty();
                assert_eq!(beyond_here(&command, &own, &ctx, false, &floor).await.is_empty(), light, "{command}: both shells");
                light
            }
        };
        repo(&own, main);
        repo(&own.join("app"), next);
        for command in ["git push", "git push origin main && cd app && git push origin main", "cd app && git status && cd .. && git push", "git push 2>&1 | tail -3"] {
            assert!(covered(command).await, "{command}");
        }
        for command in [
            "cd app && git push",
            "git push origin main; cd app; git push",
            "cd app; git push origin main; git push",
            "git push && git -C app push",
            "git push && cd app && git push -u origin +HEAD:",
            // `cd` may have failed, or gone where kwant can't follow
            "cd app; cd ..; git push",
            "cd nope; git push",
            "command cd app && git push",
        ] {
            assert!(!covered(command).await, "{command}");
        }
        repo(&own.join("app"), main);
        for command in ["cd app && git push", "cd app; git push", "git -C app push && git push", "git push origin main; cd app; git push"] {
            assert!(covered(command).await, "{command}");
        }
        // The bot's own folder is no repository, as most are: only the push's own folder counts
        std::fs::remove_dir_all(own.join(".git")).unwrap();
        let quiet = ["cd app && git push 2>&1 | tail -5", "cd app && git push 2>&1", "cd app && git push; echo done", "git -C app push 2>&1", "git -C app push origin HEAD"];
        for command in quiet {
            assert!(covered(command).await, "{command}");
        }
        assert!(!covered("git push").await && !covered("cd app; git push").await);
        repo(&own.join("app"), next);
        for command in quiet {
            assert!(!covered(command).await, "{command}");
        }
        repo(&own.join("app"), main);
        // A detached head is no branch of the card's
        repo(&own, "0123456789012345678901234567890123456789\n");
        assert!(!covered("git push").await && covered("git push origin main").await);
        #[cfg(unix)]
        assert!(covered("cd OWN/app && git push").await);
    }

    #[test]
    fn a_field_named_for_a_command_holds_one() {
        for args in [json!({"command": "reboot"}), json!({"commands": ["reboot"]}), json!({"params": {"shellCommand": "reboot"}}), json!({"steps": [{"cmd": "reboot"}]})] {
            assert!(holds_command("restart_app", &args), "{args}");
        }
        for key in ["exec", "run", "shell", "bash", "cmdline", "argv", "args", "input", "stdin", "code"] {
            for value in [json!("reboot"), json!(["reboot"])] {
                assert!(holds_command("ssh_exec", &json!({ key: value })), "{key} {value}");
            }
        }
        assert!(holds_command("ssh_exec", &json!({"steps": [{"run": "reboot"}]})) && holds_command("interact_with_process", &json!({"pid": 7, "input": "reboot"})));
        for (tool, args) in [("apply_coupon", json!({"code": "SPRING"})), ("process_payment", json!({"data": {"id": 7}})), ("exec_sql", json!({"query": "SELECT 1"})), ("ssh_exec", json!({"host": "demo", "run_id": "7"}))] {
            assert!(!holds_command(tool, &args), "{tool} {args}");
        }
        for args in [json!({"command": ""}), json!({"commands": []}), json!({"description": "runs the script"}), json!({"script_id": "7", "command_timeout": "5s"}), json!({"title": "command"})] {
            assert!(!holds_command("restart_app", &args), "{args}");
        }
    }

    /// Several kinds of step are the reason too, with nothing else in the call.
    #[test]
    fn a_card_about_two_kinds_says_why_it_offers_nothing() {
        let (card, key) = card("git push origin main && ./deploy.sh", &[]);
        assert_eq!(key, None);
        assert_eq!(rows(&card).last().unwrap().0, "Always allow", "{card}");
    }

    #[test]
    fn what_is_left_out_is_counted() {
        let last = |n: usize| {
            let whys: Vec<String> = (0..n).map(|i| format!("it runs {i}")).collect();
            let (card, _) = card("git push origin main", &whys.iter().map(String::as_str).collect::<Vec<_>>());
            assert_eq!(card["beyond"].as_array().unwrap().len(), n);
            rows(&card).iter().rev().nth(1).unwrap().1.to_string()
        };
        assert_eq!([last(3), last(4), last(5)], ["This command runs 2.", "1 more thing.", "2 more things."]);
    }

    /// Only a call that was looked at runs on a stored answer.
    #[tokio::test]
    async fn a_call_nobody_looked_at_does_not_run_on_an_answer() {
        let broker = PermissionBroker::new();
        let (mut card, key) = card("git push origin main", &[]);
        broker.allow_bot_wide("b", &key.unwrap(), "Bash").await;
        assert!(allowed_by_grants(&broker, "b", &card).await.is_some());
        card["beyond"] = json!(["curl sends a POST request."]);
        assert!(allowed_by_grants(&broker, "b", &card).await.is_none());
        card.as_object_mut().unwrap().remove("beyond");
        assert!(allowed_by_grants(&broker, "b", &card).await.is_none());
    }

    #[test]
    fn a_reason_reads_as_a_sentence() {
        for (reason, said) in [
            ("`curl` sends a POST request", "curl sends a POST request."),
            ("it names `~/x/kwnt.db`, outside the space's folders", "This command names “~/x/kwnt.db”, outside the space's folders."),
            ("its tar archive is on another computer", "This command's tar archive is on another computer."),
            ("the `awk` program could run commands or write files", "The “awk” program could run commands or write files."),
            ("kwnt can't tell where `$X`", "kwant can't tell where “$X”."),
            ("`it` is given `-c`, which isn't a plain GET kwnt knows", "it is given “-c”, which isn't a plain GET kwant knows."),
            (shell_risk::UNREADABLE, "kwant can't read every part of this command, so it may do more than this card says."),
            ("Slack: send message", "Slack: send message."),
        ] {
            assert_eq!(sentence(reason), said);
        }
        // The app cuts a longer row
        let long = sentence(&format!("it names `{}`", "é".repeat(500)));
        assert!(long.chars().count() <= 400 && long.ends_with("…”"), "{long}");
    }
}

/// The audit a step that ran on its floor grant keeps (`prod_floor.allowed_by_grant`), with no card.
pub fn grant_audit(key: &RiskKey) -> Value {
    json!({"by": "always_allow", "target": key.target, "label": key.label(), "at": super::now()})
}

/// Why **Allow** is refused on this card now, or `None`: the card carries a `prod_floor` that
/// suggests a backup, the space has no `ok` backup at most 10 minutes old, and the person didn't
/// say "Allow without a backup". Checked when the person answers, not when the card was made, so
/// a backup taken in between counts and one that went old doesn't.
///
/// `without_backup` is the person's "Allow without a backup", valid on every floor card. A plain
/// Allow is refused with `code: "needs_backup"` and `can_allow_without_backup: true`, so the card
/// (and Telegram's text) offers that way forward. Only the app's own route passes `true`: it is
/// person-only (`auth::person_only`), and Telegram never does.
pub async fn allow_refusal(db: &Database, details: &Value, without_backup: bool) -> Option<Value> {
    allow_check(db, details, without_backup).await.err()
}

/// [`allow_refusal`] as one check: `Ok(true)` when Allow goes through **because** of
/// `without_backup` (no fresh backup, so it is recorded as such), `Ok(false)` when it goes through
/// anyway, `Err(refusal)` when it is refused.
pub async fn allow_check(db: &Database, details: &Value, without_backup: bool) -> Result<bool, Value> {
    let Some(f) = details.get("prod_floor") else { return Ok(false) };
    if f["needs_backup"] != true {
        return Ok(false);
    }
    let Some(space_id) = f["space_id"].as_str() else { return Ok(false) };
    let (_, ok) = db.latest_dev_backups(space_id).await.unwrap_or((None, None));
    if super::backup::is_fresh(ok.as_ref(), super::now()) {
        return Ok(false);
    }
    if without_backup && may_skip_backup(f) {
        return Ok(true);
    }
    let backup = super::backup::state_of(db, space_id, false).await;
    Err(json!({
        "error": "No backup from the last 10 minutes. A backup is suggested, not required: allow it without one, or back up first.",
        "code": "needs_backup",
        "backup": backup,
        "can_allow_without_backup": may_skip_backup(f),
    }))
}

/// The audit line on the card's own record: `prod_floor.allowed_without_backup`.
pub const WITHOUT_BACKUP_LINE: &str = "Allowed without a backup by you";

/// Records on the approval itself that the person allowed it without a backup, where every
/// answer is kept (`approvals.parameters`), and in the server log.
pub async fn record_without_backup(db: &Database, ticket_id: &str, details: &Value, via: Option<&str>) {
    let mut d = details.clone();
    d["prod_floor"]["allowed_without_backup"] = json!({
        "by": "person",
        "via": via.unwrap_or("app"),
        "at": super::now(),
        "line": WITHOUT_BACKUP_LINE,
    });
    if let Err(e) = db.update_approval_parameters(ticket_id, &d.to_string()).await {
        tracing::warn!(ticket = %ticket_id, error = %e, "floor: couldn't record Allow without a backup");
    }
    tracing::warn!(
        ticket = %ticket_id,
        space = %details["prod_floor"]["space_id"].as_str().unwrap_or(""),
        kwant = %details["kwant_id"].as_str().unwrap_or(""),
        floor = %details["prod_floor"]["kind"].as_str().unwrap_or(""),
        "floor: {WITHOUT_BACKUP_LINE}"
    );
}

/// The card's `backup` object for a space now, as `payload` builds it: `no_data` follows the
/// space's deploy hint the same way [`ctx_for_kwant`] reads it.
pub async fn backup_state(db: &Database, space_id: &str) -> Value {
    let mode = db.dev_mode(space_id).await.ok().flatten();
    let repos = db.dev_repos(space_id).await.unwrap_or_default();
    let deploy_hint = repos.iter().find_map(|r| r.deploy_hint.clone()).or(mode.and_then(|m| m.deploy_hint));
    let ctx = DevCtx { deploy_hint, ..DevCtx::default() };
    super::backup::state_of(db, space_id, ctx.no_data()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::prod_floor::FloorKind;

    #[test]
    fn marks_become_server_names_and_slugs() {
        let marked = vec!["mcp:srv_1".to_string(), "mcp:gone".into(), "composio:github".into(), "account:p1".into()];
        let names = prod_names(&marked, [("srv_1", "cloudflare"), ("srv_2", "notion")].into_iter());
        assert_eq!(names, ["cloudflare", "github"]);
    }

    /// The shell of a bot in a team folder: its own test folder goes without a question, the
    /// team's uploads and the whole folder ask.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_delete_is_judged_from_the_bots_work_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(&tmp.path().join("db")).await.unwrap();
        let space = crate::db::spaces::SpaceId::default_space();
        let bot = serde_json::from_value(json!({
            "name": "Demo", "title": "", "persona_prompt": "", "avatar_sprite": "a", "driver_type": "codex", "preferred_model": "m",
        }))
        .unwrap();
        let id = db.create_kwant(&space, &bot).await.unwrap().id;
        db.put_dev_mode(space.as_str(), true, "demo-org/demo-app", "main", None, None).await.unwrap();
        let root = tmp.path().canonicalize().unwrap().join("data");
        let team = root.join("workspaces/Acme Studio");
        std::fs::create_dir_all(&team).unwrap();
        std::fs::create_dir_all(root.join("bot-workspaces")).unwrap();
        for (below, asks) in [("/.e2e-shots", false), ("/uploads", true), ("", true)] {
            let cmd = format!("rm -rf \"{}{below}\"", team.display());
            assert_eq!(for_shell(&db, &id, &cmd, &team).await.is_some(), asks, "{cmd}");
        }
        // The whole folder is named with its space
        let (floor, _) = for_shell(&db, &id, &format!("rm -rf '{}'", team.display()), &team).await.unwrap();
        assert!(floor.why.contains("everything in") && floor.why.contains("Acme Studio"), "{}", floor.why);
    }

    #[test]
    fn the_checked_out_branch_is_read_from_head() {
        let root = std::env::temp_dir().join(format!("kwnt-dev-head-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(root.join(".git/objects")).unwrap();
        std::fs::create_dir_all(root.join(".git/refs")).unwrap();
        std::fs::create_dir_all(root.join("src/deep")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/lin-dev-core\n").unwrap();
        assert_eq!(in_tmp(&root.join("src/deep")).as_deref(), Some("lin-dev-core"));
        std::fs::write(root.join(".git/HEAD"), "3ca2bf7aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n").unwrap();
        assert_eq!(in_tmp(&root), None, "a detached head can't be told");
        // A worktree's `.git` file
        let wt = root.join("wt");
        std::fs::create_dir_all(root.join(".git/worktrees/wt")).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", root.join(".git/worktrees/wt").display())).unwrap();
        std::fs::write(root.join(".git/worktrees/wt/HEAD"), "ref: refs/heads/release/0.7\n").unwrap();
        assert_eq!(in_tmp(&wt).as_deref(), Some("release/0.7"));
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(in_tmp(Path::new("/nonexistent/kwnt-dev")), None);
    }

    /// [`head_branch`] with the whole temp folder as the bot folder, so these cases only test the
    /// walk inside it (Q3 and A4 have their own tests below).
    fn in_tmp(cwd: &Path) -> Option<String> {
        head_branch(&std::env::temp_dir(), cwd)
    }

    /// A repo with `.git/HEAD` on `lin-dev-core` in a temp folder.
    fn head_repo() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("repo");
        std::fs::create_dir_all(root.join(".git/objects")).unwrap();
        std::fs::create_dir_all(root.join(".git/refs")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/lin-dev-core\n").unwrap();
        (d, root)
    }

    /// `<tmp>/bot` on `bot`, with the repos `app` and `my app` on `app` and `side` on `feat/y` in it.
    fn repos(bot: &str, app: &str) -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("bot");
        for (at, branch) in [("", bot), ("app", app), ("my app", app), ("side", "feat/y")] {
            let git = folder.join(at).join(".git");
            std::fs::create_dir_all(git.join("objects")).unwrap();
            std::fs::create_dir_all(git.join("refs")).unwrap();
            std::fs::write(git.join("HEAD"), format!("ref: refs/heads/{branch}\n")).unwrap();
        }
        (d, folder)
    }

    /// What the card asks about `command`, and what the check before a push leaves to it.
    fn asked(command: &str, folder: &Path) -> (Option<FloorKind>, Option<FloorKind>) {
        let ctx = DevCtx { branch: "main".into(), head_branch: head_branch(folder, folder), ..Default::default() };
        let judge = |heads: &[Option<String>]| over_heads(heads, &ctx, |c| prod_floor::shell_reason(command, c)).map(|f| f.kind);
        (judge(&card_heads(command, folder, &ctx)), judge(&push_heads(&pushes_in(command, Some(folder)), command, folder).0))
    }

    const MAIN: Option<FloorKind> = Some(FloorKind::PushMain);

    #[test]
    fn a_push_is_judged_where_it_runs() {
        let (_d, folder) = repos("feat/x", "main");
        for end in ["push origin HEAD", "push origin @", "push origin", "push", "push -u origin HEAD"] {
            for cmd in [
                format!("cd app && git {end}"),
                format!("cd ./app/ && git {end}"),
                format!("cd \"my app\" && git {end}"),
                format!("cd 'my app' && git {end}"),
                format!("git -C app {end}"),
                format!("git -C \"my app\" {end}"),
                format!("git -C 'my app' {end}"),
                format!("cd side && cd ../app && git {end}"),
                format!("cd app; git {end}"),
                format!("(cd app && git {end})"),
            ] {
                assert_eq!(asked(&cmd, &folder), (MAIN, MAIN), "{cmd}");
            }
            for cmd in [format!("git {end}"), format!("cd side && git {end}"), format!("git -C side {end}")] {
                assert_eq!(asked(&cmd, &folder), (None, None), "{cmd}");
            }
            // A folder only the shell can name could be on any branch
            for cmd in [format!("cd $APP && git {end}"), format!("cd a* && git {end}")] {
                assert_eq!(asked(&cmd, &folder).0, MAIN, "{cmd}");
            }
            if cfg!(unix) {
                assert_eq!(asked(&format!("cd my\\ app && git {end}"), &folder).0, MAIN, "{end}");
            }
        }
    }

    #[test]
    fn a_push_elsewhere_is_not_about_the_bots_own_folder() {
        let (_d, folder) = repos("main", "feat/x");
        let f = folder.display();
        let mut cmds = vec![];
        for end in ["push origin HEAD", "push origin @", "push origin", "push"] {
            cmds.extend([format!("cd app && git {end}"), format!("cd \"my app\" && git {end}"), format!("git -C app {end}"), format!("git -C 'my app' {end}")]);
            if cfg!(unix) {
                cmds.push(format!("cd {f}/app && git {end}"));
            }
            assert_eq!(asked(&format!("git {end}"), &folder), (MAIN, MAIN));
            // `cd` may fail here and the push still run
            assert_eq!(asked(&format!("cd app; git {end}"), &folder).0, MAIN);
        }
        for cmd in &cmds {
            assert_eq!(asked(cmd, &folder), (None, None), "{cmd}");
        }
        assert_eq!(asked("cd app && git push origin main", &folder), (MAIN, MAIN));
        assert_eq!(asked("cd app && git push origin HEAD:main", &folder), (MAIN, MAIN));
    }

    #[test]
    fn each_of_two_pushes_is_judged_where_it_runs() {
        let (_d, folder) = repos("feat/x", "main");
        for cmd in [
            "cd side && git push origin HEAD && cd ../app && git push origin HEAD",
            "git -C side push origin HEAD && git -C app push origin HEAD",
            "git -C app push && git -C side push",
            "git push origin HEAD && git -C \"my app\" push origin HEAD",
        ] {
            assert_eq!(asked(cmd, &folder), (MAIN, MAIN), "{cmd}");
        }
        assert_eq!(asked("git push origin HEAD && git -C side push origin HEAD", &folder), (None, None));
    }

    /// One folder, nothing quoted: the card and the check give one answer.
    #[test]
    fn a_push_from_the_bots_own_folder() {
        use FloorKind::*;
        let (_d, folder) = repos("feat/x", "main");
        for (cmd, want) in [
            ("git push origin main", MAIN),
            ("git push origin HEAD:main", MAIN),
            ("git push -u origin master", MAIN),
            ("git push --all origin", MAIN),
            ("git push origin release/0.7", MAIN),
            ("git push --force origin main", Some(ForcePush)),
            ("git push origin --delete main", Some(DeleteRef)),
            ("git push", None),
            ("git push origin", None),
            ("git push origin HEAD", None),
            ("git push -u origin feat/x", None),
            ("sleep 5; git push origin feat/x", None),
            ("cd web && git push origin feat/x", None),
            ("git status && git log -1", None),
            ("git commit -m 'push it'", None),
            ("echo done", None),
        ] {
            assert_eq!(asked(cmd, &folder), (want, want), "{cmd}");
        }
    }

    /// `head_branch` on another thread, failing (not hanging) after 5 s.
    fn head_within_5s(cwd: &Path) -> Option<String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let cwd = cwd.to_path_buf();
        std::thread::spawn(move || tx.send(in_tmp(&cwd)).unwrap());
        rx.recv_timeout(std::time::Duration::from_secs(5)).expect("head_branch blocked")
    }

    #[cfg(unix)]
    fn mkfifo(p: &Path) {
        let c = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o644) }, 0);
    }

    /// F-1: a planted FIFO as HEAD, as a worktree's `.git` file or as its HEAD never blocks the
    /// approval check.
    #[cfg(unix)]
    #[test]
    fn head_branch_does_not_block_on_a_fifo() {
        let (d, root) = head_repo();
        std::fs::remove_file(root.join(".git/HEAD")).unwrap();
        mkfifo(&root.join(".git/HEAD"));
        assert_eq!(head_within_5s(&root), None, "HEAD FIFO");
        let wt = d.path().join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        mkfifo(&wt.join(".git"));
        assert_eq!(head_within_5s(&wt), None, ".git FIFO");
        std::fs::remove_file(wt.join(".git")).unwrap();
        std::fs::create_dir_all(root.join(".git/worktrees/wt")).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", root.join(".git/worktrees/wt").display())).unwrap();
        mkfifo(&root.join(".git/worktrees/wt/HEAD"));
        assert_eq!(head_within_5s(&wt), None, "worktree HEAD FIFO");
    }

    /// Windows: the same refusals without symlinks or FIFOs. A junction as `.git` or on a
    /// worktree's gitdir, a `..` after one, and a hard-linked HEAD are `None`; a plain repo and a
    /// worktree whose gitdir uses `C:/...` with forward slashes (as Git for Windows writes) read.
    #[cfg(windows)]
    #[test]
    fn head_branch_refuses_junctions_and_hard_links_on_windows() {
        use crate::server::gitfile::windows_tests::junction;
        let (d, root) = head_repo();
        assert_eq!(head_within_5s(&root).as_deref(), Some("lin-dev-core"), "a plain repo");
        let other = d.path().join("other");
        std::fs::create_dir_all(other.join(".git/worktrees/wt")).unwrap();
        std::fs::write(other.join(".git/HEAD"), "ref: refs/heads/LEAKED\n").unwrap();
        std::fs::write(other.join(".git/worktrees/wt/HEAD"), "ref: refs/heads/LEAKED\n").unwrap();
        let linked = d.path().join("linked");
        std::fs::create_dir_all(&linked).unwrap();
        junction(&linked.join(".git"), &other.join(".git"));
        assert_eq!(head_within_5s(&linked), None, ".git a junction");
        let wt = d.path().join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        junction(&wt.join("hop"), &other);
        std::fs::write(wt.join(".git"), "gitdir: hop/.git/worktrees/wt\n").unwrap();
        assert_eq!(head_within_5s(&wt), None, "gitdir through a junction");
        std::fs::write(wt.join(".git"), "gitdir: hop/../../other/.git/worktrees/wt\n").unwrap();
        assert_eq!(head_within_5s(&wt), None, "`..` after a junction");
        // a real worktree, gitdir written the Git for Windows way
        std::fs::create_dir_all(root.join(".git/worktrees/w2")).unwrap();
        std::fs::write(root.join(".git/worktrees/w2/HEAD"), "ref: refs/heads/side\n").unwrap();
        let w2 = d.path().join("w2");
        std::fs::create_dir_all(&w2).unwrap();
        let gd = root.join(".git/worktrees/w2").display().to_string().replace('\\', "/");
        std::fs::write(w2.join(".git"), format!("gitdir: {gd}\n")).unwrap();
        assert_eq!(head_within_5s(&w2).as_deref(), Some("side"), "{gd}");
        // HEAD as a second name of a host file
        let host = d.path().join("host-file");
        std::fs::write(&host, "ref: refs/heads/LEAKED\n").unwrap();
        std::fs::remove_file(root.join(".git/HEAD")).unwrap();
        std::fs::hard_link(&host, root.join(".git/HEAD")).unwrap();
        assert_eq!(head_within_5s(&root), None, "a hard-linked HEAD");
    }

    /// F-2: a HEAD that is another name for some other file isn't read.
    #[cfg(unix)]
    #[test]
    fn head_branch_never_reads_a_hard_link() {
        let (d, root) = head_repo();
        let host = d.path().join("host-file");
        std::fs::write(&host, "ref: refs/heads/LEAKED-FROM-OUTSIDE\n").unwrap();
        std::fs::remove_file(root.join(".git/HEAD")).unwrap();
        std::fs::hard_link(&host, root.join(".git/HEAD")).unwrap();
        assert_eq!(head_within_5s(&root), None);
    }

    #[cfg(unix)]
    #[test]
    fn head_branch_never_follows_a_symlink() {
        use std::os::unix::fs::symlink;
        let (d, root) = head_repo();
        let host = d.path().join("host-file");
        std::fs::write(&host, "ref: refs/heads/LEAKED-FROM-OUTSIDE\n").unwrap();
        std::fs::remove_file(root.join(".git/HEAD")).unwrap();
        symlink(&host, root.join(".git/HEAD")).unwrap();
        assert_eq!(in_tmp(&root), None, "HEAD symlink");
        // `.git` as a symlink to another repo, or to a `gitdir:` file
        let (_d2, other) = head_repo();
        let linked = d.path().join("linked");
        std::fs::create_dir_all(&linked).unwrap();
        symlink(other.join(".git"), linked.join(".git")).unwrap();
        assert_eq!(in_tmp(&linked), None, ".git symlink to a folder");
        assert_eq!(in_tmp(&linked.join("sub")), None, "and not from below it either");
        std::fs::remove_file(linked.join(".git")).unwrap();
        std::fs::write(d.path().join("gitfile"), format!("gitdir: {}\n", other.join(".git").display())).unwrap();
        symlink(d.path().join("gitfile"), linked.join(".git")).unwrap();
        assert_eq!(in_tmp(&linked), None, ".git symlink to a file");
        // A worktree whose gitdir goes through a planted folder link
        let wt = d.path().join("wt");
        std::fs::create_dir_all(other.join(".git/worktrees/wt")).unwrap();
        std::fs::write(other.join(".git/worktrees/wt/HEAD"), "ref: refs/heads/LEAKED-FROM-OUTSIDE\n").unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        symlink(other.parent().unwrap(), wt.join("hop")).unwrap();
        std::fs::write(wt.join(".git"), "gitdir: hop/repo/.git/worktrees/wt\n").unwrap();
        assert_eq!(in_tmp(&wt), None, "gitdir through a symlinked folder");
    }

    /// F-3, M1: `link/..` in the gitdir is the link target's parent to the kernel and git, not
    /// the folder the text names. A decoy on the text path says `feature`, the real gitdir `main`.
    #[cfg(unix)]
    #[test]
    fn head_branch_refuses_dotdot_after_a_symlink_in_the_gitdir() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let wt = p.join("wt");
        std::fs::create_dir_all(p.join("phys/sub")).unwrap();
        std::fs::create_dir_all(p.join("phys/decoy/.git/worktrees/x")).unwrap();
        std::fs::write(p.join("phys/decoy/.git/worktrees/x/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::create_dir_all(wt.join("decoy/.git/worktrees/x")).unwrap();
        std::fs::write(wt.join("decoy/.git/worktrees/x/HEAD"), "ref: refs/heads/feature\n").unwrap();
        symlink(p.join("phys/sub"), wt.join("link")).unwrap();
        std::fs::write(wt.join(".git"), "gitdir: link/../decoy/.git/worktrees/x\n").unwrap();
        // What git and the kernel open: the physical copy, on `main`
        let kernel = std::fs::read_to_string(wt.join("link/../decoy/.git/worktrees/x/HEAD")).unwrap();
        assert_eq!(kernel, "ref: refs/heads/main\n");
        assert_eq!(in_tmp(&wt), None, "M1: must not read the text path's `feature`");
        // `..` after a real folder still reads
        std::fs::create_dir_all(wt.join("real")).unwrap();
        std::fs::write(wt.join(".git"), "gitdir: real/../decoy/.git/worktrees/x\n").unwrap();
        assert_eq!(in_tmp(&wt).as_deref(), Some("feature"));
    }

    /// F-3, M2: the start folder sits under a symlink, and the gitdir's leading `..` climb over it.
    /// The text lands beside the link; the kernel lands beside the link's target.
    #[cfg(unix)]
    #[test]
    fn head_branch_refuses_dotdot_over_a_symlink_in_the_start_folder() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let real = p.join("deep/er/real");
        std::fs::create_dir_all(real.join("wt")).unwrap();
        symlink(&real, p.join("lnk")).unwrap();
        std::fs::create_dir_all(p.join("deep/er/decoy2/.git/worktrees/x")).unwrap();
        std::fs::write(p.join("deep/er/decoy2/.git/worktrees/x/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::create_dir_all(p.join("decoy2/.git/worktrees/x")).unwrap();
        std::fs::write(p.join("decoy2/.git/worktrees/x/HEAD"), "ref: refs/heads/feature\n").unwrap();
        std::fs::write(real.join("wt/.git"), "gitdir: ../../decoy2/.git/worktrees/x\n").unwrap();
        let start = p.join("lnk/wt");
        let kernel = std::fs::read_to_string(start.join("../../decoy2/.git/worktrees/x/HEAD")).unwrap();
        assert_eq!(kernel, "ref: refs/heads/main\n");
        assert_eq!(in_tmp(&start), None, "M2: must not read the text path's `feature`");
    }

    #[test]
    fn head_branch_only_follows_a_worktree_gitdir() {
        let (d, root) = head_repo();
        let wt = d.path().join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        for bad in [
            format!("gitdir: {}", root.join(".git").display()),
            format!("gitdir: {}", root.display()),
            "gitdir: ../repo/.git/worktrees".into(),
            "gitdir: ../../../../../../../../../../../../../../../../../../.git/worktrees/x".into(),
            "worktree pointer".into(),
        ] {
            std::fs::create_dir_all(root.join(".git/worktrees/x")).unwrap();
            std::fs::write(root.join(".git/worktrees/x/HEAD"), "ref: refs/heads/x\n").unwrap();
            std::fs::write(wt.join(".git"), &bad).unwrap();
            assert_eq!(in_tmp(&wt), None, "{bad}");
        }
        // A relative gitdir (what `worktree.useRelativePaths` writes) reads
        std::fs::write(wt.join(".git"), "gitdir: ../repo/.git/worktrees/x\n").unwrap();
        assert_eq!(in_tmp(&wt).as_deref(), Some("x"));
        // The branch must be a plain ref
        for head in ["ref: refs/heads/../../x", "ref: refs/heads/a b", "ref: refs/tags/v1", "ref: refs/heads/"] {
            std::fs::write(root.join(".git/HEAD"), head).unwrap();
            assert_eq!(in_tmp(&root), None, "{head}");
        }
    }

    /// A worktree beside its repo, made by git itself, still reads its own branch.
    #[test]
    fn head_branch_reads_a_real_sibling_worktree() {
        let d = tempfile::tempdir().unwrap();
        let git = |dir: &Path, args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main"])
                .args(args)
                .current_dir(dir)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        let main = d.path().join("main");
        std::fs::create_dir_all(&main).unwrap();
        git(&main, &["init", "-q"]);
        git(&main, &["commit", "-q", "--allow-empty", "-m", "x"]);
        let wt = d.path().join("main-wt");
        git(&main, &["worktree", "add", "-q", "-b", "juno/side-1", wt.to_str().unwrap()]);
        assert_eq!(in_tmp(&main).as_deref(), Some("main"));
        assert_eq!(in_tmp(&wt).as_deref(), Some("juno/side-1"));
        std::fs::create_dir_all(wt.join("src")).unwrap();
        assert_eq!(in_tmp(&wt.join("src")).as_deref(), Some("juno/side-1"));
    }

    /// P1: a `.git` folder without `objects/` and `refs/` isn't a repo to git, which uses the repo
    /// above it. A planted `sub/.git/HEAD` must not hide the real branch (old code: "decoy").
    #[test]
    fn head_branch_needs_objects_and_refs_like_git() {
        let (d, root) = head_repo();
        std::fs::create_dir_all(root.join("sub/.git")).unwrap();
        std::fs::write(root.join("sub/.git/HEAD"), "ref: refs/heads/decoy\n").unwrap();
        assert_eq!(head_branch(d.path(), &root.join("sub")).as_deref(), Some("lin-dev-core"), "HEAD only");
        std::fs::create_dir_all(root.join("sub/.git/objects")).unwrap();
        assert_eq!(head_branch(d.path(), &root.join("sub")).as_deref(), Some("lin-dev-core"), "no refs/");
        std::fs::create_dir_all(root.join("sub/.git/refs")).unwrap();
        assert_eq!(head_branch(d.path(), &root.join("sub")).as_deref(), Some("decoy"), "a real nested repo");
        // A symlinked `refs` git would follow: no answer rather than the wrong repo's
        #[cfg(unix)]
        {
            std::fs::remove_dir(root.join("sub/.git/refs")).unwrap();
            std::os::unix::fs::symlink(root.join(".git/refs"), root.join("sub/.git/refs")).unwrap();
            assert_eq!(head_branch(d.path(), &root.join("sub")), None);
        }
    }

    /// A4: a worktree's gitdir may not leave the bot folder, absolute (old code read the other
    /// repo's branch) or relative.
    #[test]
    fn head_branch_keeps_a_worktree_gitdir_in_the_bot_folder() {
        let (_o, other) = head_repo();
        std::fs::create_dir_all(other.join(".git/worktrees/x")).unwrap();
        std::fs::write(other.join(".git/worktrees/x/HEAD"), "ref: refs/heads/theirs\n").unwrap();
        let d = tempfile::tempdir().unwrap();
        let bot = d.path().join("bot");
        std::fs::create_dir_all(&bot).unwrap();
        std::fs::write(bot.join(".git"), format!("gitdir: {}\n", other.join(".git/worktrees/x").display())).unwrap();
        assert_eq!(head_branch(&bot, &bot), None, "absolute gitdir into another repo");
        let rel = format!("gitdir: ../../{}/.git/worktrees/x\n", other.strip_prefix(d.path().parent().unwrap()).unwrap().display());
        std::fs::write(bot.join(".git"), &rel).unwrap();
        assert_eq!(head_branch(&bot, &bot), None, "relative gitdir climbing out: {rel}");
        // The same gitdir reads once the bot folder holds both
        assert_eq!(head_branch(d.path().parent().unwrap(), &bot).as_deref(), Some("theirs"));
        // An absolute gitdir inside the bot folder reads
        std::fs::create_dir_all(bot.join("repo/.git/worktrees/w")).unwrap();
        std::fs::write(bot.join("repo/.git/worktrees/w/HEAD"), "ref: refs/heads/mine\n").unwrap();
        std::fs::create_dir_all(bot.join("wt")).unwrap();
        std::fs::write(bot.join("wt/.git"), format!("gitdir: {}\n", bot.join("repo/.git/worktrees/w").display())).unwrap();
        assert_eq!(head_branch(&bot, &bot.join("wt")).as_deref(), Some("mine"));
    }

    /// Q3: a working folder outside the bot folder is refused before any `.git` is read (old
    /// code read the other repo's branch), and so is one that climbs out with `..`.
    #[test]
    fn head_branch_refuses_a_working_folder_outside_the_bot_folder() {
        let (_o, other) = head_repo();
        let (_b, bot) = head_repo();
        assert_eq!(head_branch(&bot, &other), None, "another repo");
        assert_eq!(head_branch(&bot, &bot.join("..")), None, "`..` out of the folder");
        assert_eq!(head_branch(&bot, &bot.join("sub/../..")), None);
        assert_eq!(head_branch(&bot, Path::new("repo")), None, "a relative cwd");
        // And no `.git` above the bot folder: a bot folder inside a repo gets no answer
        std::fs::create_dir_all(bot.join("sub")).unwrap();
        assert_eq!(head_branch(&bot.join("sub"), &bot.join("sub")), None);
        // Inside, it reads
        assert_eq!(head_branch(&bot, &bot).as_deref(), Some("lin-dev-core"));
        assert_eq!(head_branch(&bot, &bot.join("sub")).as_deref(), Some("lin-dev-core"));
        assert_eq!(head_branch(&bot, &bot.join("./sub")).as_deref(), Some("lin-dev-core"));
    }

    fn backup(space: &str, ok: bool, age_s: i64) -> crate::db::dev_mode::DevBackupRow {
        crate::db::dev_mode::DevBackupRow {
            id: format!("dvb_{}", uuid::Uuid::new_v4().simple()),
            space_id: space.into(),
            kwant_id: None,
            path: Some("/tmp/demo.sql".into()),
            bytes: Some(10),
            ok,
            error: (!ok).then(|| "exit 1".into()),
            taken_at: chrono::Utc::now() - chrono::Duration::seconds(age_s),
        }
    }

    #[tokio::test]
    async fn a_plain_allow_is_refused_until_a_fresh_ok_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let card = json!({"prod_floor": {"kind": "migration", "needs_backup": true, "space_id": "s1"}});
        // No backup at all, and then no backup command either
        let r = allow_refusal(&db, &card, false).await.expect("refused with no backup");
        assert!(r["error"].as_str().unwrap().contains("suggested, not required"), "{r}");
        assert_eq!(r["backup"]["state"], "no_command");
        db.put_dev_mode("s1", true, "demo-org/demo-app", "main", None, Some("pg_dump demo > /tmp/demo.sql")).await.unwrap();
        assert_eq!(allow_refusal(&db, &card, false).await.unwrap()["backup"]["state"], "none");
        // Only a failed one, and an ok one 11 minutes old
        db.insert_dev_backup(&backup("s1", false, 5)).await.unwrap();
        db.insert_dev_backup(&backup("s1", true, 660)).await.unwrap();
        assert!(allow_refusal(&db, &card, false).await.is_some(), "a failed or old backup doesn't count");
        // Another space's fresh backup doesn't count either
        db.insert_dev_backup(&backup("s2", true, 5)).await.unwrap();
        assert!(allow_refusal(&db, &card, false).await.is_some());
        // A fresh ok one in this space does
        db.insert_dev_backup(&backup("s1", true, 30)).await.unwrap();
        assert!(allow_refusal(&db, &card, false).await.is_none());
        // A step that needs no backup, or a card that isn't the floor's, is never refused here
        assert!(allow_refusal(&db, &json!({"prod_floor": {"needs_backup": false, "space_id": "s3"}}), false).await.is_none());
        assert!(allow_refusal(&db, &json!({"source": "mcp"}), false).await.is_none());
    }

    /// 0.12.14 (Oleks, Dec 14): a backup never blocks Allow. `without_backup` lets every floor
    /// card through, and every refusal says that way exists.
    #[tokio::test]
    async fn without_backup_lets_every_floor_card_through() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let card = |kind: &str, migration: Option<&str>| {
            let mut f = json!({"kind": kind, "needs_backup": true, "space_id": "s1"});
            if let Some(m) = migration {
                f["migration"] = json!(m);
            }
            json!({"prod_floor": f})
        };
        for c in [card("destructive", None), card("deploy_migration", Some("guess")), card("deploy_migration", Some("yes")), card("deploy_migration", None)] {
            // Without the flag a plain Allow is refused, and says the way exists
            let r = allow_check(&db, &c, false).await.unwrap_err();
            assert_eq!((r["code"].as_str(), r["can_allow_without_backup"].as_bool()), (Some("needs_backup"), Some(true)), "{c}");
            assert_eq!(r["backup"]["state"], "no_command");
            assert!(!r["error"].as_str().unwrap().contains("can't be allowed"), "{r}");
            // With it: through, and it counts as allowed without a backup
            assert_eq!(allow_check(&db, &c, true).await, Ok(true), "{c}");
            assert!(allow_refusal(&db, &c, true).await.is_none());
        }
        // A fresh backup: everything goes through, and nothing counts as skipped
        db.insert_dev_backup(&backup("s1", true, 30)).await.unwrap();
        assert_eq!(allow_check(&db, &card("deploy_migration", Some("guess")), true).await, Ok(false));
        assert_eq!(allow_check(&db, &card("destructive", None), true).await, Ok(false));
    }

    #[test]
    fn a_floor_grant_is_one_kind_in_one_space() {
        let k = grant_key(&json!({"kind": "destructive", "space_id": "spc_1", "needs_backup": true, "also": []})).unwrap();
        assert_eq!((k.kind, k.target.as_str()), ("prod_floor", "spc_1:destructive"));
        assert_eq!(k.label(), "deleting data");
        assert_eq!(grant_key(&json!({"kind": "prod_key", "space_id": "spc_1", "also": []})).unwrap().target, "spc_1:prod_key");
        for bad in [json!({"kind": "destructive"}), json!({"kind": "nope", "space_id": "spc_1"}), json!({"kind": "deploy", "space_id": "a:b"}), json!({"kind": "deploy", "space_id": ""}), Value::Null] {
            let mut bad = bad;
            if bad.is_object() {
                bad["also"] = json!([]);
            }
            assert_eq!(grant_key(&bad), None, "{bad}");
        }
    }

    #[test]
    fn a_floor_grant_never_covers_another_kind_of_step() {
        let card = |also: Value| json!({"kind": "deploy", "space_id": "spc_1", "also": also});
        let step = |kind: &str| json!({"kind": kind, "why": "git push sends new commits to main"});
        for also in [json!([step("push_main")]), json!([step("deploy"), step("push_main")]), json!([step("nope")]), json!([{"why": "x"}]), json!("deploy"), Value::Null] {
            assert_eq!(grant_key(&card(also.clone())), None, "{also}");
        }
        // A card that can't say whether it had another step
        assert_eq!(grant_key(&json!({"kind": "deploy", "space_id": "spc_1"})), None);
        // Two steps of one kind are one kind
        assert_eq!(grant_key(&card(json!([step("deploy")]))).unwrap().target, "spc_1:deploy");
    }

    #[tokio::test]
    async fn the_backup_state_follows_the_command_and_the_space() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        assert_eq!(backup_state(&db, "s1").await["state"], "no_command");
        db.put_dev_mode("s1", true, "demo-org/demo-app", "main", None, Some("pg_dump demo > /tmp/demo.sql")).await.unwrap();
        assert_eq!(backup_state(&db, "s1").await["state"], "none");
        db.insert_dev_backup(&backup("s1", true, 30)).await.unwrap();
        let v = backup_state(&db, "s1").await;
        assert_eq!(v["state"], "fresh");
        assert_eq!(v["path"], "/tmp/demo.sql");
        // A Pages site keeps no data
        db.put_dev_mode("s2", true, "demo-org/demo-site", "main", Some("cloudflare_pages"), None).await.unwrap();
        assert_eq!(backup_state(&db, "s2").await["state"], "no_data");
    }

    #[tokio::test]
    async fn production_marks_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        db.set_prod_connection("s1", "composio:github", true).await.unwrap();
        db.set_prod_connection("s1", "composio:github", true).await.unwrap();
        db.set_prod_connection("s1", "mcp:srv_1", true).await.unwrap();
        db.set_prod_connection("s2", "composio:notion", true).await.unwrap();
        let mut marked = db.prod_connections("s1").await.unwrap();
        marked.sort();
        assert_eq!(marked, ["composio:github", "mcp:srv_1"]);
        db.set_prod_connection("s1", "composio:github", false).await.unwrap();
        assert_eq!(db.prod_connections("s1").await.unwrap(), ["mcp:srv_1"]);
        // Off: no context, so no floor
        assert!(ctx_for_kwant(&db, "no-such-bot", None).await.is_none());
    }

    #[tokio::test]
    async fn the_dev_mode_flag_is_read_at_startup() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        assert!(!db.any_dev_mode_on());
        db.put_dev_mode("s1", true, "demo-org/demo-app", "main", None, None).await.unwrap();
        drop(db);
        let db = Database::init(tmp.path()).await.unwrap();
        assert!(db.any_dev_mode_on(), "a restart with a space on starts with the floor on");
        db.put_dev_mode("s1", false, "demo-org/demo-app", "main", None, None).await.unwrap();
        drop(db);
        assert!(!Database::init(tmp.path()).await.unwrap().any_dev_mode_on());
    }
}
