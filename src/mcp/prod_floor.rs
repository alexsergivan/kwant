//! The production floor (0.7 Dev mode, plan §3.5, D9, D10): in a space with Dev mode on, tool
//! calls that push to the watched branch, force-push or delete a protected ref, deploy, destroy
//! data, or go through a connection marked production get an approval card, whatever the bot's
//! approvals are and whatever other "always allow" was given. The one grant that skips a floor
//! card is the floor's own: the person's **Always allow** on such a card, for that bot, that space
//! and that floor kind only (0.12.14, `crate::server::dev::floor::grant_key`), and it can be
//! taken back with the other grants. Like the payment floor it sits
//! next to, [`reason`] and [`shell_reason`] are pure: they read the call and a [`DevCtx`] the
//! caller builds from the space's Dev mode row, never anything the bot says about the call.
//!
//! The lists err on the side of asking: an extra card costs a tap, a missed deploy can cost a
//! site. What the floor can't see is written down in docs/dev-mode.md.

use super::{
    shell_risk::{before_command, folder_change, plain_name},
    ToolApprovalRequest,
};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// What kind of production step a call is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FloorKind {
    PushMain,
    ForcePush,
    DeleteRef,
    Deploy,
    DeployMigration,
    Destructive,
    ProdKey,
}

/// Every [`FloorKind`] as it is serialized: what a floor grant's target may name.
pub const FLOOR_KINDS: &[&str] = &["push_main", "force_push", "delete_ref", "deploy", "deploy_migration", "destructive", "prod_key"];

impl FloorKind {
    /// Destructive steps suggest an `ok` backup from the last 10 minutes before Allow (D9). Since
    /// 0.12.14 it is never required: the person may allow them without one.
    pub fn needs_backup(self) -> bool {
        matches!(self, FloorKind::Destructive | FloorKind::DeployMigration)
    }

    /// How sure the floor is that this matters most: the stronger kind wins when one command
    /// does several things.
    fn rank(self) -> u8 {
        match self {
            FloorKind::Destructive => 7,
            FloorKind::DeployMigration => 6,
            FloorKind::ForcePush => 5,
            FloorKind::DeleteRef => 4,
            FloorKind::Deploy => 3,
            FloorKind::PushMain => 2,
            FloorKind::ProdKey => 1,
        }
    }
}

/// Whether a [`FloorKind::DeployMigration`] step is known to change the database (`yes`: it runs
/// migrations, or the caller knows the code does) or only counts as one because kwant can't tell
/// (`guess`). Only a guess may be allowed without a backup, and only by the person (22f).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Migration {
    Yes,
    Guess,
}

/// The Database row of a deploy kwant can't tell about.
const GUESS_ROW: &str = "Might change it. The app can't tell from the command.";

/// Why a call hits the floor, with the blast-radius rows the card shows (only what's known).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Floor {
    pub kind: FloorKind,
    /// One sentence with its own subject and no closing period: a command or tool name
    /// ("git push sends new commits to main") or a capitalised "This …" ("This command runs
    /// deploy.sh, a deploy script"). The card shows it as its own sentence.
    pub why: String,
    /// `(label, value)`, labels from: Where, What changes, Downtime, Data, Key used, Migration,
    /// If it fails. Serialised as `[label, value]` pairs. The card's payload adds an "Also" row for
    /// each of `also` ([`crate::server::dev::floor::payload`]).
    pub blast: Vec<(String, String)>,
    /// The call's other steps that ask, each once: **Always allow** covers one kind of step, so a
    /// card that is about more than one kind doesn't offer it. Empty for one step, whatever number
    /// of findings it has (`git push heroku main`).
    pub also: Vec<Step>,
    pub needs_backup: bool,
    /// Only on a [`FloorKind::DeployMigration`]: whether the migration is known or a guess.
    /// Serialised as `"migration": "yes" | "guess"`, absent on every other kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub migration: Option<Migration>,
    /// Which step of the call this is about, as [`Step::at`].
    #[serde(skip)]
    at: Vec<u32>,
    /// The step is a push the pre-push check would read.
    #[serde(skip)]
    push: bool,
    /// The "What changes" row is this finding's own, and its sentence says as much: beside a
    /// stronger step, its "Also" row is enough. Never so for a force-push, whose row says more.
    #[serde(skip)]
    also_says_changes: bool,
}

/// Another step of the call a [`Floor`] is about: its kind and its own card's sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    pub kind: FloorKind,
    pub why: String,
    /// The step's place in the call, then its place inside that step (`bash -c '…'`). A place
    /// inside another is the same step; an empty one is the call as a whole.
    #[serde(skip)]
    at: Vec<u32>,
    #[serde(skip)]
    push: bool,
}

/// Whether two places are one step: the same, or one inside the other.
fn same_step(a: &[u32], b: &[u32]) -> bool {
    a.iter().zip(b).all(|(x, y)| x == y)
}

/// Whether two findings say the same: one sentence, or one statement found by two readers ("This
/// database command runs DROP TABLE", "wrangler d1 execute runs DROP TABLE").
fn same_words(a: (FloorKind, &str), b: (FloorKind, &str)) -> bool {
    let runs = |why: &str| why.rsplit_once(" runs ").map(|(_, what)| what.to_string());
    a.0 == b.0 && (a.1 == b.1 || (a.0 == FloorKind::Destructive && runs(a.1).is_some() && runs(a.1) == runs(b.1)))
}

impl Floor {
    /// Every kind of step the card names, its own first.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = FloorKind> + '_ {
        std::iter::once(self.kind).chain(self.also.iter().map(|s| s.kind))
    }

    /// The first step here whose kind isn't one of `named`, as its own card's sentence: no answer
    /// for `named` covers it.
    pub(crate) fn unnamed(&self, named: &[FloorKind]) -> Option<&str> {
        let steps = std::iter::once((self.kind, self.why.as_str())).chain(self.also.iter().map(|s| (s.kind, s.why.as_str())));
        steps.into_iter().find(|(k, _)| !named.contains(k)).map(|(_, why)| why)
    }

    /// A migration deploy made here is a known one; only [`DevCtx::deploy`] makes a guess.
    fn new(kind: FloorKind, why: impl Into<String>) -> Self {
        let migration = (kind == FloorKind::DeployMigration).then_some(Migration::Yes);
        Floor { kind, why: why.into(), blast: Vec::new(), also: Vec::new(), needs_backup: kind.needs_backup(), migration, at: Vec::new(), push: false, also_says_changes: false }
    }

    /// Everything found here is step `n` of the call around it.
    fn under(mut self, n: usize) -> Self {
        let n = u32::try_from(n).unwrap_or(u32::MAX);
        self.at.insert(0, n);
        self.also.iter_mut().for_each(|s| s.at.insert(0, n));
        self
    }

    /// Whether the card asks about a push, so the pre-push check leaves the call to it.
    pub(crate) fn asks_push(&self) -> bool {
        self.push || self.also.iter().any(|s| s.push)
    }

    /// Names `step` beside this one, unless it is one the floor names already. Whether `also` now
    /// says what `step` does.
    fn name(&mut self, step: Step) -> bool {
        if same_step(&self.at, &step.at) || same_words((self.kind, &self.why), (step.kind, &step.why)) {
            self.push |= step.push;
            return false;
        }
        if let Some(s) = self.also.iter_mut().find(|s| same_step(&s.at, &step.at)) {
            let push = s.push || step.push;
            let stronger = step.kind.rank() > s.kind.rank();
            if stronger {
                *s = step;
            }
            s.push = push;
            return stronger;
        }
        if let Some(s) = self.also.iter_mut().find(|s| same_words((s.kind, &s.why), (step.kind, &step.why))) {
            s.push |= step.push;
        } else {
            self.also.push(step);
        }
        true
    }

    fn row(mut self, label: &str, value: impl Into<String>) -> Self {
        let value = value.into();
        if !value.is_empty() && !self.blast.iter().any(|(l, _)| l == label) {
            self.blast.push((label.to_string(), value));
            self.also_says_changes |= label == "What changes" && self.kind != FloorKind::ForcePush;
        }
        self
    }

    /// The stronger of two findings; rows of both are kept, and a weaker one about another step
    /// is named in `also`. Its "What changes" row goes when `also` says the same.
    /// A migration deploy stays a guess only when every migration in it is one: a known one wins,
    /// with its own Database row.
    pub(crate) fn merge(self, other: Floor) -> Floor {
        let (mut keep, extra) = if other.kind.rank() > self.kind.rank() { (other, self) } else { (self, other) };
        if keep.migration == Some(Migration::Guess) && extra.migration == Some(Migration::Yes) {
            keep.migration = Some(Migration::Yes);
            keep.blast.retain(|(l, _)| l != "Database");
        }
        let weaker = Step { kind: extra.kind, why: extra.why, at: extra.at, push: extra.push };
        for step in std::mem::take(&mut keep.also) {
            keep.name(step);
        }
        let named = keep.name(weaker);
        for step in extra.also {
            keep.name(step);
        }
        for (l, v) in extra.blast {
            if named && extra.also_says_changes && l == "What changes" {
                continue;
            }
            if !keep.blast.iter().any(|(k, _)| *k == l) {
                keep.blast.push((l, v));
            }
        }
        keep.needs_backup = keep.kind.needs_backup();
        if keep.kind != FloorKind::DeployMigration {
            keep.migration = None;
        }
        keep
    }
}

/// What the floor knows about the space, built by the caller from `dev_mode_spaces`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DevCtx {
    /// The watched branch (`main`).
    pub branch: String,
    /// More branches to protect besides [`PROTECTED`] and the watched one.
    pub protected: Vec<String>,
    /// `docker`, `cloudflare_pages`, `fly` or `None`.
    pub deploy_hint: Option<String>,
    /// MCP server names and Composio toolkit slugs marked production (D10).
    pub prod_connections: Vec<String>,
    /// The branch checked out in the bot's folder, when the caller could read it; a bare
    /// `git push` pushes that branch. `None` counts as protected (it can't be told).
    pub head_branch: Option<String>,
    /// Whether the code a deploy ships changes the database. `None`: kwant can't tell, so a
    /// deploy counts as having a migration (D9), except where nothing holds data.
    pub migration: Option<bool>,
    /// Where the bot works on this computer, for a command its own shell runs here. `None`: can't
    /// tell, so a delete is judged by the words of its whole path.
    pub work: Option<WorkFolders>,
}

/// The folders a bot's work sits in, so a delete is judged by what it names *below* them: kwnt's
/// own data folder is often called `/data`, which says nothing about a clone or a test folder in
/// it. Paths are kept as their parts, canonical.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkFolders {
    /// The bot's folder for the turn.
    folder: Vec<String>,
    /// The team's (or bot's) own folder and the space's shared `workspace`. Empty for a folder
    /// kwnt didn't lay out: a data word in the path of a folder the person picked may mean it.
    homes: Vec<Vec<String>>,
    /// The space's `workspaces` and `bot-workspaces`, which hold one folder per team or bot.
    holders: Vec<Vec<String>>,
}

impl WorkFolders {
    /// The folders around `folder`, read from kwnt's layout (`<space>/workspaces/<team>/…`,
    /// `<space>/bot-workspaces/<bot>/…`, `<space>/workspace/…`, and only a space kwnt made has a
    /// `bot-workspaces`). `None` when the folder can't be resolved, and on Windows, where a
    /// shell's paths aren't the system's.
    pub fn around(folder: &Path) -> Option<WorkFolders> {
        if cfg!(windows) {
            return None;
        }
        let folder = folder.canonicalize().ok()?;
        let parts = |p: &Path| -> Option<Vec<String>> { Some(p.to_str()?.split('/').filter(|x| !x.is_empty()).map(String::from).collect()) };
        let mut work = WorkFolders { folder: parts(&folder)?, ..Default::default() };
        // The outermost match: a bot can make folders of these names inside its own
        let top = folder.ancestors().filter(|a| {
            let named = a.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let holder = matches!(named, "workspaces" | "bot-workspaces") && *a != folder;
            (holder || named == "workspace") && a.parent().is_some_and(|s| s.join("bot-workspaces").is_dir())
        });
        if let Some((top, space)) = top.last().and_then(|t| Some((t, t.parent()?))) {
            let top = parts(top)?;
            if top.last().is_some_and(|n| n != "workspace") {
                work.homes.push(work.folder[..=top.len()].to_vec());
            }
            work.homes.push(parts(&space.join("workspace"))?);
            work.holders = vec![parts(&space.join("workspaces"))?, parts(&space.join("bot-workspaces"))?];
        }
        Some(work)
    }

    /// `parts` is one of these folders, or holds one.
    fn whole(&self, parts: &[&str]) -> bool {
        // A folder right in a holder is a team's or a bot's; a hidden one isn't
        let member = self.holders.iter().any(|h| below(parts, h).is_some_and(|r| r.len() == 1 && !r[0].starts_with('.')));
        let holds = |f: &Vec<String>| f.len() >= parts.len() && f.iter().zip(parts).all(|(a, b)| a == b);
        member || std::iter::once(&self.folder).chain(&self.homes).chain(&self.holders).any(holds)
    }

    /// `parts` is in the bot's folder, or anywhere in the space (kwnt's own database is there too).
    fn in_space(&self, parts: &[&str]) -> bool {
        below(parts, &self.folder).is_some() || self.holders.iter().any(|h| h.split_last().is_some_and(|(_, space)| below(parts, space).is_some()))
    }

    /// The part of `parts` below the work folder it is in.
    fn inside<'a, 'b>(&self, parts: &'a [&'b str]) -> Option<&'a [&'b str]> {
        self.homes.iter().chain(&self.holders).find_map(|f| below(parts, f))
    }
}

/// The rest of `parts` below the folder `base`, when there is any.
fn below<'a, 'b>(parts: &'a [&'b str], base: &[String]) -> Option<&'a [&'b str]> {
    (parts.len() > base.len() && base.iter().zip(parts).all(|(a, b)| a == b)).then(|| &parts[base.len()..])
}

impl DevCtx {
    pub(crate) fn is_protected(&self, branch: &str) -> bool {
        let b = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        b == self.branch || PROTECTED.contains(&b) || self.protected.iter().any(|p| p == b) || b.starts_with("release/")
    }

    /// The target keeps no data (a static Pages site): nothing to back up.
    pub fn no_data(&self) -> bool {
        self.deploy_hint.as_deref() == Some("cloudflare_pages")
    }

    /// A deploy, upgraded to a migration deploy unless the site holds no data or the caller
    /// knows there's no database change.
    fn deploy(&self, why: String) -> Floor {
        let migration = !self.no_data() && self.migration != Some(false);
        if migration {
            let known = self.migration == Some(true);
            let mut f = Floor::new(FloorKind::DeployMigration, why).row("Database", if known { "This deploy changes it." } else { GUESS_ROW });
            if !known {
                f.migration = Some(Migration::Guess);
            }
            f.row("If it fails", "The app goes back on its own. The database goes back only from a backup.")
        } else {
            let f = Floor::new(FloorKind::Deploy, why);
            if self.no_data() {
                f.row("Data", "Nothing to back up: this site has no database or uploads.")
            } else {
                f
            }
        }
    }
}

/// Branches always protected, besides the watched one.
pub const PROTECTED: &[&str] = &["main", "master", "production", "prod", "live", "stable", "trunk", "gh-pages"];

/// Git remotes whose push is itself a deploy.
const DEPLOY_REMOTES: &[&str] = &["heroku", "dokku", "production", "prod", "live", "deploy", "fly"];

/// Words in a script, make target, npm script or workflow name that mean shipping.
pub(crate) const SHIP_WORDS: &[&str] = &["deploy", "redeploy", "ship", "rollout", "release", "promote"];

/// Infrastructure apps (MCP server names, Composio toolkits) whose tools change real systems.
const INFRA_APPS: &[&str] = &[
    "cloudflare", "digitalocean", "aws", "gcp", "gcloud", "google_cloud", "azure", "vercel", "netlify", "fly", "flyio", "render",
    "railway", "heroku", "supabase", "neon", "planetscale", "turso", "kubernetes", "k8s", "docker", "hetzner", "linode", "vultr",
    "firebase", "mongodb", "atlas", "redis", "upstash", "postgres", "mysql", "sqlite", "database",
];

/// Tool words that destroy something on an infrastructure app.
const DESTROY_WORDS: &[&str] = &[
    "delete", "destroy", "drop", "purge", "wipe", "truncate", "rebuild", "reset", "restore", "remove", "rm", "terminate", "erase",
    "flush", "shutdown", "poweroff", "uninstall",
];

/// Tool words that ship.
const DEPLOY_TOOL_WORDS: &[&str] = &["deploy", "redeploy", "rollout", "promote", "publish", "release"];

/// Path parts that hold data a person would miss.
const DATA_WORDS: &[&str] = &[
    "data", "db", "database", "databases", "uploads", "upload", "media", "volumes", "volume", "backups", "backup", "storage",
    "prod", "production", "postgres", "postgresql", "mysql", "redis", "var",
];

/// Why this call hits the production floor, or `None`. Only called when the bot's space has
/// Dev mode on.
pub fn reason(req: &ToolApprovalRequest, ctx: &DevCtx) -> Option<Floor> {
    let shell = |cmd: Option<&str>| cmd.and_then(|c| shell_reason(c, ctx));
    let found = if req.builtin.is_some() {
        match req.tool.as_str() {
            "Bash" => shell(req.arguments["command"].as_str()),
            _ => None,
        }
    } else if req.tool == "execute_shell" {
        shell(req.arguments["command"].as_str())
    } else if req.server == super::SELF_SERVER_NAME {
        None
    } else {
        match (mcp_reason(&req.server, &req.tool, &req.arguments, ctx), github_reason(&req.server, &req.tool, &req.arguments, ctx, 0)) {
            (Some(a), Some(b)) => Some(a.merge(b)),
            (a, b) => a.or(b),
        }
    };
    // A production connection is checked last: what the call does names the card first
    found.into_iter().chain(prod_keys(&req.server, &req.tool, &req.arguments, ctx)).reduce(Floor::merge)
}

/// The connections marked production that a call goes through. One that a tool of a multi-execute
/// uses is about that tool's step, so it is named beside a stronger step of another tool. A marked
/// MCP server, and a call that is one tool, are about the call as a whole.
fn prod_keys(server: &str, tool: &str, args: &Value, ctx: &DevCtx) -> Vec<Floor> {
    let key = |hit: String| Floor::new(FloorKind::ProdKey, format!("{tool} goes through {hit}, a connection marked production")).row("Key used", format!("{hit} · production"));
    // The server's own mark would hit for every tool and hide the mark of the tool's app
    let apps: Vec<String> = ctx.prod_connections.iter().filter(|m| m.to_lowercase() != server.to_lowercase()).cloned().collect();
    let tools = args["tools"].as_array().map(Vec::as_slice).unwrap_or_default();
    let own: Vec<Floor> = tools.iter().enumerate().filter_map(|(i, t)| Some(key(production_connection(server, "", t, &apps)?).under(i + 1))).collect();
    if own.is_empty() {
        return production_connection(server, tool, args, &ctx.prod_connections).map(key).into_iter().collect();
    }
    own
}

/// The connection in `marks` (the space's production marks) that a call goes through: its MCP
/// server, or a Composio toolkit named by the tool or its arguments. Public so Telegram can keep
/// such a call link-only in any space, Dev mode or not (Q-G6).
pub fn production_connection(server: &str, tool: &str, args: &Value, marks: &[String]) -> Option<String> {
    if marks.is_empty() || server.is_empty() || server == super::SELF_SERVER_NAME {
        return None;
    }
    let s = server.to_lowercase();
    let mut names = vec![s.clone()];
    // Composio: the toolkit is the first word of the tool slug (`GITHUB_CREATE_ISSUE`)
    let mut slugs = Vec::new();
    collect_slugs(args, &mut slugs, 0);
    slugs.push(tool.to_string());
    for slug in slugs {
        if let Some(first) = slug.to_lowercase().split(['_', '-']).find(|w| !w.is_empty() && *w != "composio") {
            names.push(first.to_string());
        }
    }
    marks.iter().find(|p| names.iter().any(|n| n == &p.to_lowercase())).cloned()
}

/// Composio-style slugs in the arguments (`tool_slug`, `tools: [{tool_slug}]`).
fn collect_slugs(v: &Value, out: &mut Vec<String>, depth: usize) {
    if depth > 4 || out.len() > 20 {
        return;
    }
    match v {
        Value::Object(m) => {
            for (k, val) in m {
                let k = k.to_lowercase();
                if matches!(k.as_str(), "tool_slug" | "slug" | "action" | "tool") {
                    if let Some(s) = val.as_str() {
                        out.push(s.to_string());
                    }
                }
                collect_slugs(val, out, depth + 1);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| collect_slugs(x, out, depth + 1)),
        _ => {}
    }
}

/// An MCP or Composio tool by its name and arguments.
fn mcp_reason(server: &str, tool: &str, args: &Value, ctx: &DevCtx) -> Option<Floor> {
    let mut slugs = vec![tool.to_string()];
    collect_slugs(args, &mut slugs, 0);
    let app_words = words(server);
    // Each tool of a multi-execute is a step of its own, after the call itself (0)
    let tools: &[Value] = args["tools"].as_array().map(Vec::as_slice).unwrap_or_default();
    let step_of = |has: &dyn Fn(&Value) -> bool| tools.iter().position(has).map_or(0, |i| i + 1);
    let mut best: Option<Floor> = None;
    let mut add = |n: usize, f: Floor| {
        let f = f.under(n);
        best = Some(match best.take() { Some(b) => b.merge(f), None => f })
    };
    for (i, slug) in slugs.iter().enumerate() {
        let w = words(slug);
        let infra = app_words.iter().chain(w.iter()).any(|x| INFRA_APPS.contains(&x.as_str()));
        if w.first().is_some_and(|f| READ_VERBS.contains(&f.as_str())) {
            continue;
        }
        let n = if i == 0 {
            0
        } else {
            step_of(&|t| {
                let mut own = Vec::new();
                collect_slugs(t, &mut own, 0);
                own.contains(slug)
            })
        };
        if w.iter().any(|x| DEPLOY_TOOL_WORDS.contains(&x.as_str())) && (infra || w.iter().any(|x| x == "deploy" || x == "redeploy" || x == "rollout")) {
            add(n, ctx.deploy(format!("{slug} starts a deploy")).row("Where", server.to_string()));
        }
        if infra && w.iter().any(|x| DESTROY_WORDS.contains(&x.as_str())) {
            add(n, Floor::new(FloorKind::Destructive, format!("{slug} deletes or rebuilds something on {server}")).row("Data", "Can't be undone without a backup."));
        }
    }
    // SQL a database tool runs
    if let Some(why) = sql_texts(tool, args).iter().find_map(|t| destructive_sql(t)) {
        let n = step_of(&|t| sql_texts(tool, &serde_json::json!({ "tools": [t] })).iter().any(|t| destructive_sql(t).is_some()));
        add(n, Floor::new(FloorKind::Destructive, format!("{tool} runs {why}")).row("Data", "Can't be undone without a backup."));
    }
    // A shell an MCP server runs (a remote bash tool) is checked like Bash
    // It may run on another machine, so nothing is known about its folders
    let elsewhere = DevCtx { work: None, ..ctx.clone() };
    let tw = words(tool);
    if tw.iter().any(|x| matches!(x.as_str(), "bash" | "shell" | "exec" | "execute" | "command" | "terminal" | "run" | "ssh")) {
        for (i, key) in ["command", "cmd", "script"].into_iter().enumerate() {
            if let Some(f) = args[key].as_str().and_then(|c| shell_reason(c, &elsewhere)) {
                // The steps of its command, apart from the call and its tools
                add(1000 + i, f);
            }
        }
    }
    best
}

/// A GitHub tool (GitHub's own MCP server, or Composio's `GITHUB_*` tools, also inside
/// `COMPOSIO_MULTI_EXECUTE_TOOL`) that writes to a protected branch, merges a pull request, or
/// deletes a protected branch or a tag (Ada's review of #472, must-fix 2). It matches what
/// [`git_reason`] asks for a `git push`:
/// - a content write (`push_files`, `create_or_update_file`, `delete_file`, Composio's
///   `COMMIT_MULTIPLE_FILES` and the like) to a protected branch: [`FloorKind::PushMain`]. One
///   that names no branch is refused by the pre-push card instead;
/// - every merge tool: the base it writes to isn't in its arguments, and unknown counts as
///   protected, so [`FloorKind::PushMain`];
/// - deleting a protected branch, a tag, or a ref kwant can't read: [`FloorKind::DeleteRef`].
///
/// - creating or updating a tag ref (`GITHUB_CREATE_A_REFERENCE`, `GITHUB_UPDATE_A_REFERENCE`
///   with `tags/…` or `refs/tags/…`): a deploy, as a tag push is;
/// - updating a protected branch's ref, or a ref the call doesn't name:
///   [`FloorKind::ForcePush`] with `force`, else [`FloorKind::PushMain`]. Creating a ref the
///   call doesn't name could make a tag, so it asks as a deploy.
///
/// `create_branch` and creating a branch ref add a ref and write no content, so they don't ask.
fn github_reason(server: &str, tool: &str, args: &Value, ctx: &DevCtx, depth: usize) -> Option<Floor> {
    if depth > 2 {
        return None;
    }
    let mut best: Option<Floor> = None;
    // The call itself is step 0, each tool in it a step after that
    let mut add = |n: usize, f: Floor| {
        let f = f.under(n);
        best = Some(match best.take() { Some(b) => b.merge(f), None => f })
    };
    if let Some(list) = args["tools"].as_array() {
        for (i, t) in list.iter().take(20).enumerate() {
            if let Some(slug) = t["tool_slug"].as_str().or(t["slug"].as_str()) {
                if let Some(f) = github_reason(server, slug, &t["arguments"], ctx, depth + 1) {
                    add(i + 1, f);
                }
            }
        }
    }
    let lower = tool.to_ascii_lowercase();
    let github = lower.starts_with("github_") || server.to_ascii_lowercase().contains("github");
    let name = lower.strip_prefix("github_").unwrap_or(&lower);
    let has_repo = args["owner"].is_string() && args["repo"].is_string();
    let branch_arg = |keys: &[&str]| keys.iter().find_map(|k| args[*k].as_str()).map(str::trim).filter(|b| !b.is_empty()).map(String::from);
    let w = words(name);
    let read = w.first().is_some_and(|f| READ_VERBS.contains(&f.as_str()));
    match name {
        n if has_repo && CONTENT_WRITES.contains(&n) => {
            if let Some(b) = branch_arg(&["branch"]) {
                if ctx.is_protected(&b) {
                    let b = b.trim_start_matches("refs/heads/").to_string();
                    let f = Floor::new(FloorKind::PushMain, format!("{tool} writes commits straight to {b} on GitHub")).row("What changes", format!("New commits land on {b}."));
                    // The one GitHub write the pre-push check would read
                    add(0, Floor { push: true, ..f });
                }
            }
        }
        _ if !read && (github || has_repo) && w.iter().any(|x| x == "merge") => {
            add(0, Floor::new(FloorKind::PushMain, format!("{tool} writes a pull request's commits to its base branch, which the call doesn't name, so it counts as protected"))
                .row("What changes", "The pull request's commits land on its base branch."));
        }
        _ if !read && (github || has_repo) && w.iter().any(|x| x == "delete") && w.iter().any(|x| matches!(x.as_str(), "branch" | "ref" | "reference")) => {
            let r = branch_arg(&["branch", "ref", "branch_name", "name"]).unwrap_or_default();
            let r = r.trim_start_matches("refs/");
            let tag = r.starts_with("tags/");
            let b = r.trim_start_matches("heads/");
            if r.is_empty() || tag || ctx.is_protected(b) || looks_like_version(b) {
                let shown = if r.is_empty() { "a ref kwant can't read from the call".to_string() } else { b.to_string() };
                add(0, Floor::new(FloorKind::DeleteRef, format!("{tool} deletes {shown} on GitHub")).row("What changes", format!("{shown} is deleted on GitHub.")));
            }
        }
        _ if !read
            && (github || has_repo)
            && w.iter().any(|x| matches!(x.as_str(), "update" | "create"))
            && w.iter().any(|x| matches!(x.as_str(), "ref" | "reference")) =>
        {
            // Ada's review of #472, round 2, must-fix 2: moving a ref is a push. A tag can start a
            // release; updating a protected branch (or one the call doesn't name) is a push to
            // it, forced when `force` is set. Creating a branch ref writes no content.
            let create = w.iter().any(|x| x == "create") && !w.iter().any(|x| x == "update");
            let force = args["force"].as_bool().unwrap_or(false) || args["force"].as_str().is_some_and(|f| f.eq_ignore_ascii_case("true"));
            let raw = branch_arg(&["ref", "branch", "name"]).unwrap_or_default();
            let r = raw.trim_start_matches("refs/");
            let named_branch = r.starts_with("heads/");
            let b = r.strip_prefix("heads/").unwrap_or(r);
            let tag = r.starts_with("tags/") || (!named_branch && looks_like_version(b));
            if tag {
                let t = r.trim_start_matches("tags/");
                add(0, ctx.deploy(format!("{tool} sends the tag {t} to GitHub, which can start a release")));
            } else if r.is_empty() {
                let what = "a ref kwant can't read from the call";
                if create {
                    // It could be a tag
                    add(0, ctx.deploy(format!("{tool} creates {what}, which could be a tag that starts a release")));
                } else if force {
                    add(0, Floor::new(FloorKind::ForcePush, format!("{tool} force-moves {what}, so it counts as protected")).row("What changes", "The ref is rewritten; commits others have can be lost."));
                } else {
                    add(0, Floor::new(FloorKind::PushMain, format!("{tool} moves {what}, so it counts as protected")).row("What changes", "The ref moves to a new commit."));
                }
            } else if !create && ctx.is_protected(b) {
                if force {
                    add(0, Floor::new(FloorKind::ForcePush, format!("{tool} force-moves {b} on GitHub")).row("What changes", format!("{b} is rewritten; commits others have can be lost.")));
                } else {
                    add(0, Floor::new(FloorKind::PushMain, format!("{tool} moves {b} to a new commit on GitHub")).row("What changes", format!("New commits land on {b}.")));
                }
            }
        }
        _ => {}
    }
    best
}

/// The tools that write files to a git host (`GITHUB_` cut off, lower-cased).
const CONTENT_WRITES: &[&str] = &["push_files", "commit_multiple_files", "create_or_update_file", "create_or_update_file_contents", "delete_file", "delete_a_file"];

/// Whether `tool` only writes files to a repo on a git host.
fn writes_content(tool: &str, args: &Value) -> bool {
    let lower = tool.to_ascii_lowercase();
    CONTENT_WRITES.contains(&lower.strip_prefix("github_").unwrap_or(&lower)) && args["owner"].is_string() && args["repo"].is_string()
}

/// The texts in a call that could be SQL it runs. Files written to a git host aren't: pushing one
/// runs nothing, and a CSS class (`className="truncate …"`) would read as a statement. That goes
/// for such a tool inside a multi-execute too; its other tools are still read.
fn sql_texts(tool: &str, args: &Value) -> Vec<String> {
    let mut texts = Vec::new();
    if writes_content(tool, args) {
        return texts;
    }
    let mut args = args.clone();
    for t in args.get_mut("tools").and_then(Value::as_array_mut).into_iter().flatten() {
        let slugs: Vec<&str> = ["tool_slug", "slug"].iter().filter_map(|k| t[*k].as_str()).collect();
        if !slugs.is_empty() && slugs.iter().all(|s| writes_content(s, &t["arguments"])) {
            t["arguments"] = Value::Null;
        }
    }
    collect_strings(&args, &mut texts, 0);
    texts
}

fn collect_strings(v: &Value, out: &mut Vec<String>, depth: usize) {
    if depth > 4 || out.len() > 50 {
        return;
    }
    match v {
        Value::String(s) => out.push(s.chars().take(20_000).collect()),
        Value::Object(m) => m.values().for_each(|x| collect_strings(x, out, depth + 1)),
        Value::Array(a) => a.iter().for_each(|x| collect_strings(x, out, depth + 1)),
        _ => {}
    }
}

/// A tool whose first action word is one of these only reads.
const READ_VERBS: &[&str] = &[
    "get", "list", "retrieve", "search", "find", "read", "fetch", "describe", "view", "show", "count", "lookup", "query", "inspect",
    "status", "info", "logs", "log", "whoami", "docs",
];

/// `snake_case`, `kebab-case` and `camelCase` words, lower-cased.
pub(crate) fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        cur.extend(c.to_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// SQL that drops, empties or rewrites data: `DROP TABLE|DATABASE|SCHEMA`, `TRUNCATE`,
/// `DELETE FROM` or `UPDATE … SET` with no `WHERE`, `ALTER TABLE … DROP`, and the Redis/Mongo
/// equivalents.
pub fn destructive_sql(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let flat: String = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    for (pat, what) in [
        ("drop table", "DROP TABLE"),
        ("drop database", "DROP DATABASE"),
        ("drop schema", "DROP SCHEMA"),
        ("drop collection", "DROP COLLECTION"),
        ("truncate table", "TRUNCATE"),
        ("flushall", "FLUSHALL"),
        ("flushdb", "FLUSHDB"),
        ("dropdatabase(", "dropDatabase()"),
        (".drop(", "a collection drop"),
        ("deletemany({})", "deleteMany({})"),
    ] {
        if flat.contains(pat) {
            return Some(what.to_string());
        }
    }
    if flat.contains("alter table") && flat.contains(" drop ") {
        return Some("ALTER TABLE … DROP".into());
    }
    if starts_sql(&flat, "truncate ") {
        return Some("TRUNCATE".into());
    }
    // DELETE FROM x and UPDATE x SET with no WHERE, statement by statement
    for stmt in flat.split(';') {
        if let Some(i) = stmt.find("delete from ") {
            if !stmt[i..].contains(" where ") {
                return Some("DELETE FROM with no WHERE".into());
            }
        }
        if update_without_where(stmt) {
            return Some("UPDATE with no WHERE".into());
        }
    }
    None
}

/// Whether everything in `sql` drops, empties or rewrites data, statement by statement
/// ([`destructive_sql`] finds one such statement among others). Each must have one of the shapes
/// read here, to its last word: whatever else it says could do something else.
pub(crate) fn only_destroys(sql: &str) -> bool {
    let flat = sql.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ").replace(" ,", ",").replace(", ", ",");
    if flat.contains(['(', '\\', '#']) || flat.contains("--") || flat.contains("/*") {
        return false;
    }
    let mut any = false;
    flat.split(';').map(str::trim).filter(|s| !s.is_empty() && !matches!(*s, "begin" | "commit")).all(|s| {
        any = true;
        destroys(&s.split(' ').collect::<Vec<_>>())
    }) && any
}

/// One statement of [`only_destroys`], in lower case, `a, b` written as `a,b`.
fn destroys(words: &[&str]) -> bool {
    // Names, one or `a,b`, then nothing but how the drop goes on
    fn named(words: &[&str]) -> bool {
        let words = words.strip_prefix(&["if", "exists"]).unwrap_or(words);
        let words = words.strip_prefix(&["only"]).unwrap_or(words);
        let Some((names, tail)) = words.split_first() else { return false };
        let name = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || "_.-$\"`[]".contains(c));
        names.split(',').all(name) && tail.iter().all(|t| matches!(*t, "cascade" | "restrict" | "restart" | "continue" | "identity"))
    }
    match words {
        ["drop", "table" | "database" | "schema", rest @ ..] | ["truncate", "table", rest @ ..] | ["truncate", rest @ ..] => named(rest),
        ["delete", "from", rest @ ..] => named(rest),
        // `alter table t drop column a,drop column b`
        ["alter", "table", rest @ ..] => {
            let rest = rest.strip_prefix(&["if", "exists"]).unwrap_or(rest);
            let rest = rest.strip_prefix(&["only"]).unwrap_or(rest);
            let Some((table, parts)) = rest.split_first() else { return false };
            let parts = parts.join(" ");
            named(&[*table]) && parts.split(',').all(|part| match part.split(' ').collect::<Vec<_>>().as_slice() {
                ["alter", "column", col, "drop", "default"] | ["alter", "column", col, "drop", "not", "null"] => named(&[*col]),
                ["drop", "primary", "key"] => true,
                ["drop", "foreign", "key", what] => named(&[*what]),
                ["drop", "column" | "constraint" | "index" | "partition", what @ ..] | ["drop", what @ ..] => named(what),
                _ => false,
            })
        }
        ["update", rest @ ..] => {
            let rest = rest.strip_prefix(&["only"]).unwrap_or(rest);
            matches!(rest, [table, "set", what @ ..] if named(&[*table]) && only_sets(&what.join(" ")))
        }
        _ => false,
    }
}

/// `a = 1,b = 'x'`: each name is given one plain value, and nothing follows the last.
fn only_sets(text: &str) -> bool {
    fn word(text: &str) -> &str {
        text.trim_start().trim_start_matches(|c: char| c.is_alphanumeric() || "_.-$\"`[]".contains(c))
    }
    let mut rest = text;
    loop {
        let after = word(rest);
        if after.len() == rest.trim_start().len() {
            return false;
        }
        let Some(value) = after.trim_start().strip_prefix('=').map(str::trim_start) else { return false };
        // A text in quotes (`''` in it is a quote) or one word
        let end = match value.strip_prefix('\'') {
            None => word(value),
            Some(mut text) => loop {
                let Some((_, after)) = text.split_once('\'') else { return false };
                match after.strip_prefix('\'') {
                    Some(more) => text = more,
                    None => break after,
                }
            },
        };
        if end.len() == value.len() {
            return false;
        }
        match end.trim_start().strip_prefix(',') {
            Some(more) => rest = more,
            None => return end.trim().is_empty(),
        }
    }
}

/// Whether a call has SQL that is a step next to anything that isn't one ([`only_destroys`]): in the
/// same text, another field or a list of statements. Every text of more than one word counts, so a
/// description does too. Unlike [`sql_texts`] this reads all of the call, however long or deep.
pub(crate) fn sql_does_more(tool: &str, args: &Value) -> bool {
    fn texts<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
        match v {
            Value::String(s) => out.push(s),
            Value::Object(m) => m.values().for_each(|x| texts(x, out)),
            Value::Array(a) => a.iter().for_each(|x| texts(x, out)),
            _ => {}
        }
    }
    // A list with a step in it is a list of statements, where one word can be one too (`SHUTDOWN`)
    fn mixed(v: &Value) -> bool {
        match v {
            Value::Object(m) => m.values().any(mixed),
            Value::Array(a) => {
                let all: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
                (all.iter().any(|t| destructive_sql(t).is_some()) && !only_destroys(&all.join(";"))) || a.iter().any(mixed)
            }
            _ => false,
        }
    }
    let one_word = |t: &str| t.chars().all(|c| c.is_alphanumeric() || "_-.:/@=+,".contains(c));
    let mut all = Vec::new();
    texts(args, &mut all);
    let more = || all.iter().any(|t| !one_word(t.trim()) && !only_destroys(t)) || mixed(args);
    sql_texts(tool, args).iter().any(|t| destructive_sql(t).is_some()) && more()
}

/// `UPDATE t SET …` with no `WHERE`. `UPDATE` must start the statement or a quoted argument
/// (`psql -c 'UPDATE t SET x=1'`) and `SET` follow the table, so prose such as "update the docs
/// and set a date" in a message doesn't count.
fn update_without_where(stmt: &str) -> bool {
    stmt.match_indices("update ").any(|(i, _)| {
        let before = stmt[..i].trim_end();
        let starts = before.is_empty() || matches!(before.as_bytes().last(), Some(b'\'' | b'"' | b'(' | b'`'));
        let mut rest = stmt[i + 7..].split_whitespace();
        let table = match rest.next() {
            Some("only") => rest.next(),
            t => t,
        };
        starts && table.is_some() && rest.next() == Some("set") && !stmt[i..].contains(" where ")
    })
}

fn starts_sql(flat: &str, kw: &str) -> bool {
    // A statement starts the text, follows a `;`, or opens a quoted argument (`-c 'TRUNCATE x'`)
    flat.split([';', '\'', '"']).any(|s| s.trim_start().starts_with(kw))
}

/// Why a shell command hits the floor, or `None`.
pub fn shell_reason(command: &str, ctx: &DevCtx) -> Option<Floor> {
    shell_reason_at(command, ctx, 0, false)
}

/// Whether `text` names a database client.
fn has_db_client(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')).any(|w| DB_CLIENTS.contains(&w))
}

/// Why one program with its arguments, quotes already removed, is a production step by itself. The
/// `NAME=value` words set for it stand in front, as typed.
/// `remote`: it runs on another machine. `whole`: a delete's paths mean what they say
/// ([`only_here`]).
pub(crate) fn step_reason(words: &[&str], ctx: &DevCtx, remote: bool, whole: bool) -> Option<Floor> {
    let set = words.iter().take_while(|w| crate::mcp::shell_risk::assignment(w).is_some()).count();
    let env_prod = words[..set].iter().any(|w| prod_env(w));
    let (program, a) = words[set..].split_first()?;
    let program = plain_name(program.rsplit('/').next().unwrap_or(program));
    if matches!(program.as_str(), "rm" | "shred" | "unlink") {
        return rm_reason(&program, a, ctx.work.as_ref().filter(|_| !remote).map(|w| (w, whole)));
    }
    if DB_CLIENTS.contains(&program.as_str()) {
        if let Some(why) = a.iter().find_map(|text| destructive_sql(text)) {
            return Some(Floor::new(FloorKind::Destructive, format!("This database command runs {why}")));
        }
    }
    match program.as_str() {
        // The script it runs, by its name; the text after a `-c` is read as a command of its own
        "bash" | "sh" | "zsh" | "dash" => {
            let inline = a.iter().take_while(|x| x.starts_with('-')).any(|x| !x.starts_with("--") && x.contains('c'));
            first_operand(a, &["-o", "+o", "-O", "+O", "--rcfile", "--init-file"]).filter(|_| !inline).and_then(|script| script_reason(script, ctx))
        }
        // In quotes again: its script is one word
        "lftp" => lftp_reason(&words[set..].iter().map(|w| format!("'{}'", w.replace('\'', "'\\''"))).collect::<Vec<_>>().join(" "), ctx, &[]),
        _ => program_reason(&program, a, ctx, env_prod, remote, &[]),
    }
}

/// [`step_reason`] as `shell_risk::beyond_steps` asks for it: for each program of a command in
/// turn. `named`: the kinds of step the card names; one of another kind isn't covered, whatever made
/// the card miss it.
///
/// A push that names no branch is judged by the branch of the folder it runs in (`branch_at`), or by
/// the one a `git switch` there went to, and by every branch in `heads` (those of its card). Unless
/// each step of the line runs only when the one before worked (`chained`), it may also run in any
/// folder the line has been in. Where the branch can't be told, it isn't covered.
pub(crate) fn step_finder(ctx: DevCtx, heads: Vec<Option<String>>, whole: bool, named: Vec<FloorKind>, chained: bool, branch_at: impl Fn(&Path) -> Option<String> + 'static) -> Box<crate::mcp::shell_risk::Floored> {
    use crate::mcp::shell_risk::{Runs, UNREADABLE};
    // The branches a push may go from, and the one of the folder the line is in, once a switch told it
    let heads = std::cell::RefCell::new(heads);
    let here = std::cell::RefCell::new(None::<(PathBuf, Option<String>)>);
    let seen = std::cell::RefCell::new(Vec::<PathBuf>::new());
    let (lost, unsure) = (std::cell::Cell::new(false), std::cell::Cell::new(false));
    Box::new(move |words, runs| {
        let (remote, folder) = match runs {
            Runs::Here(folder) => (false, folder),
            Runs::Elsewhere => (true, None),
        };
        if let Some(folder) = folder.filter(|f| !seen.borrow().iter().any(|s| s == f)) {
            seen.borrow_mut().push(folder.to_path_buf());
        }
        // Whatever is set in front of it, and by its path too, a switch moves the next push
        let set = words.iter().take_while(|w| crate::mcp::shell_risk::assignment(w).is_some()).count();
        let (written, a) = words[set..].split_first().filter(|_| !remote).map_or(("", &[][..]), |(p, a)| (word_name(p), a));
        let name = plain_name(written);
        let program = name.as_str();
        // From another folder any of the branches may be the one there
        let elsewhere = program == "git" && a.iter().take_while(|x| x.starts_with('-')).any(|x| *x == "-C" || x.starts_with("--git-dir") || x.starts_with("--work-tree"));
        if matches!(program, "cd" | "pushd" | "popd") {
            *here.borrow_mut() = None;
        }
        if program == "git" {
            if git_restores(a) {
                return None;
            }
            let spelled = switch_spelled_out(a);
            if let Some(head) = git_switches_to(&spelled.iter().map(String::as_str).collect::<Vec<_>>(), &ctx) {
                let head = head.filter(|_| !may_not_switch(&spelled));
                if !heads.borrow().contains(&head) {
                    heads.borrow_mut().push(head.clone());
                }
                // `git switch -`, also for a push from a folder below
                unsure.set(unsure.get() || head.is_none());
                // The other folder can be this one (`-C .`), and only `git` as the shell knows it surely switched
                *here.borrow_mut() = folder.filter(|_| !elsewhere && written == "git").map(|f| (f.to_path_buf(), head));
                return None;
            }
            if git_moves_push(a) {
                lost.set(true);
            } else if lost.get() && pushes_head(a) {
                return Some(Err(UNREADABLE.into()));
            }
        }
        let switched = here.borrow().clone().filter(|(at, _)| !elsewhere && folder == Some(at)).map(|(_, head)| head);
        let mut heads = switched.clone().map_or_else(|| heads.borrow().clone(), |head| vec![head]);
        let pushed = &words[(set + 1).min(words.len())..];
        if plain_name(word_name(words[set..].first().unwrap_or(&""))) == "git" && pushes_head(pushed) && !pushes_only_tags(pushed) {
            let Some(folder) = folder.map(|f| git_folder(f, a)) else { return Some(Err(UNREADABLE.into())) };
            let told: Vec<Option<String>> = match switched {
                Some(head) if chained => vec![head],
                _ if unsure.get() => vec![None],
                _ => {
                    let been = seen.borrow().iter().filter(|_| !chained).cloned().collect::<Vec<_>>();
                    been.iter().chain([&folder]).map(|f| branch_at(f)).collect()
                }
            };
            if told.contains(&None) {
                return Some(Err(UNREADABLE.into()));
            }
            heads.extend(told);
        }
        let found: Vec<Floor> = heads.iter().map(|h| step_reason(words, &DevCtx { head_branch: h.clone(), ..ctx.clone() }, remote, whole)).collect::<Option<_>>()?;
        let unnamed = found.iter().find_map(|f| f.unnamed(&named)).map(String::from);
        (!found.is_empty()).then(|| unnamed.map_or(Ok(()), Err))
    })
}

/// Whether all of `command` is joined by `&&`, so that each step runs in the shell the one before
/// left, and only when that worked. Up to its last push: what follows (`2>&1 | tail -5; echo "done"`)
/// moves none. Where a later word could still turn out to be a push, all of it counts.
pub(crate) fn chained(command: &str) -> bool {
    // As the shell joins it: `pu"sh"` is a push
    let plain = command.replace("\\\n", "").replace(['\'', '"', '\\'], "");
    let last = plain.match_indices("push").map(|(at, _)| at).filter(|at| !plain[at + 4..].starts_with(char::is_alphanumeric)).last();
    let end = last.filter(|at| !plain[*at..].contains(['$', '`', '{', '*', '?', '['])).unwrap_or(plain.len());
    plain[..end].split("&&").all(|step| !step.contains([';', '&', '|', '\n']))
}

/// The folder a git command run in `folder` works in, after its `-C`s.
fn git_folder(folder: &Path, a: &[&str]) -> PathBuf {
    let options = &a[..a.len() - git_sub(a).len()];
    options.windows(2).filter(|w| w[0] == "-C").fold(folder.to_path_buf(), |at, w| at.join(w[1]))
}

/// A `git switch` or `git checkout` with each option spelled out, as [`git_switches_to`] reads them:
/// `-bnext`, `-qcnext`, `--create=next` and `--cre next` are `-b next`, `-q -c next`, `--create next`.
fn switch_spelled_out(a: &[&str]) -> Vec<String> {
    let sub = git_sub(a);
    let mut out: Vec<String> = a[..a.len() - sub.len()].iter().map(|x| x.to_string()).collect();
    let Some((name, args)) = sub.split_first().filter(|(s, _)| matches!(**s, "checkout" | "switch")) else { return a.iter().map(|x| x.to_string()).collect() };
    let creates = if *name == "checkout" { ['b', 'B'] } else { ['c', 'C'] };
    out.push(name.to_string());
    let mut args = args.iter();
    while let Some(x) = args.next() {
        if *x == "--" {
            out.push(x.to_string());
            out.extend(args.map(|x| x.to_string()));
            break;
        }
        if let Some(long) = x.strip_prefix("--") {
            let (key, value) = long.split_once('=').map_or((long, None), |(k, v)| (k, Some(v)));
            // git takes the start of an option's name; the ones that start alike ask as well
            let full = ["create", "force-create", "orphan", "detach"].iter().find(|o| key.len() > 1 && o.starts_with(key) && !"force".starts_with(key));
            out.push(format!("--{}", full.unwrap_or(&key)));
            out.extend(value.map(String::from));
            continue;
        }
        let Some(short) = x.strip_prefix('-').filter(|s| !s.is_empty()) else {
            out.push(x.to_string());
            continue;
        };
        for (i, c) in short.char_indices() {
            out.push(if c == 'd' { "--detach".into() } else { format!("-{c}") });
            if creates.contains(&c) {
                out.extend(Some(&short[i + 1..]).filter(|v| !v.is_empty()).map(|v| v.to_string()));
                break;
            }
        }
    }
    out
}

/// Whether a switch, spelled out, may leave the branch as it is (`-p`, `--help`, `git --version
/// switch main`), or goes to one [`git_switches_to`] doesn't name (`git checkout next --`).
fn may_not_switch(spelled: &[String]) -> bool {
    let a: Vec<&str> = spelled.iter().map(String::as_str).collect();
    let args = git_sub(&a);
    let mut before = a[..a.len() - args.len()].iter();
    while let Some(x) = before.next() {
        match *x {
            "-C" | "-c" | "--git-dir" | "--work-tree" => drop(before.next()),
            "--no-pager" | "-P" | "--paginate" | "-p" | "--no-optional-locks" => {}
            _ => return true,
        }
    }
    // git takes the start of an option's name
    let odd = |x: &str| matches!(x, "-p" | "-h") || x.strip_prefix("--").is_some_and(|k| k.len() > 1 && ["patch", "help", "pathspec-from-file"].iter().any(|o| o.starts_with(k)));
    args.last() == Some(&"--") || args.iter().take_while(|x| **x != "--").any(|x| odd(x))
}

/// The words of a git command from its subcommand on.
fn git_sub<'a, 'b>(a: &'a [&'b str]) -> &'a [&'b str] {
    let mut i = 0;
    while i < a.len() && a[i].starts_with('-') {
        i += if matches!(a[i], "-C" | "-c" | "--git-dir" | "--work-tree") { 2 } else { 1 };
    }
    &a[i.min(a.len())..]
}

/// Whether a git command only puts files back (`git checkout main -- notes.txt`): the branch stays.
fn git_restores(a: &[&str]) -> bool {
    let Some(("checkout", args)) = git_sub(a).split_first().map(|(s, r)| (*s, r)) else { return false };
    let Some(at) = args.iter().position(|x| *x == "--") else { return false };
    at + 1 < args.len() && !args[..at].iter().any(|x| matches!(*x, "-b" | "-B" | "--orphan" | "--detach"))
}

/// Whether a git command other than a switch can change where a push that names no branch goes:
/// it puts another branch in front, or renames the one there or what it follows.
fn git_moves_push(a: &[&str]) -> bool {
    let Some((sub, args)) = git_sub(a).split_first() else { return false };
    let short = |letters: &str| args.iter().any(|x| x.starts_with('-') && !x.starts_with("--") && x.contains(|c| letters.contains(c)));
    match *sub {
        "symbolic-ref" | "update-ref" | "bisect" => true,
        "branch" => short("mMcCu") || args.iter().any(|x| ["--move", "--copy", "--set-upstream-to", "--unset-upstream"].iter().any(|k| x.len() > 2 && k.starts_with(x.split('=').next().unwrap_or(x)))),
        // It can put another branch in a folder that was there already
        "worktree" => matches!(args.first(), Some(&"add" | &"move")),
        "stash" => args.first() == Some(&"branch"),
        // `git rebase main next` goes to `next` first
        "rebase" => args.iter().filter(|x| !x.starts_with('-')).count() > 1,
        _ => false,
    }
}

/// Whether a git command is a push of whatever branch is in front.
fn pushes_head(a: &[&str]) -> bool {
    let Some(("push", args)) = git_sub(a).split_first().map(|(s, r)| (*s, r)) else { return false };
    let names: Vec<&&str> = args.iter().filter(|x| !x.starts_with('-')).collect();
    // `HEAD:` and `+HEAD` too
    names.len() < 2 || names[1..].iter().any(|n| matches!(n.trim_start_matches('+').trim_end_matches(':'), "HEAD" | "@"))
}

/// Whether a git command is a `git push --tags` that names no branch: it pushes tags and nothing else.
fn pushes_only_tags(a: &[&str]) -> bool {
    let args = git_sub(a);
    args.contains(&"--tags") && !args.iter().any(|x| matches!(*x, "--all" | "--branches" | "--mirror")) && args.iter().skip(1).filter(|x| !x.starts_with('-')).count() < 2
}

/// `over_ssh`: the command runs on another machine (`ssh host '…'`), where a compose `up` is a
/// deploy whatever the space's hint says.
fn shell_reason_at(command: &str, ctx: &DevCtx, depth: usize, over_ssh: bool) -> Option<Floor> {
    if depth > 3 {
        return None;
    }
    let mut best: Option<Floor> = None;
    // Each finding with the segment it is about
    let mut add = |n: usize, f: Floor| {
        let f = f.under(n);
        best = Some(match best.take() { Some(b) => b.merge(f), None => f })
    };
    // SQL through a database client anywhere in the command
    if has_db_client(command) {
        if let Some(why) = destructive_sql(command) {
            // The segment that has both, else a step of its own (a here-document, a pipe)
            let n = match command.contains(CUTS) {
                false => 0,
                true => command.split(CUTS).position(|s| has_db_client(s) && destructive_sql(s).is_some()).unwrap_or(usize::MAX),
            };
            add(n, Floor::new(FloorKind::Destructive, format!("This database command runs {why}")).row("Data", "Can't be undone without a backup."));
        }
    }
    let mut ssh_host: Option<String> = None;
    // `R=root@1.2.3.4; ssh $R …`: plain assignments made in this command, so Where can name the
    // server (22f). `None` marks a name whose value can't be told.
    let mut vars: Vec<(String, Option<String>)> = Vec::new();
    // A `git checkout`/`git switch` earlier in the chain changes what a bare `git push` pushes
    let mut cur = ctx.clone();
    // The same with the switches of a `git.exe` followed too, for what is written so itself: whether
    // it ran can't be told here, so a push by `git` is judged as if it hadn't
    let mut also = ctx.clone();
    // `ssh host 'cd /srv && docker compose up -d'`: the quoted remote command spans segments;
    // the quote still open after `ssh`, until it closes
    let mut ssh_quote: Option<char> = None;
    // 0.12.14: where a `cd` earlier in this `&&` chain moved to (`Some("")`: where the command
    // started; `None`: can't tell), and the folders a plain `mkdir` made in it
    let mut dir = Workdir::new();
    for (n, segment) in command.split(CUTS).enumerate() {
        let at = segment.as_ptr() as usize - command.as_ptr() as usize;
        dir.step(command, at, segment);
        let remote = ssh_quote.is_some();
        if let Some(q) = ssh_quote {
            if segment.matches(q).count() % 2 == 1 {
                ssh_quote = None;
            }
        }
        let over_ssh = over_ssh || remote;
        // A push goes on after a copied stream (`git push 2>&1 origin main`)
        let whole = segment.split_whitespace().any(|w| plain_name(word_name(w)) == "git").then(|| rest_of_step(&command[at..])).filter(|t| says_push(t));
        let words: Vec<String> = whole
            .as_deref()
            .unwrap_or(segment)
            .split_whitespace()
            .map(|w| w.trim_matches(|c| c == '\'' || c == '"').to_string())
            .filter(|w| !w.is_empty())
            .collect();
        // A `git` with a quoted text in its options or before it, or after a `{`, is read as the
        // shell reads it too
        if let Some(f) = quoted_git_reason(command, segment, (&cur, &also), &vars) {
            add(n, f);
        }
        // Env assignments, and wrappers that run the rest of the line (with their own flags)
        let mut i = 0;
        let mut env_prod = false;
        // A wrapper written another way (`env.exe`)
        let mut renamed = false;
        let mut assigned: Vec<&str> = Vec::new();
        while i < words.len() {
            let w = words[i].as_str();
            if w.contains('=') && !w.starts_with('-') {
                env_prod |= prod_env(w);
                assigned.push(w);
                i += 1;
            } else if let Some(n) = wrapper_len(w.trim_start_matches('\\'), &words[i + 1..]) {
                renamed |= !is_plain(w.trim_start_matches('\\'));
                i = (i + n).min(words.len());
            } else {
                break;
            }
        }
        // A bare `R=…` (or `export R=…`) sets R for the rest of this command; `R=… cmd` only for
        // cmd. Assignments in the remote half of `ssh host '…'` are the server's, not ours.
        let export = words.get(i).is_some_and(|w| w == "export" || w == "declare" || w == "local" || w == "readonly");
        if !remote && !renamed && (i == words.len() || export) {
            let more = if export { &words[i + 1..] } else { &[][..] };
            for w in assigned.iter().copied().chain(more.iter().map(String::as_str).filter(|w| !w.starts_with('-'))) {
                set_var(&mut vars, w);
            }
        }
        let Some((program, args)) = words[i..].split_first() else { continue };
        // `\git` skips aliases and still runs git
        let program = program.trim_start_matches('\\');
        let written = program.rsplit('/').next().unwrap_or(program).to_lowercase();
        let program = plain_name(&written);
        renamed |= program != written;
        let now = if renamed { &also } else { &cur };
        // A delete's paths are read as the shell reads them, a quoted one with a space included
        let deletes = matches!(program.as_str(), "rm" | "shred" | "unlink");
        let read = if deletes && depth == 0 && !over_ssh && !dir.in_quote { delete_words(command, at, &program) } else { None };
        let place = read.as_ref().and_then(|(_, whole)| Some((ctx.work.as_ref()?, *whole && only_here(command))));
        // `C:\app\data` without quotes loses its `\` in that reading, and another machine's shell may
        // be PowerShell, which keeps it: such words are also read as written
        let windows: Vec<&str> = args.iter().map(String::as_str).filter(|w| w.starts_with('-') || windows_path(w)).collect();
        let args: Vec<String> = read.map_or_else(|| args.to_vec(), |(words, _)| words);
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        // A `cd` or a plain `mkdir` here, on this machine, moves or makes the working folder
        let bare: Vec<&str> = words.iter().map(|w| w.trim_start_matches('\\')).collect();
        if !over_ssh && !renamed && dir.follow(&program, &a, segment, folder_change(&bare).is_some()) {
            continue;
        }
        // `rm -rf *` in a scratch folder this command made or moved to under /tmp clears only
        // that folder (Oleks's `mkdir -p /tmp/pinit && cd /tmp/pinit && rm -rf *`)
        let a: Vec<&str> = if program == "rm" && !over_ssh && dir.scratch() {
            a.into_iter().filter(|x| !matches!(x.trim_end_matches('/'), "*" | "." | "./*")).collect()
        } else {
            a
        };
        if deletes {
            if let Some(f) = rm_reason(&program, &a, place).or_else(|| rm_reason(&program, &windows, None)) {
                add(n, f);
            }
            continue;
        }
        // Wrappers that run another command: classify what they run
        match program.as_str() {
            "ssh" => {
                if let Some((host, rest)) = ssh_target(&a) {
                    let host = where_host(&host, &vars);
                    ssh_host = Some(host.clone());
                    ssh_quote = ['\'', '"'].into_iter().find(|q| segment.matches(*q).count() % 2 == 1);
                    if !rest.is_empty() {
                        if let Some(f) = shell_reason_at(&rest.join(" "), ctx, depth + 1, true) {
                            add(n, f.row("Where", host));
                        }
                    }
                }
                continue;
            }
            "bash" | "sh" | "zsh" | "dash" => {
                if let Some(p) = a.iter().position(|x| *x == "-c" || *x == "-lc") {
                    if let Some(f) = shell_reason_at(&a[p + 1..].join(" "), now, depth + 1, over_ssh) {
                        add(n, f);
                    }
                } else if let Some(script) = first_operand(&a, &["-o", "+o", "-O", "+O"]) {
                    if let Some(f) = script_reason(script, now) {
                        add(n, f);
                    }
                }
                continue;
            }
            "git" => {
                if let Some(head) = git_switches_to(&a, now) {
                    if !renamed {
                        cur.head_branch = head.clone();
                    }
                    also.head_branch = head;
                    continue;
                }
            }
            // lftp's own script (`-e 'mirror -R dist /www; quit'`, a here-document) has `;` and
            // newlines of its own, so it's read from the command text, not this segment's words
            "lftp" => {
                let at = segment.as_ptr() as usize - command.as_ptr() as usize;
                if let Some(f) = lftp_reason(&command[at..], now, &vars) {
                    add(n, f);
                }
                continue;
            }
            _ => {}
        }
        if let Some(f) = program_reason(&program, &a, now, env_prod, over_ssh, &vars) {
            add(n, f);
        }
    }
    best.map(|f| match ssh_host {
        Some(h) => f.row("Where", h),
        None => f,
    })
}

/// The working folder of a shell command as it runs (0.12.14): followed only across `&&`, where
/// a failed `cd` stops the chain. Any other link (`;`, `||`, `|`, a subshell, a background `&`) or a
/// quote left open makes it unknown again, and only a plain absolute or `./` path counts.
struct Workdir {
    /// `Some("")`: where the command started; `Some(path)`: a `cd` moved there; `None`: unknown.
    cwd: Option<String>,
    /// Folders a plain `mkdir` (no `-p`, so it fails on one that was there) made in this chain.
    made: Vec<String>,
    /// The command made a link or a mount before this segment: no folder counts as scratch.
    links: bool,
    /// Where the last segment with words in it ended.
    end: usize,
    /// This segment starts inside a quote: it is text, not a command of its own.
    in_quote: bool,
    /// This segment follows a `||` or a `|`: it may not run, or runs in a subshell, so a `cd` or
    /// `mkdir` in it says nothing about the folder the rest of the chain runs in.
    cond: bool,
}

impl Workdir {
    fn new() -> Self {
        Self { cwd: Some(String::new()), made: Vec::new(), links: false, end: 0, in_quote: false, cond: false }
    }

    /// Before each segment: anything but `&&` since the last one, or a quote still open, loses
    /// the folder.
    fn step(&mut self, command: &str, at: usize, segment: &str) {
        if segment.trim().is_empty() {
            return;
        }
        let link = command[self.end..at].trim();
        self.in_quote = open_quote(&command[..at]);
        self.cond = self.end > 0 && link.contains('|');
        if self.in_quote {
            self.cwd = None;
            self.made.clear();
        } else if self.end > 0 && link != "&&" {
            if self.cwd.as_deref() != Some("") {
                self.cwd = None;
            }
            self.made.clear();
        }
        self.end = at + segment.len();
        // Any `ln`, `mount` or `bindfs` word before here, quoted or not, or anything up to and
        // including this segment that moves the folder some other way
        self.links = command[..at]
            .split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')' | '`' | '\'' | '"'))
            .any(|w| matches!(plain_name(w.rsplit('/').next().unwrap_or(w)).as_str(), "ln" | "mount" | "bindfs"))
            || moves_elsewhere(&command[..at + segment.len()]);
    }

    /// Follows `cd`/`pushd` and a plain `mkdir`; true when the segment was a `cd` (nothing else
    /// to classify in it). `moves`: it moves this shell; behind `env` or `command -v` it doesn't, and the
    /// folder is unknown.
    fn follow(&mut self, program: &str, a: &[&str], segment: &str, moves: bool) -> bool {
        let quoted = self.in_quote || segment.contains(['\'', '"', '\\']);
        match program {
            "cd" | "pushd" => {
                let ops: Vec<&str> = a.iter().copied().skip_while(|x| matches!(*x, "-P" | "-L" | "-e" | "-@" | "--")).collect();
                self.cwd = match (ops.as_slice(), quoted) {
                    ([to], false) if (moves || !moves) && !self.cond => self.resolve(to),
                    _ => None,
                };
                true
            }
            "mkdir" => {
                let parents = a.iter().any(|x| *x == "--parents" || (x.starts_with('-') && !x.starts_with("--") && x.contains('p')));
                if !parents && !quoted && !self.cond {
                    let ops = a.iter().filter(|x| !x.starts_with('-'));
                    let made: Vec<String> = ops.filter_map(|x| self.resolve(x)).collect();
                    self.made.extend(made);
                }
                false
            }
            _ => false,
        }
    }

    /// An absolute path, or `./x` below a known folder; none for anything the shell would expand,
    /// a `..`, or `-` (the previous folder).
    fn resolve(&self, to: &str) -> Option<String> {
        if to.is_empty() || to.contains(['$', '~', '*', '?', '[', '{', '`', '\\']) {
            return None;
        }
        let path = if to.starts_with('/') {
            to.to_string()
        } else {
            let rest = to.strip_prefix("./")?;
            match self.cwd.as_deref() {
                Some(base) if !base.is_empty() => format!("{base}/{rest}"),
                _ => return None,
            }
        };
        let mut parts: Vec<&str> = Vec::new();
        for p in path.split('/') {
            match p {
                "" | "." => {}
                ".." => return None,
                p => parts.push(p),
            }
        }
        Some(format!("/{}", parts.join("/")))
    }

    /// The folder is one this command made, or one below `/tmp`, and nothing in the command links.
    fn scratch(&self) -> bool {
        let Some(cwd) = self.cwd.as_deref().filter(|c| !c.is_empty()) else { return false };
        let under = |root: &str| cwd.strip_prefix(root).is_some_and(|rest| rest.starts_with('/') && rest.len() > 1);
        let tmp = ["/tmp", "/private/tmp"].iter().any(|r| under(r));
        let made = self.made.iter().any(|m| cwd == m || under(m));
        !self.links && (tmp || made)
    }
}

/// Whether `text` moves the working folder in a way [`Workdir`] doesn't follow, or runs a command
/// it can't read (Rigel's S1 on #2150): `builtin cd`, `popd`, `source`/`.` (a script can `cd`),
/// `chroot`, `env -C`, `sudo -D`/`--chdir`, or a command word from a variable or a substitution
/// (`$L -s …`, `$(echo ln) …`), or one spelled with a quote, a backslash or a `$` inside it
/// (Rigel's S2: `c"d"`, `c\d`, `cd$IFS/srv`). Then no folder counts as scratch.
fn moves_elsewhere(text: &str) -> bool {
    if text.contains('`') || text.contains("$(") {
        return true;
    }
    text.split([';', '&', '|', '(', ')', '\n']).any(|seg| {
        let words: Vec<&str> = seg.split_whitespace().skip_while(|w| is_assignment(w)).collect();
        let Some(first) = words.first() else { return false };
        let first = first.trim_start_matches('\\');
        if first.contains(['"', '\'', '\\', '$']) {
            return true;
        }
        let first = plain_name(first.rsplit('/').next().unwrap_or(first));
        let first = first.as_str();
        let chdir_flag = |w: &&str| matches!(*w, "-C" | "-D" | "--chdir") || w.starts_with("--chdir=") || w.starts_with("-C") || w.starts_with("-D");
        // What [`Workdir::follow`] doesn't see as a `cd`: one behind `builtin` or a `!`, and one behind
        // `command` that is spelled so it can't be read
        let bare: Vec<&str> = words.iter().map(|w| w.trim_matches(['"', '\'', '\\'])).collect();
        let behind = before_command(&bare).filter(|at| *at > 0).is_some_and(|at| {
            let front = bare[..at].iter().any(|w| !matches!(*w, "command" | "time") && !w.starts_with('-') && !is_assignment(w));
            words.get(at).is_some_and(|w| w.trim_start_matches('\\').contains(['"', '\'', '\\', '$'])) || (folder_change(&bare).is_some() && (front || bare[at] == "popd"))
        });
        (behind && false)
            || matches!(first, "builtin" | "popd" | "source" | "." | "chroot")
            || (matches!(first, "env" | "sudo" | "doas") && words.iter().skip(1).any(chdir_flag))
    })
}

/// `NAME=value`: a variable set before the command word.
fn is_assignment(w: &str) -> bool {
    w.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()) && !name.starts_with(|c: char| c.is_ascii_digit())
    })
}

/// Whether a `'` or `"` is still open at the end of `text` (a backslash escapes outside `'…'`).
fn open_quote(text: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), _) => {}
            (_, '\\') => {
                chars.next();
            }
            (Some(q), c) if c == q => quote = None,
            (None, '\'' | '"') => quote = Some(c),
            _ => {}
        }
    }
    quote.is_some()
}

/// Whether a program is written under its [`plain_name`].
fn is_plain(name: &str) -> bool {
    plain_name(name) == name
}

/// How many words a wrapper that runs the rest of the line takes (itself, its flags and their
/// values, and `timeout`'s duration), or `None` when `w` isn't one: `timeout 60 git push`,
/// `nice -n 10 …`, `sudo -u deploy …`, `watch -n1 '…'`, `eval '…'`.
fn wrapper_len(w: &str, rest: &[String]) -> Option<usize> {
    let name = plain_name(w);
    let w = name.as_str();
    // Flags that take the next word as their value
    let takes: &[&str] = match w {
        "sudo" => &["-u", "-g", "-h", "-p", "-C", "-U", "-r", "-t", "-D", "--user", "--group", "--host", "--prompt", "--chdir"],
        "doas" => &["-u", "-C"],
        "env" => &["-u", "-C", "-S", "--unset", "--chdir", "--split-string"],
        "timeout" => &["-s", "-k", "--signal", "--kill-after"],
        "nice" => &["-n", "--adjustment"],
        "ionice" => &["-c", "-n", "-t", "--class", "--classdata"],
        "stdbuf" => &["-i", "-o", "-e", "--input", "--output", "--error"],
        "watch" => &["-n", "-q", "--interval", "--equexit"],
        "xargs" => &["-I", "-i", "-n", "-P", "-L", "-l", "-d", "-E", "-e", "-a", "-s", "--max-args", "--max-procs", "--max-lines", "--delimiter", "--arg-file", "--max-chars", "--replace"],
        "npx" | "pnpx" | "bunx" => &["-p", "--package", "-c", "--call"],
        "exec" => &["-a"],
        "time" => &["-f", "-o", "--format", "--output"],
        "setsid" | "nohup" | "command" | "eval" => &[],
        _ => return None,
    };
    let mut n = 1;
    while let Some(x) = rest.get(n - 1) {
        if !x.starts_with('-') || x == "-" {
            break;
        }
        n += if takes.contains(&x.as_str()) { 2 } else { 1 };
        if x == "--" {
            break;
        }
    }
    // `timeout [flags] DURATION command`
    if w == "timeout" && rest.get(n - 1).is_some_and(|d| d.starts_with(|c: char| c.is_ascii_digit() || c == '.')) {
        n += 1;
    }
    Some(n)
}

/// The first word that isn't a flag or a flag's value.
pub(crate) fn first_operand<'a>(a: &[&'a str], takes: &[&str]) -> Option<&'a str> {
    let mut i = 0;
    while let Some(x) = a.get(i) {
        if takes.contains(x) {
            i += 2;
        } else if x.starts_with('-') || x.starts_with('+') {
            i += 1;
        } else {
            return Some(x);
        }
    }
    None
}

/// The branch `git checkout`/`git switch` leaves checked out: `Some(Some(b))` when that's
/// certain, `Some(None)` when it can't be told (a bare `git push` then counts as protected), and
/// `None` when the command doesn't change branches. `git checkout x` may restore a file `x`, so it
/// only counts as a switch to `x` when `x` is protected; otherwise the branch becomes unknown.
pub(crate) fn git_switches_to(a: &[&str], ctx: &DevCtx) -> Option<Option<String>> {
    let mut i = 0;
    while i < a.len() && a[i].starts_with('-') {
        i += if matches!(a[i], "-C" | "-c" | "--git-dir" | "--work-tree") { 2 } else { 1 };
    }
    let sub = *a.get(i)?;
    if sub != "checkout" && sub != "switch" {
        return None;
    }
    let args = &a[i + 1..];
    let create: &[&str] = if sub == "checkout" { &["-b", "-B", "--orphan"] } else { &["-c", "-C", "--create", "--force-create", "--orphan"] };
    let mut pos: Vec<&str> = Vec::new();
    let mut j = 0;
    while let Some(x) = args.get(j) {
        if create.contains(x) {
            return Some(args.get(j + 1).map(|b| b.to_string()));
        }
        match *x {
            "--" => return Some(if sub == "checkout" { ctx.head_branch.clone() } else { None }),
            "--detach" | "-d" if sub == "switch" || *x == "--detach" => return Some(None),
            "-" => return Some(None),
            _ if x.starts_with('-') => {}
            _ => pos.push(x),
        }
        j += 1;
    }
    match (sub, pos.as_slice()) {
        // `git checkout`, `git switch` alone change nothing
        (_, []) => None,
        ("switch", [b, ..]) => Some(Some(b.to_string())),
        // `git checkout .` restores files
        ("checkout", ["."]) => None,
        ("checkout", [b]) if ctx.is_protected(b) => Some(Some(b.to_string())),
        // `git checkout x` (a branch or a file) or `git checkout ref -- paths`
        _ => Some(None),
    }
}

/// Database clients whose arguments may hold SQL.
const DB_CLIENTS: &[&str] = &["sqlite3", "sqlite", "psql", "mysql", "mariadb", "mongosh", "mongo", "redis-cli", "d1", "turso", "pgcli", "duckdb"];

/// `RAILS_ENV=production`, `NODE_ENV=production`, `DATABASE_URL=postgres://db.example.com/…`.
fn prod_env(assign: &str) -> bool {
    let Some((k, v)) = assign.split_once('=') else { return false };
    let v = v.trim_matches(|c| c == '\'' || c == '"').to_lowercase();
    let k = k.to_uppercase();
    if k.ends_with("_ENV") || k == "ENV" || k == "ENVIRONMENT" || k == "STAGE" {
        return matches!(v.as_str(), "production" | "prod" | "live");
    }
    if k.ends_with("DATABASE_URL") || k.ends_with("DB_URL") {
        return remote_url(&v);
    }
    false
}

/// A database URL that isn't on this machine.
fn remote_url(v: &str) -> bool {
    match url::Url::parse(v) {
        // A file database is on this machine
        Ok(u) if matches!(u.scheme(), "sqlite" | "file" | "sqlite3" | "duckdb") => false,
        Ok(u) => match u.host_str() {
            Some(h) => !matches!(h, "localhost" | "127.0.0.1" | "::1" | "[::1]" | "0.0.0.0") && !h.ends_with(".local"),
            None => false,
        },
        Err(_) => false,
    }
}

/// Records `NAME=value` in `vars` (a later one wins). A value that names a variable kwant can't
/// tell, or runs a command, makes the name unknown.
fn set_var(vars: &mut Vec<(String, Option<String>)>, assign: &str) {
    let Some((name, value)) = assign.split_once('=') else { return };
    if !var_name(name) {
        return;
    }
    let value = value.trim_matches(|c| c == '\'' || c == '"');
    let known = if value.contains("$(") || value.contains('`') { None } else { expand(value, vars) };
    vars.retain(|(n, _)| n != name);
    vars.push((name.to_string(), known));
}

fn var_name(name: &str) -> bool {
    let mut cs = name.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `text` with `$NAME` and `${NAME}` replaced from `vars`, or `None` when one can't be told.
fn expand(text: &str, vars: &[(String, Option<String>)]) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (name, used) = match after.strip_prefix('{') {
            Some(b) => {
                let end = b.find('}')?;
                (&b[..end], end + 2)
            }
            None => {
                let end = after.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(after.len());
                (&after[..end], end)
            }
        };
        if !var_name(name) {
            return None;
        }
        out.push_str(vars.iter().rev().find(|(n, _)| n == name)?.1.as_deref()?);
        rest = &after[used..];
    }
    out.push_str(rest);
    Some(out)
}

/// The ssh target as Where shows it: `$R` resolved from the command's own `R=…`, or, when it
/// can't be, a sentence that says so (never a bare `$R`).
fn where_host(host: &str, vars: &[(String, Option<String>)]) -> String {
    if !host.contains('$') {
        return host.to_string();
    }
    match expand(host, vars) {
        Some(h) if !h.trim().is_empty() => h,
        _ => format!("a server named by {host} in the command"),
    }
}

/// `ssh [options] [user@]host [command…]` → the target as written and the command words.
fn ssh_target<'a>(args: &[&'a str]) -> Option<(String, Vec<&'a str>)> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        if a.starts_with('-') {
            // Options that take a value
            let takes = matches!(a, "-p" | "-i" | "-l" | "-o" | "-F" | "-J" | "-L" | "-R" | "-D" | "-b" | "-c" | "-E" | "-e" | "-m" | "-O" | "-S" | "-W" | "-w" | "-B" | "-Q");
            i += if takes { 2 } else { 1 };
            continue;
        }
        return Some((a.to_string(), args[i + 1..].to_vec()));
    }
    None
}

/// A script file by its name: `./deploy.sh`, `scripts/release-prod.sh`.
fn script_reason(script: &str, ctx: &DevCtx) -> Option<Floor> {
    let name = script.rsplit('/').next().unwrap_or(script).to_lowercase();
    let ws = words(&name);
    ws.iter().any(|w| SHIP_WORDS.contains(&w.as_str())).then(|| ctx.deploy(format!("This command runs {script}, a deploy script")))
}

fn has(args: &[&str], x: &str) -> bool {
    args.contains(&x)
}

/// Positional arguments (not starting with `-`).
fn positional<'a>(args: &[&'a str]) -> Vec<&'a str> {
    args.iter().copied().filter(|a| !a.starts_with('-')).collect()
}

/// `vars`: the command's own `NAME=value` assignments, so Where can name the server (see
/// [`where_host`]).
fn program_reason(program: &str, a: &[&str], ctx: &DevCtx, env_prod: bool, over_ssh: bool, vars: &[(String, Option<String>)]) -> Option<Floor> {
    let pos = positional(a);
    let sub = pos.first().copied().unwrap_or("");
    let sub2 = pos.get(1).copied().unwrap_or("");
    let destroy = |why: String| Floor::new(FloorKind::Destructive, why).row("Data", "Can't be undone without a backup.");
    // A script run by path
    if program.ends_with(".sh") || program.ends_with(".py") || program.ends_with(".rb") || program.ends_with(".js") {
        return script_reason(program, ctx);
    }
    // A script run by an interpreter is read by its name too: `python release.py`, `node deploy.js`
    if let Some(f) = interpreter_script(program, a).and_then(|s| script_reason(s, ctx)) {
        return Some(f);
    }
    // A PHP deploy tool run by php: `php vendor/bin/dep deploy`, `php phploy.phar`
    if program == "php" {
        if let Some(i) = first_operand(a, &["-d", "-c", "-z"]).and_then(|s| a.iter().position(|x| *x == s)) {
            let name = a[i].rsplit('/').next().unwrap_or(a[i]).to_lowercase();
            if DEPLOYER.contains(&name.as_str()) || PHPLOY.contains(&name.as_str()) {
                return program_reason(&name, &a[i + 1..], ctx, env_prod, over_ssh, vars);
            }
        }
    }
    match program {
        "git" => git_reason(a, ctx, vars),
        "git-ftp" => git_ftp_reason("git-ftp", a, ctx, vars),
        p if PHPLOY.contains(&p) => phploy_reason(a, ctx, vars),
        p if DEPLOYER.contains(&p) => deployer_reason(a, ctx, vars),
        "scp" | "rsync" => copy_reason(program, a, ctx, vars),
        "ncftpput" => ncftpput_reason(a, ctx, vars),
        "curl" => curl_reason(a, ctx, vars),
        "gh" => match (sub, sub2) {
            ("pr", "merge") => Some(
                Floor::new(FloorKind::PushMain, "gh pr merge lands a PR on its base branch").row("What changes", "The PR's commits land on the base branch."),
            ),
            ("workflow", "run") => {
                let name = pos.get(2).copied().unwrap_or("");
                ship_name(name).then(|| ctx.deploy(format!("gh workflow run starts the {name} workflow")))
            }
            ("release", "create") => Some(ctx.deploy("gh release create makes a release, which can start a deploy".into())),
            ("release", "delete") | ("repo", "delete") => Some(destroy(format!("gh {sub} delete removes the {sub} from GitHub"))),
            _ => None,
        },
        "fly" | "flyctl" => {
            let app = flag_value(a, &["-a", "--app"]);
            let f = match (sub, sub2) {
                ("deploy", _) | ("releases", "rollback") => Some(ctx.deploy(format!("{program} deploy ships the app"))),
                ("apps", "destroy") | ("volumes", "destroy") | ("volumes", "delete") | ("destroy", _) | ("postgres", "destroy") => {
                    let what = match sub {
                        "volumes" => "a volume",
                        "postgres" => "a Postgres cluster",
                        _ => "the app",
                    };
                    let cmd = [program, sub, sub2].iter().filter(|w| !w.is_empty()).copied().collect::<Vec<_>>().join(" ");
                    Some(destroy(format!("{cmd} deletes {what}")))
                }
                ("machine", "destroy") | ("machines", "destroy") => Some(destroy(format!("{program} {sub} destroy removes a machine"))),
                ("secrets", "set") | ("secrets", "unset") => Some(Floor::new(FloorKind::Deploy, format!("{program} secrets {sub2} restarts the app"))),
                _ => None,
            }?;
            Some(match app {
                Some(app) => f.row("Where", format!("Fly app {app}")),
                None => f,
            })
        }
        "wrangler" => {
            let pages = sub == "pages";
            match (sub, sub2) {
                ("deploy", _) | ("publish", _) | ("pages", "deploy") | ("pages", "publish") | ("versions", "deploy") | ("rollback", _) => {
                    // A Pages site holds no data; a Worker might (D1, KV, R2)
                    let mut c = ctx.clone();
                    if pages {
                        c.deploy_hint = Some("cloudflare_pages".into());
                    }
                    Some(c.deploy(format!("wrangler {sub} ships to Cloudflare")))
                }
                ("d1", "execute") => {
                    let sql = flag_value(a, &["--command"]).unwrap_or("");
                    destructive_sql(sql).map(|w| destroy(format!("wrangler d1 execute runs {w}")))
                }
                ("d1", "delete") | ("r2", _) | ("kv", _) | ("delete", _) => {
                    let removes = sub == "delete" || sub2 == "delete" || a.iter().any(|x| *x == "delete" || *x == "rm");
                    removes.then(|| destroy(format!("wrangler {sub} {sub2} deletes data on Cloudflare")))
                }
                _ => None,
            }
        }
        "docker" | "docker-compose" | "podman" => docker_reason(program, a, ctx, over_ssh),
        "kubectl" | "oc" => match sub {
            "apply" | "rollout" | "set" | "replace" | "patch" | "scale" | "create" => Some(ctx.deploy(format!("{program} {sub} changes the cluster"))),
            "delete" | "drain" => Some(destroy(format!("{program} {sub} removes resources from the cluster"))),
            _ => None,
        },
        "helm" => match sub {
            "install" | "upgrade" | "rollback" => Some(ctx.deploy(format!("helm {sub} changes the cluster"))),
            "uninstall" | "delete" => Some(destroy("helm uninstall removes a release".into())),
            _ => None,
        },
        "terraform" | "tofu" | "terragrunt" => match sub {
            "apply" => Some(if has(a, "-destroy") { destroy(format!("{program} apply -destroy removes infrastructure")) } else { ctx.deploy(format!("{program} apply changes infrastructure")) }),
            "destroy" => Some(destroy(format!("{program} destroy removes infrastructure"))),
            _ => None,
        },
        "pulumi" => match sub {
            "up" | "update" => Some(ctx.deploy("pulumi up changes infrastructure".into())),
            "destroy" => Some(destroy("pulumi destroy removes infrastructure".into())),
            _ => None,
        },
        "vercel" => (has(a, "--prod") || sub == "promote" || sub == "rollback" || (sub == "deploy" && has(a, "--prod"))).then(|| ctx.deploy("vercel ships the app to production".into())),
        "netlify" => (sub == "deploy" && has(a, "--prod")).then(|| ctx.deploy("netlify deploy --prod ships the site".into())),
        "firebase" => (sub == "deploy").then(|| ctx.deploy("firebase deploy ships the project".into())),
        "railway" => (sub == "up" || sub == "redeploy").then(|| ctx.deploy(format!("railway {sub} ships the app"))),
        "kamal" | "cap" | "mina" => (a.contains(&"deploy") || sub == "rollback").then(|| ctx.deploy(format!("{program} deploy ships the app"))),
        "serverless" | "sls" | "sst" | "cdk" | "amplify" | "eb" | "zappa" => (a.contains(&"deploy") || a.contains(&"publish")).then(|| ctx.deploy(format!("{program} deploy ships the app"))),
        "heroku" => match sub {
            "releases:rollback" | "container:release" | "restart" => Some(ctx.deploy(format!("heroku {sub} changes the running app"))),
            "pg:reset" | "apps:destroy" | "destroy" => Some(destroy(format!("heroku {sub} deletes data"))),
            _ => None,
        },
        "gcloud" => (a.contains(&"deploy")).then(|| ctx.deploy("gcloud … deploy ships the service".into())),
        "aws" => {
            if a.contains(&"deploy") || a.contains(&"update-service") || a.contains(&"update-function-code") {
                Some(ctx.deploy("aws … changes a running service".into()))
            } else if (sub == "s3" && (sub2 == "rb" || (sub2 == "rm" && has(a, "--recursive")))) || a.iter().any(|x| x.starts_with("delete-") || x.starts_with("terminate-")) {
                Some(destroy("This aws command deletes resources or data".into()))
            } else {
                None
            }
        }
        "gsutil" => ((sub == "rm" && (has(a, "-r") || has(a, "-rf"))) || sub == "rb").then(|| destroy("gsutil deletes a bucket or its objects".into())),
        "make" | "just" | "task" | "mage" | "rake" => pos.iter().find(|t| ship_name(t)).map(|t| ctx.deploy(format!("{program} {t} runs a deploy step"))),
        "npm" | "yarn" | "pnpm" | "bun" => {
            let script = if sub == "run" || sub == "run-script" { sub2 } else { sub };
            ship_name(script).then(|| ctx.deploy(format!("{program} runs the {script} script")))
        }
        "truncate" => a.iter().any(|x| is_db_file(x)).then(|| destroy("truncate empties a database file".into())),
        "dd" => a.iter().any(|x| x.starts_with("of=/dev/")).then(|| destroy("dd writes over a disk".into())),
        p if p.starts_with("mkfs") => Some(destroy(format!("{p} formats a disk"))),
        "dropdb" | "dropuser" => Some(destroy(format!("{program} deletes a database"))),
        "redis-cli" => a.iter().any(|x| x.eq_ignore_ascii_case("flushall") || x.eq_ignore_ascii_case("flushdb")).then(|| destroy("redis-cli empties the store".into())),
        // Migrations run against production
        _ if migrate_cmd(program, a) => (env_prod || a.iter().any(|x| is_prod_flag(x) || prod_env(x)) || flag_value(a, &["--settings"]).is_some_and(prod_settings))
            .then(|| Floor::new(FloorKind::DeployMigration, format!("{program} migrates a production database")).row("Database", "This command changes it on production.")),
        _ => None,
    }
}

/// The script `python|node|ruby [flags] script.py …` runs (`python -m pkg` runs `pkg`); `None`
/// for `-c`/`-e` code or another program.
pub(crate) fn interpreter_script<'a>(program: &str, a: &[&'a str]) -> Option<&'a str> {
    let (takes, code): (&[&str], &[&str]) = if program.starts_with("python") && !program.contains('-') {
        (&["-W", "-X", "-Q"], &["-c"])
    } else if matches!(program, "node" | "nodejs") {
        (&["-r", "--require", "--import", "--loader", "--experimental-loader", "--env-file", "--conditions", "-C"], &["-e", "--eval", "-p", "--print"])
    } else if program == "ruby" {
        (&["-r", "-I", "-C", "-E", "--encoding"], &["-e"])
    } else {
        return None;
    };
    let mut i = 0;
    while let Some(x) = a.get(i) {
        if code.contains(x) {
            return None;
        }
        if *x == "-m" {
            return a.get(i + 1).copied();
        }
        if takes.contains(x) {
            i += 2;
        } else if x.starts_with('-') {
            i += 1;
        } else {
            return Some(x);
        }
    }
    None
}

/// A Django settings module for production: `app.settings.prod`, `settings_production`.
fn prod_settings(v: &str) -> bool {
    let last = v.rsplit(['.', '_', '-']).next().unwrap_or("").to_lowercase();
    matches!(last.as_str(), "prod" | "production" | "live")
}

fn ship_name(name: &str) -> bool {
    let ws = words(name);
    ws.iter().any(|w| SHIP_WORDS.contains(&w.as_str()))
}

fn flag_value<'a>(a: &[&'a str], names: &[&str]) -> Option<&'a str> {
    for (i, x) in a.iter().enumerate() {
        for n in names {
            if x == n {
                return a.get(i + 1).copied();
            }
            if let Some(v) = x.strip_prefix(&format!("{n}=")) {
                return Some(v);
            }
        }
    }
    None
}

fn is_prod_flag(x: &str) -> bool {
    let l = x.to_lowercase();
    matches!(l.as_str(), "--prod" | "--production" | "production" | "prod" | "-e=production" | "--env=production" | "--env=prod" | "--environment=production")
        || remote_url(&l)
}

fn migrate_cmd(program: &str, a: &[&str]) -> bool {
    let joined = a.join(" ").to_lowercase();
    match program {
        "sqlx" | "diesel" | "refinery" | "goose" | "migrate" | "dbmate" | "flyway" | "liquibase" | "atlas" => joined.contains("migrat") || joined.contains("up") || joined.contains("apply"),
        "rails" | "rake" | "bin/rails" => joined.contains("db:migrate") || joined.contains("db:schema:load"),
        "prisma" => joined.contains("migrate deploy") || joined.contains("db push"),
        "alembic" => joined.contains("upgrade") || joined.contains("downgrade"),
        "knex" => joined.contains("migrate:"),
        "python" | "python3" => joined.contains("manage.py migrate"),
        "php" => joined.contains("artisan migrate"),
        _ => false,
    }
}

fn is_db_file(x: &str) -> bool {
    let l = x.to_lowercase();
    l.ends_with(".db") || l.ends_with(".sqlite") || l.ends_with(".sqlite3") || l.ends_with(".db-wal")
}

/// `rm -r` of a place that holds data, or of a database file. `place` is the bot's work folders
/// and whether the command can be trusted to delete just the paths it names, on this computer;
/// `None` when it runs elsewhere or can't be read. Without that, only the words of a path count.
fn rm_reason(program: &str, a: &[&str], place: Option<(&WorkFolders, bool)>) -> Option<Floor> {
    let recursive = a.iter().any(|x| {
        x.starts_with('-') && !x.starts_with("--") && (x.contains('r') || x.contains('R')) || *x == "--recursive"
    });
    let targets = positional(a);
    let destroy = |what: &str| Some(Floor::new(FloorKind::Destructive, format!("{program} deletes {what}")).row("Data", "Can't be undone without a backup."));
    // In the bot's space a database file asks, also where the space is itself under /tmp
    let test_file = |t: &str| {
        place.is_some_and(|(work, sure)| {
            sure && plain_parts(t).is_some_and(|p| tmp_depth(&p).is_some_and(|n| !work.in_space(&p) && !linked(&p, n)))
        })
    };
    if let Some(t) = targets.iter().find(|t| is_db_file(t) && !test_file(t)) {
        return destroy(&format!("the database file {t}"));
    }
    if !recursive && program == "rm" {
        return None;
    }
    for t in &targets {
        let t = t.trim_end_matches('/');
        if matches!(t, "" | "/" | "/*" | "~" | "~/*" | "$HOME" | "${HOME}" | "*" | "./*" | "." | "..") {
            return destroy(&format!("everything in {}", if t.is_empty() { "/" } else { t }));
        }
        if let Some((work, _)) = place {
            if plain_parts(t.strip_suffix("/*").unwrap_or(t)).is_some_and(|p| work.whole(&p)) {
                return destroy(&format!("everything in {t}"));
            }
        }
        if looks_like_data(t, place) || place.is_some_and(|(work, _)| link_to_data(t, work)) {
            return destroy(&format!("{t}, which looks like data"));
        }
    }
    None
}

/// Whether the words of a path say it holds data. Inside a work folder only the part below that
/// folder counts, when nothing on the way there is a link.
fn looks_like_data(t: &str, place: Option<(&WorkFolders, bool)>) -> bool {
    let plain = plain_parts(t);
    let inside = place.zip(plain.as_deref()).and_then(|((work, sure), p)| {
        let rest = work.inside(p)?;
        (sure && !linked(p, p.len() - rest.len())).then(|| rest.join("/"))
    });
    let own = inside.is_some() || !t.starts_with('/') || place.zip(plain.as_deref()).is_some_and(|((work, _), p)| below(p, &work.folder).is_some());
    let text = inside.as_deref().unwrap_or(t);
    words(text).iter().any(|w| DATA_WORDS.contains(&w.as_str())) && !throwaway(text, own)
}

/// Installed packages, build output, or a path below `/tmp`: made again, not missed. `own`: the
/// path is relative or in the bot's folder, where a `target` is a build's.
fn throwaway(t: &str, own: bool) -> bool {
    let parts: Vec<&str> = t.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if parts.contains(&"..") {
        return false;
    }
    let build = parts.iter().enumerate().any(|(i, p)| {
        *p == "target" && (matches!(parts.get(i + 1), Some(&"debug" | &"release")) || (own && (i == 0 || i + 1 == parts.len())))
    });
    build || parts.contains(&"node_modules") || (t.starts_with('/') && tmp_depth(&parts).is_some())
}

/// How many parts of a path are the temporary folder's own, when the path is below it.
fn tmp_depth(parts: &[&str]) -> Option<usize> {
    match parts {
        ["tmp", _, ..] => Some(1),
        ["private", "tmp", _, ..] => Some(2),
        _ => None,
    }
}

/// The parts of an absolute path with nothing in it for the shell to expand and no `..`.
fn plain_parts(t: &str) -> Option<Vec<&str>> {
    if !t.starts_with('/') || t.contains(['$', '~', '*', '?', '[', '{', '`', '\\']) {
        return None;
    }
    let parts: Vec<&str> = t.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    (!parts.contains(&"..")).then_some(parts)
}

/// Whether anything on the path after its first `known` parts is a link on this computer, or
/// can't be looked at. A part that isn't there yet is no link.
fn linked(parts: &[&str], known: usize) -> bool {
    let at = |n: usize| PathBuf::from(format!("/{}", parts[..n].join("/")));
    // `/tmp` itself may only be a link to `/private/tmp`, as on a Mac
    let moved = tmp_depth(parts) == Some(known) && at(known).canonicalize().is_ok_and(|real| real != Path::new("/tmp") && real != Path::new("/private/tmp"));
    moved
        || (known + 1..=parts.len()).any(|n| match at(n).symlink_metadata() {
            Ok(m) => m.file_type().is_symlink(),
            Err(e) => !matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory),
        })
}

/// Whether a path in `/tmp` or a work folder goes through a link to something that looks like
/// data, or to somewhere that can't be told.
fn link_to_data(t: &str, work: &WorkFolders) -> bool {
    let Some(parts) = plain_parts(t) else { return false };
    let Some(known) = work.inside(&parts).map(|rest| parts.len() - rest.len()).or_else(|| tmp_depth(&parts)) else { return false };
    if !linked(&parts, known) {
        return false;
    }
    let real = PathBuf::from(format!("/{}", parts.join("/"))).canonicalize();
    match real.as_ref().ok().and_then(|r| r.to_str()) {
        Some(real) => is_db_file(real) || plain_parts(real).is_none_or(|p| work.whole(&p)) || looks_like_data(real, Some((work, true))),
        None => true,
    }
}

/// The words after `program` in the command that starts at `at`, read as the shell reads them,
/// and whether that is all of it: a `(` or a backtick right after it can add to its last path.
/// `None` when it can't be read (a quote that never closes, another command word).
fn delete_words(command: &str, at: usize, program: &str) -> Option<(Vec<String>, bool)> {
    let text = &command[at..];
    let end = command_end(text)?;
    let words = command_words(&text[..end]);
    let i = command_word(&words)?;
    let name = plain_name(words[i].rsplit('/').next().unwrap_or(""));
    (name == program).then(|| (words[i + 1..].to_vec(), !text[end..].starts_with(['(', '`'])))
}

/// All the words of one command: `shell_words` stops at the `&` of a `2>&1` and the `|` of a `>|`.
fn command_words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut from = 0;
    while from < text.len() {
        let (more, n) = shell_words(&text[from..]);
        words.extend(more.into_iter().filter(|w| !w.is_empty()));
        from += n + 1;
    }
    words
}

/// Whether a word as written has a `\` right before a letter or digit, as in `C:\app` or
/// `data\uploads`. Bash needs none there, and dropping it joins two names into one.
fn windows_path(word: &str) -> bool {
    word.split('\\').skip(1).any(|part| part.starts_with(char::is_alphanumeric))
}

/// Where the first command in `text` ends: a separator outside quotes that isn't escaped or part
/// of a redirection (`2>&1`, `&>log`, `>|file`). `None` when a quote stays open.
fn command_end(text: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut last = ' ';
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        match (quote, c) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), _) => {}
            (_, '\\') => {
                it.next();
            }
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '&') if matches!(last, '>' | '<') || it.peek().is_some_and(|(_, n)| *n == '>') => {}
            (None, '|') if last == '>' => {}
            (None, ';' | '&' | '|' | '\n' | '(' | ')' | '`') => return Some(i),
            _ => {}
        }
        last = c;
    }
    quote.is_none().then_some(text.len())
}

/// The index of the word that names the program, after assignments and wrappers.
fn command_word(words: &[String]) -> Option<usize> {
    let mut i = 0;
    while let Some(w) = words.get(i) {
        if w.contains('=') && !w.starts_with('-') {
            i += 1;
        } else if let Some(n) = wrapper_len(w, &words[i + 1..]) {
            i += n;
        } else {
            return Some(i);
        }
    }
    None
}

/// Whether nothing in the command can make a path in it mean something else than it does on this
/// computer now: no other machine or container, no link or mount, no file moved to a new name, no
/// paths added by `xargs`, and no command word that can't be read.
pub(crate) fn only_here(command: &str) -> bool {
    const NOT_HERE: &[&str] = &[
        "ssh", "sshpass", "autossh", "mosh", "plink", "docker", "docker-compose", "podman", "nerdctl", "kubectl", "oc", "lxc", "incus", "multipass",
        "vagrant", "limactl", "lima", "colima", "orb", "machinectl", "systemd-nspawn", "nsenter", "unshare", "chroot", "su", "runuser", "wsl", "adb",
        "fly", "flyctl", "gcloud", "heroku", "railway", "aws", "ln", "link", "symlink", "mount", "bindfs", "mv", "rename", "xargs", "parallel",
    ];
    let odd = |w: &str| NOT_HERE.contains(&w.rsplit('/').next().unwrap_or(w).to_lowercase().as_str());
    if command.split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_'))).any(odd) {
        return false;
    }
    let mut from = 0;
    while from < command.len() {
        let Some(end) = command_end(&command[from..]) else { return false };
        let words = command_words(&command[from..from + end]);
        // The same names spelled with quotes in them, and a command from a variable
        if words.iter().any(|w| odd(w)) || command_word(&words).is_some_and(|i| words[i].contains('$')) {
            return false;
        }
        from += end + 1;
    }
    true
}

/// `over_ssh`: run on another machine through `ssh`.
fn docker_reason(program: &str, a: &[&str], ctx: &DevCtx, over_ssh: bool) -> Option<Floor> {
    // docker's and compose's options that take a value: `--context prod`, `-f compose.prod.yml`
    const TAKES: &[&str] = &[
        "-H", "--host", "--context", "-c", "--config", "-l", "--log-level", "-f", "--file", "-p", "--project-name", "--profile", "--env-file",
        "--project-directory", "--ansi",
    ];
    let mut pos: Vec<&str> = Vec::new();
    let mut k = 0;
    while let Some(x) = a.get(k) {
        if TAKES.contains(x) {
            k += 2;
            continue;
        }
        if !x.starts_with('-') {
            pos.push(x);
        }
        k += 1;
    }
    let compose = program == "docker-compose" || pos.first() == Some(&"compose");
    let cmd: Vec<&str> = if compose && program != "docker-compose" { pos[1..].to_vec() } else { pos.clone() };
    let sub = cmd.first().copied().unwrap_or("");
    let destroy = |why: String| Floor::new(FloorKind::Destructive, why).row("Data", "Can't be undone without a backup.");
    let remote = flag_value(a, &["-H", "--host", "--context", "-c"]);
    let f = if compose {
        match sub {
            "down" if has(a, "-v") || has(a, "--volumes") => Some(destroy("docker compose down -v deletes the volumes".into())),
            // On a laptop compose is local dev: it ships only where the space deploys with Docker,
            // on another host (`-H`, `--context`) or over ssh (plan §3). down, stop, pull, rm and
            // create don't ship anything.
            "up" | "restart" if ctx.deploy_hint.as_deref() == Some("docker") || remote.is_some() || over_ssh => {
                Some(ctx.deploy(format!("docker compose {sub} changes running containers")).row("Downtime", "While the containers restart."))
            }
            _ => None,
        }
    } else {
        match (sub, cmd.get(1).copied().unwrap_or("")) {
            ("volume", "rm") | ("volume", "prune") => Some(destroy(format!("{program} volume {} deletes volumes", cmd[1]))),
            ("system", "prune") if has(a, "--volumes") => Some(destroy(format!("{program} system prune --volumes deletes volumes"))),
            ("rm", _) if has(a, "-v") || has(a, "--volumes") || has(a, "-fv") || has(a, "-vf") => Some(destroy(format!("{program} rm -v deletes a container's volumes"))),
            ("stack", "deploy") | ("service", "update") | ("service", "create") | ("service", "rollback") => Some(ctx.deploy(format!("{program} {sub} {} changes the swarm", cmd[1]))),
            ("stack", "rm") | ("service", "rm") => Some(destroy(format!("{program} {sub} rm removes it from the swarm"))),
            // Replacing a running container: rm -f, then run with a name or a restart policy
            ("run", _) if (flag_value(a, &["--name"]).is_some() && (flag_value(a, &["--restart"]).is_some() || has(a, "-d"))) || remote.is_some() => {
                Some(ctx.deploy(format!("{program} run starts a long-running container")).row("Downtime", "While the container restarts."))
            }
            ("rm", _) | ("stop", _) | ("restart", _) | ("kill", _) if remote.is_some() || has(a, "-f") || sub == "restart" => {
                Some(ctx.deploy(format!("{program} {sub} stops or replaces a running container")).row("Downtime", "While the container restarts."))
            }
            _ => None,
        }
    }?;
    Some(match remote {
        Some(r) => f.row("Where", r.to_string()),
        None => f,
    })
}

/// git's options before its subcommand that take the next word as their value.
pub(crate) const GIT_TAKES: &[&str] = &["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--config-env", "--attr-source"];

/// Where a shell command is cut into segments, quoted or not.
const CUTS: [char; 7] = [';', '&', '|', '\n', '(', ')', '`'];

/// The step `text` starts with, up to the next of [`CUTS`]. The `&` of a copied stream (`2>&1`,
/// `>&2`, `2>&-`) is no cut: the redirect is left out, and the words after it still belong to the
/// step, as in the shell.
pub(crate) fn rest_of_step(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let Some(i) = rest.find(CUTS) else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..i]);
        let Some(len) = rest[i..].strip_prefix('&').filter(|_| out.ends_with(['>', '<'])).and_then(copied_stream) else { return out };
        // `2>`: the number goes with it when it is a word of its own, not in `main2>&1`
        let to = out.trim_end_matches(['>', '<']).len();
        let word = out[..to].trim_end_matches(|c: char| c.is_ascii_digit());
        out.truncate(if word.is_empty() || word.ends_with(char::is_whitespace) { word.len() } else { to });
        rest = &rest[i + 1 + len..];
    }
}

/// The length of the stream a redirect copies (`1` of `2>&1`), when `text` starts with one.
pub(crate) fn copied_stream(text: &str) -> Option<usize> {
    let len = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit() || c == '-').len();
    let ends = text[len..].chars().next().is_none_or(|c| c.is_whitespace() || CUTS.contains(&c) || matches!(c, '"' | '\''));
    (len > 0 && ends).then_some(len)
}

/// The program a word names, as it is written (`"git`, `\git`, `/usr/bin/git`); [`plain_name`] says what it is judged by.
fn word_name(word: &str) -> &str {
    word.trim_matches(['\'', '"']).trim_start_matches('\\').rsplit('/').next().unwrap_or_default()
}

/// A folder in quotes that means itself to the shell: letters, digits, spaces and `-_./@+` only.
pub(crate) fn plain_folder(path: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '/' | '@' | '+');
    !path.trim().is_empty() && !path.starts_with('-') && path.chars().all(plain)
}

/// Whether `text` has the word `push` in it.
pub(crate) fn says_push(text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_')).any(|w| w == "push")
}

/// The options between `git` and its subcommand, a quoted value read whole ([`git_options`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct GitOptions {
    pub words: Vec<String>,
    /// Where the subcommand starts in the text.
    pub rest: usize,
    /// A value has a space in it, or is empty: a split on spaces reads it another way.
    pub spaced: bool,
    /// A `-C` folder kwant can't read whole (`"my $APP"`, `"a & b"`).
    pub odd_folder: bool,
    /// A quote left open, or an escaped space or quote: where the options end can't be told.
    pub unsure: bool,
}

/// Reads git's options from `text`, what follows the word `git` to the end of the command.
pub(crate) fn git_options(text: &str) -> GitOptions {
    let mut o = GitOptions::default();
    let mut takes: Option<bool> = None; // the last word takes a value (true: `-C`'s folder)
    loop {
        let at = o.rest + (text[o.rest..].len() - text[o.rest..].trim_start_matches([' ', '\t']).len());
        let (len, open, escape) = git_word(&text[at..]);
        let raw = &text[at..at + len];
        let bare = raw.trim_matches(['\'', '"']);
        if len == 0 || (takes.is_none() && !bare.starts_with('-')) {
            o.rest = at;
            return o;
        }
        if open || escape {
            o.rest = at;
            o.unsure = true;
            return o;
        }
        o.rest = at + len;
        o.spaced |= raw.contains(char::is_whitespace) || bare.is_empty();
        if takes == Some(true) {
            let quoted = ['"', '\''].iter().find_map(|q| raw.strip_prefix(*q)?.strip_suffix(*q));
            let inner = quoted.unwrap_or(raw);
            o.odd_folder |= inner.is_empty() || inner.contains(['"', '\'']) || (inner.contains(char::is_whitespace) && !(quoted.is_some() && plain_folder(inner)));
            o.words.push(inner.to_string());
        } else {
            o.words.push(bare.to_string());
        }
        takes = match takes {
            None if GIT_TAKES.contains(&bare) => Some(bare == "-C"),
            _ => None,
        };
    }
}

/// The shell word `text` starts with: its length, whether a quote in it stays open, and whether it
/// escapes a space or a quote. A quote that closes one opened before `text` ends the word
/// (`--version'` of `sh -c 'git --version'`).
fn git_word(text: &str) -> (usize, bool, bool) {
    let mut quote: Option<(char, usize)> = None;
    let mut escape = false;
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        match quote {
            Some((q, _)) if c == q => quote = None,
            _ if c == '\\' && it.peek().is_some_and(|(_, n)| n.is_whitespace() || matches!(n, '"' | '\'')) && quote.is_none_or(|(q, _)| q == '"') => {
                escape = true;
                it.next();
            }
            Some(_) => {}
            None if matches!(c, '"' | '\'') => quote = Some((c, i)),
            None if matches!(c, ' ' | '\t') || CUTS.contains(&c) => return (i, false, escape),
            None => {}
        }
    }
    match quote {
        Some((_, i)) if i > 0 && text[i + 1..].chars().next().is_none_or(|n| n.is_whitespace() || CUTS.contains(&n)) => (i, false, escape),
        q => (text.len(), q.is_some(), escape),
    }
}

/// The shell's own words that a command can follow (`{ git push; }`, `! git push`).
const SHELL_WORDS: [&str; 10] = ["{", "!", "if", "then", "elif", "else", "while", "until", "do", "coproc"];

/// Whether `git` is the command that runs after `before`, and `before` has something the words of
/// [`shell_reason_at`] don't show: a space in the quoted value of a variable or a wrapper
/// (`NAME="My Bot"`, `env -C "my app"`), or one of [`SHELL_WORDS`]. Inside an open quote
/// (`sh -c "NAME='My Bot' `) the text in it is read.
fn runs_git_after(before: &str) -> bool {
    let mut words: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<(char, usize)> = None;
    let mut it = before.char_indices();
    while let Some((i, c)) = it.next() {
        match quote {
            Some((q, _)) if c == q => quote = None,
            _ if c == '\\' && quote.is_none_or(|(q, _)| q == '"') => word.get_or_insert_default().extend(it.next().map(|(_, n)| n)),
            Some(_) => word.get_or_insert_default().push(c),
            None if matches!(c, '"' | '\'') => {
                quote = Some((c, i));
                word.get_or_insert_default();
            }
            None if matches!(c, ' ' | '\t') => words.extend(word.take()),
            None => word.get_or_insert_default().push(c),
        }
    }
    if let Some((q, i)) = quote {
        let inner = &before[i + 1..];
        return if q == '"' { runs_git_after(&inner.replace("\\\"", "\"")) } else { runs_git_after(inner) };
    }
    words.extend(word);
    let mut i = 0;
    let mut shell = false;
    while let Some(w) = words.get(i) {
        if w.contains('=') && !w.starts_with('-') {
            i += 1;
        } else if let Some(n) = wrapper_len(w.trim_start_matches('\\'), &words[i + 1..]) {
            i += n;
        } else if SHELL_WORDS.contains(&w.as_str()) || w == "function" {
            shell = true;
            i += if w == "function" { 2 } else { 1 };
        } else {
            return false;
        }
    }
    shell || words.iter().any(|w| w.is_empty() || w.contains(char::is_whitespace))
}

/// [`git_reason`] for the first `git` in `segment` (a slice of `command`) when a quoted text with a
/// space stands in its options or before it, or a shell word before it ([`runs_git_after`]). `None`
/// for any other `git`. Options that can't be read count as a push of an unknown branch when the
/// command goes on to say `push`.
/// `(git, other)`: the context for `git` itself, and for one written another way (`git.exe`).
fn quoted_git_reason(command: &str, segment: &str, (ctx, other): (&DevCtx, &DevCtx), vars: &[(String, Option<String>)]) -> Option<Floor> {
    let first = segment.split_whitespace().find(|w| plain_name(word_name(w)) == "git")?;
    if word_name(first) == "git" {
        return quoted_git_at(command, segment, first, ctx, vars);
    }
    // A text before `git` can hold its name too (`NAME="Ann Git" git push`): both are read
    let git = segment.split_whitespace().find(|w| word_name(w) == "git").and_then(|w| quoted_git_at(command, segment, w, ctx, vars));
    match (git, quoted_git_at(command, segment, first, other, vars)) {
        (Some(a), Some(b)) => Some(a.merge(b)),
        (a, b) => a.or(b),
    }
}

/// [`quoted_git_reason`] for the one word `git` of `segment`.
fn quoted_git_at(command: &str, segment: &str, git: &str, ctx: &DevCtx, vars: &[(String, Option<String>)]) -> Option<Floor> {
    let word = |w: &str| w.trim_matches(['\'', '"']).trim_start_matches('\\').to_string();
    let start = git.as_ptr() as usize - segment.as_ptr() as usize;
    let text = &command[segment.as_ptr() as usize - command.as_ptr() as usize + start + git.len()..];
    let o = git_options(text);
    let unknown = || git_reason(&["push"], &DevCtx { head_branch: None, ..ctx.clone() }, vars);
    if o.unsure {
        return says_push(&text[o.rest..]).then(unknown).flatten();
    }
    if !o.spaced && !o.odd_folder && !runs_git_after(&segment[..start]) {
        return None;
    }
    let rest = rest_of_step(&text[o.rest..]);
    let words: Vec<String> = o.words.into_iter().chain(rest.split_whitespace().map(word).filter(|w| !w.is_empty())).collect();
    let found = git_reason(&words.iter().map(String::as_str).collect::<Vec<_>>(), ctx, vars);
    if o.odd_folder && rest.split_whitespace().next().map(word).as_deref() == Some("push") {
        return match (found, unknown()) {
            (Some(a), Some(b)) => Some(a.merge(b)),
            (a, b) => a.or(b),
        };
    }
    found
}

/// `git push` to a protected branch, a force-push, a ref deletion, a tag or a deploy remote.
fn git_reason(a: &[&str], ctx: &DevCtx, vars: &[(String, Option<String>)]) -> Option<Floor> {
    // Global options before the subcommand: -C dir, -c k=v
    let mut i = 0;
    while i < a.len() && a[i].starts_with('-') {
        i += if GIT_TAKES.contains(&a[i]) { 2 } else { 1 };
    }
    if a.get(i) == Some(&"ftp") {
        return git_ftp_reason("git ftp", &a[i + 1..], ctx, vars);
    }
    // Where its output goes is no branch
    let a = strip_redirects(a.get(i..).unwrap_or_default());
    if a.first() != Some(&"push") {
        return None;
    }
    let args = &a[1..];
    let mut force = false;
    let mut delete = false;
    let mut all = false;
    let mut tags = false;
    let mut pos: Vec<&str> = Vec::new();
    let mut j = 0;
    while j < args.len() {
        let x = args[j];
        match x {
            "-f" | "--force" | "--force-if-includes" => force = true,
            _ if x.starts_with("--force-with-lease") => force = true,
            "-d" | "--delete" => delete = true,
            "--all" | "--branches" => all = true,
            "--mirror" => {
                all = true;
                force = true;
                delete = true;
            }
            "--tags" => tags = true,
            "-o" | "--push-option" | "--repo" | "--receive-pack" | "--exec" => j += 1,
            _ if x.starts_with('-') => {
                // Combined short flags: -uf
                if !x.starts_with("--") && x.contains('f') {
                    force = true;
                }
                if !x.starts_with("--") && x.contains('d') {
                    delete = true;
                }
            }
            _ => pos.push(x),
        }
        j += 1;
    }
    let remote = pos.first().copied();
    let refspecs: Vec<&str> = pos.iter().skip(1).copied().collect();
    let mut best: Option<Floor> = None;
    let mut add = |f: Floor| best = Some(match best.take() { Some(b) => b.merge(f), None => f });
    if let Some(r) = remote {
        if DEPLOY_REMOTES.contains(&r.to_lowercase().as_str()) {
            add(ctx.deploy(format!("git push {r} deploys the app")).row("Where", format!("the {r} remote")));
        }
    }
    if tags {
        add(ctx.deploy("git push --tags pushes tags, which can start a release".into()));
    }
    if all {
        add(Floor::new(if force { FloorKind::ForcePush } else { FloorKind::PushMain }, "git push --all pushes every branch, the protected ones too"));
    }
    // The branches this push writes, and how
    let mut targets: Vec<(String, bool, bool)> = Vec::new(); // (dst, force, delete)
    if refspecs.is_empty() && !all && !tags {
        // A bare push writes the checked-out branch; unknown counts as protected
        let head = ctx.head_branch.clone().unwrap_or_default();
        targets.push((head, force, delete));
    }
    for spec in refspecs {
        let plus = spec.starts_with('+');
        let spec = spec.trim_start_matches('+');
        let (src, dst) = match spec.split_once(':') {
            Some((s, d)) => (s, if d.is_empty() { s } else { d }),
            None => (spec, spec),
        };
        let del = delete || src.is_empty();
        let dst = if dst == "HEAD" || dst == "@" { ctx.head_branch.clone().unwrap_or_default() } else { dst.to_string() };
        targets.push((dst, force || plus, del));
    }
    for (dst, force, del) in targets {
        let tag = dst.starts_with("refs/tags/") || looks_like_version(&dst);
        let protected = dst.is_empty() || ctx.is_protected(&dst);
        let shown = if dst.is_empty() { "the checked-out branch (kwant can't tell which)".to_string() } else { dst.trim_start_matches("refs/heads/").to_string() };
        if del && (protected || tag) {
            add(Floor::new(FloorKind::DeleteRef, format!("git push deletes {shown} on the remote")).row("What changes", format!("{shown} is deleted on GitHub.")));
        } else if tag {
            add(ctx.deploy(format!("git push sends the tag {shown}, which can start a release")));
        } else if protected && force {
            add(Floor::new(FloorKind::ForcePush, format!("This force-push rewrites {shown}")).row("What changes", format!("{shown} is rewritten; commits others have can be lost.")));
        } else if protected {
            add(Floor::new(FloorKind::PushMain, format!("git push sends new commits to {shown}")).row("What changes", format!("New commits land on {shown}.")));
        }
    }
    best.map(|f| Floor { push: true, ..f })
}

/// `a` without its shell redirections (`2>&1` reaches here as `2>`, `> log` as `>` and `log`,
/// `>/dev/null` as one word), so the last operand of `scp`/`rsync` is still the destination.
pub(crate) fn strip_redirects<'a>(a: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(x) = a.get(i) {
        let rest = x.trim_start_matches(|c: char| c.is_ascii_digit() || c == '&');
        if rest.starts_with('>') || rest.starts_with('<') {
            // a bare operator (`>`, `2>`, `>>`) takes the next word as its file
            if rest.chars().all(|c| c == '>' || c == '<') {
                i += 1;
            }
        } else {
            out.push(*x);
        }
        i += 1;
    }
    out
}

/// Program names of Deployer (`dep deploy`) and PHPloy.
const DEPLOYER: &[&str] = &["dep", "dep.phar", "deployer", "deployer.phar"];
const PHPLOY: &[&str] = &["phploy", "phploy.phar"];

/// `text` with its `$NAME`s resolved from the command's own assignments, or as written when one
/// can't be told.
fn resolved(text: &str, vars: &[(String, Option<String>)]) -> String {
    expand(text, vars).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| text.to_string())
}

/// Where a file upload goes, as the Where row shows it: `user@host` from a URL
/// (`ftp://user:pass@host:21/path`) or a host (`host`, `user@host`), with `$NAME`s resolved like
/// ssh's ([`where_host`]). `user` (from `-u user,pass`, already without its password) wins over a
/// user in the URL. A password is never part of it.
fn upload_where(target: &str, user: Option<&str>, vars: &[(String, Option<String>)]) -> Option<String> {
    let rest = target.split_once("://").map_or(target, |(_, r)| r);
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (info, hostport) = match auth.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, auth),
    };
    let host = if hostport.starts_with('[') { hostport.find(']').map_or(hostport, |e| &hostport[..=e]) } else { hostport.split(':').next().unwrap_or("") };
    if host.is_empty() {
        return None;
    }
    let user = user.or_else(|| info.map(|u| u.split(':').next().unwrap_or(""))).filter(|u| !u.is_empty());
    let shown = match user {
        Some(u) => format!("{u}@{host}"),
        None => host.to_string(),
    };
    Some(where_host(&shown, vars))
}

fn with_where(f: Floor, place: Option<String>) -> Floor {
    match place {
        Some(w) => f.row("Where", w),
        None => f,
    }
}

/// The operands of a command: words that aren't options or an option's value (`takes`), and
/// every word after `--`.
fn operands<'a>(a: &[&'a str], takes: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(x) = a.get(i) {
        if *x == "--" {
            out.extend(&a[i + 1..]);
            break;
        }
        if takes.contains(x) {
            i += 2;
            continue;
        }
        if !x.starts_with('-') || *x == "-" {
            out.push(*x);
        }
        i += 1;
    }
    out
}

/// One command's words as the shell reads them: quotes removed (a quoted text stays one word),
/// backslash escapes applied, up to the first `;`, `&`, `|` or newline outside quotes. Also
/// returns where that command ends in `text`.
fn shell_words(text: &str) -> (Vec<String>, usize) {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut it = text.char_indices();
    while let Some((i, c)) = it.next() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some((_, n)) = it.next() {
                    if !matches!(n, '"' | '\\' | '$' | '`') {
                        cur.push('\\');
                    }
                    cur.push(n);
                }
            }
            (Some(_), _) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                in_word = true;
            }
            (None, '\\') => {
                if let Some((_, n)) = it.next() {
                    if n != '\n' {
                        cur.push(n);
                        in_word = true;
                    }
                }
            }
            (None, ';' | '&' | '|' | '\n') => {
                if in_word {
                    words.push(cur);
                }
                return (words, i);
            }
            (None, c) if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            (None, c) => {
                cur.push(c);
                in_word = true;
            }
        }
    }
    if in_word {
        words.push(cur);
    }
    (words, text.len())
}

/// A here-document's body: the lines of `text` up to the one that is `delim`.
fn heredoc(text: &str, delim: &str) -> String {
    text.lines().take_while(|l| l.trim() != delim).collect::<Vec<_>>().join("\n")
}

/// What an lftp command does to the server, as `(what, the command)`: uploads (`put`, `mput`,
/// `mirror -R`) and changes to the files there (`rm`, `mrm`, `rmdir`, `mv`). Downloads (`get`,
/// `mirror`) and listings are `None`.
fn lftp_write(ws: &[String]) -> Option<(&'static str, &'static str)> {
    match ws.first()?.as_str() {
        "put" => Some(("sends files to a server", "put")),
        "mput" => Some(("sends files to a server", "mput")),
        "mirror" if ws[1..].iter().any(|w| w == "--reverse" || (w.starts_with('-') && !w.starts_with("--") && w.contains('R'))) => {
            Some(("sends files to a server", "mirror -R"))
        }
        "rm" => Some(("deletes files on a server", "rm")),
        "mrm" => Some(("deletes files on a server", "mrm")),
        "rmdir" => Some(("deletes files on a server", "rmdir")),
        "mv" => Some(("changes files on a server", "mv")),
        _ => None,
    }
}

/// `lftp` (kd0): a script (`-e`, `-c`, a here-document or here-string, or the words after the
/// site) that writes to the server is a deploy. Where is the site, or the last `open` before the
/// write, with the user from `-u user,pass` (never the password).
fn lftp_reason(raw: &str, ctx: &DevCtx, vars: &[(String, Option<String>)]) -> Option<Floor> {
    let (words, end) = shell_words(raw);
    let at = words.iter().position(|w| plain_name(word_name(w)) == "lftp")?;
    let tail = &raw[end..];
    let body = tail.find('\n').map_or("", |n| &tail[n + 1..]);
    let login = |u: &str| u.split(',').next().unwrap_or("").to_string();
    let mut scripts: Vec<String> = Vec::new();
    let mut extra: Vec<&str> = Vec::new();
    let mut user: Option<String> = None;
    let mut site: Option<String> = None;
    let args = &words[at + 1..];
    let mut i = 0;
    while let Some(w) = args.get(i).map(String::as_str) {
        let next = args.get(i + 1);
        i += match w {
            "-e" | "-c" | "<<<" => {
                scripts.extend(next.cloned());
                2
            }
            "<<" | "<<-" => {
                scripts.extend(next.map(|d| heredoc(body, d)));
                2
            }
            "-u" | "--user" => {
                user = next.map(|u| login(u));
                2
            }
            "-p" | "--port" | "-f" | "--rcfile" | ">" | ">>" | "<" | "2>" | "2>>" | "&>" => 2,
            _ => {
                if let Some(s) = w.strip_prefix("<<<") {
                    scripts.push(s.to_string());
                } else if let Some(d) = w.strip_prefix("<<") {
                    scripts.push(heredoc(body, d.trim_start_matches('-')));
                } else if w.starts_with(['-', '<', '>']) || w.starts_with("2>") {
                } else if site.is_none() {
                    site = Some(w.to_string());
                } else {
                    extra.push(w);
                }
                1
            }
        };
    }
    if !extra.is_empty() {
        scripts.push(extra.join(" "));
    }
    let mut host = site;
    for script in &scripts {
        let mut rest = script.as_str();
        loop {
            let (ws, end) = shell_words(rest);
            match ws.first().map(String::as_str) {
                Some("open") => {
                    let a: Vec<&str> = ws[1..].iter().map(String::as_str).collect();
                    if let Some(u) = flag_value(&a, &["-u", "--user"]) {
                        user = Some(login(u));
                    }
                    if let Some(h) = operands(&a, &["-u", "--user", "-p", "--port", "-e", "--password", "-s"]).first() {
                        host = Some(h.to_string());
                    }
                }
                Some("user") => user = ws.get(1).map(|u| login(u)),
                _ => {
                    if let Some((what, cmd)) = lftp_write(&ws) {
                        let place = host.as_deref().and_then(|h| upload_where(h, user.as_deref(), vars));
                        return Some(with_where(ctx.deploy(format!("lftp {what} with {cmd}")), place));
                    }
                }
            }
            if end >= rest.len() {
                break;
            }
            rest = &rest[end + 1..];
        }
    }
    None
}

/// `git ftp push|init|catchup` (kd0), also run as `git-ftp`: Where is the URL argument, or the
/// git-ftp URL in git config when the call names none. `--dry-run` sends nothing.
fn git_ftp_reason(name: &str, a: &[&str], ctx: &DevCtx, vars: &[(String, Option<String>)]) -> Option<Floor> {
    let a = &strip_redirects(a)[..];
    const TAKES: &[&str] = &["-u", "--user", "-s", "--scope", "-k", "--keychain", "-c", "--commit", "-b", "--branch", "--remote-root", "--syncroot", "--key", "--pubkey", "--cacert"];
    let mut ops = Vec::new();
    let mut i = 0;
    while let Some(x) = a.get(i) {
        // `-p` takes the password, or asks for it when no value follows
        let password = matches!(*x, "-p" | "--passwd") && a.get(i + 1).is_some_and(|v| !v.starts_with('-') && !v.contains("://"));
        if TAKES.contains(x) || password {
            i += 2;
            continue;
        }
        if !x.starts_with('-') {
            ops.push(*x);
        }
        i += 1;
    }
    let sub = *ops.first()?;
    if !matches!(sub, "push" | "init" | "catchup") || a.iter().any(|x| *x == "-D" || *x == "--dry-run") {
        return None;
    }
    let user = flag_value(a, &["-u", "--user"]);
    let place = match ops.get(1) {
        Some(url) => upload_where(url, user, vars),
        None => Some(match flag_value(a, &["-s", "--scope"]) {
            Some(s) => format!("the git-ftp URL for {} in git config", resolved(s, vars)),
            None => "the git-ftp URL in git config".to_string(),
        }),
    };
    let what = if sub == "catchup" { "writes the deployed commit to a server" } else { "sends files to a server" };
    Some(with_where(ctx.deploy(format!("{name} {sub} {what}")), place))
}

/// PHPloy (kd0): every run uploads or rolls back, except listing, help and a dry run.
fn phploy_reason(a: &[&str], ctx: &DevCtx, vars: &[(String, Option<String>)]) -> Option<Floor> {
    let a = &strip_redirects(a)[..];
    if a.iter().any(|x| matches!(*x, "-l" | "--list" | "-h" | "--help" | "--dryrun" | "--version" | "--init")) {
        return None;
    }
    let place = match flag_value(a, &["-s", "--server"]) {
        Some(s) => format!("the {} server in phploy.ini", resolved(s, vars)),
        None => "the servers in phploy.ini".to_string(),
    };
    Some(ctx.deploy("phploy sends changed files to a server".into()).row("Where", place))
}

/// Deployer (kd0): `dep deploy`, `dep rollback` and the `deploy:*` steps. Where is the host or
/// stage argument (`--hosts`, or the word after the task), else the hosts in deploy.php.
fn deployer_reason(a: &[&str], ctx: &DevCtx, vars: &[(String, Option<String>)]) -> Option<Floor> {
    let a = &strip_redirects(a)[..];
    let ops = operands(a, &["-o", "--option", "-f", "--file", "--revision", "--tag", "--branch", "--roles", "--hosts", "--log", "-l", "--limit"]);
    let task = *ops.first()?;
    // `deploy:info` only prints what would ship
    if !(task == "deploy" || task == "rollback" || task.starts_with("deploy:")) || task == "deploy:info" {
        return None;
    }
    let place = match flag_value(a, &["--hosts"]).or(ops.get(1).copied()) {
        Some(s) => where_host(s, vars),
        None => "the hosts in deploy.php".to_string(),
    };
    Some(ctx.deploy(format!("dep {task} ships the app with Deployer")).row("Where", place))
}

/// The machine an scp or rsync argument names, as written (`user@host`, a URL), or `None` for a
/// path on this one: `host:path`, `user@host:path`, `host::module`, `rsync://`, `scp://` and
/// `sftp://` URLs. A colon after a slash (`./a:b`) is part of a local path, as rsync and scp
/// read it.
fn copy_host(arg: &str) -> Option<String> {
    let l = arg.to_ascii_lowercase();
    if ["rsync://", "scp://", "sftp://"].iter().any(|s| l.starts_with(s)) {
        return Some(arg.to_string());
    }
    let colon = match arg.find('[') {
        Some(b) if !arg[..b].contains([':', '/']) => b + arg[b..].find(']')? + 1,
        _ => arg.find(':')?,
    };
    let host = &arg[..colon];
    if host.is_empty() || host.contains('/') || !arg[colon..].starts_with(':') {
        return None;
    }
    // `C:\dir`, `C:/dir`: a Windows drive
    if host.len() == 1 && host.chars().all(|c| c.is_ascii_alphabetic()) && arg[colon + 1..].starts_with(['\\', '/']) {
        return None;
    }
    Some(host.to_string())
}

/// `scp` and `rsync` (kd0) whose destination, the last operand, is another machine. Copies on
/// this machine and pulls from a server (a remote source, a local destination) don't ask, and
/// neither does `rsync --dry-run`.
fn copy_reason(program: &str, a: &[&str], ctx: &DevCtx, vars: &[(String, Option<String>)]) -> Option<Floor> {
    let a = &strip_redirects(a)[..];
    const SCP_TAKES: &[&str] = &["-c", "-D", "-F", "-i", "-J", "-l", "-o", "-P", "-S", "-X"];
    const RSYNC_TAKES: &[&str] = &[
        "-e", "--rsh", "--rsync-path", "--exclude", "--include", "--exclude-from", "--include-from", "--files-from", "-f", "--filter", "--port",
        "--password-file", "--log-file", "--log-file-format", "-T", "--temp-dir", "--partial-dir", "--backup-dir", "--compare-dest", "--copy-dest",
        "--link-dest", "--chmod", "--chown", "--usermap", "--groupmap", "--timeout", "--contimeout", "--bwlimit", "--max-size", "--min-size", "-B",
        "--block-size", "--suffix", "-M", "--remote-option", "--info", "--debug", "--out-format", "--iconv", "--sockopts", "--max-delete",
        "--modify-window", "--compress-choice", "--zc", "--checksum-choice", "--cc", "--compress-level", "--zl", "--skip-compress",
        "--write-batch", "--only-write-batch", "--read-batch", "--protocol", "--outbuf", "--stop-after", "--stop-at", "--address",
    ];
    let rsync = program == "rsync";
    if rsync && a.iter().any(|x| *x == "--dry-run" || *x == "--list-only" || (x.starts_with('-') && !x.starts_with("--") && x.contains('n'))) {
        return None;
    }
    let ops = operands(a, if rsync { RSYNC_TAKES } else { SCP_TAKES });
    if ops.len() < 2 {
        return None;
    }
    let host = copy_host(ops.last()?)?;
    Some(with_where(ctx.deploy(format!("{program} sends files to another machine")), upload_where(&host, None, vars)))
}

/// `ncftpput [options] host remote-dir files…` (kd0) always uploads. With `-f file` the host,
/// user and password come from that file.
fn ncftpput_reason(a: &[&str], ctx: &DevCtx, vars: &[(String, Option<String>)]) -> Option<Floor> {
    let a = &strip_redirects(a)[..];
    let ops = operands(a, &["-u", "-p", "-P", "-j", "-f", "-t", "-T", "-S", "-U", "-B", "-W", "-X", "-Y", "-r", "-o"]);
    let place = match flag_value(a, &["-f"]) {
        Some(file) => Some(format!("the server in {file}")),
        None => upload_where(ops.first()?, flag_value(a, &["-u"]), vars),
    };
    Some(with_where(ctx.deploy("ncftpput sends files to an FTP server".into()), place))
}

/// `curl -T file` / `--upload-file` (kd0) to an `ftp://`, `ftps://`, `sftp://` or `scp://` URL.
/// Plain GETs, and uploads over HTTP (an API call), don't ask.
fn curl_reason(a: &[&str], ctx: &DevCtx, vars: &[(String, Option<String>)]) -> Option<Floor> {
    let upload = a.iter().any(|x| *x == "--upload-file" || x.starts_with("--upload-file=") || (x.starts_with('-') && !x.starts_with("--") && x.contains('T')));
    if !upload {
        return None;
    }
    let url = a.iter().map(|x| x.strip_prefix("--url=").unwrap_or(x)).find(|x| {
        let l = x.to_ascii_lowercase();
        ["ftp://", "ftps://", "sftp://", "scp://"].iter().any(|s| l.starts_with(s))
    })?;
    let scheme = url.split("://").next().unwrap_or("").to_ascii_uppercase();
    let user = flag_value(a, &["-u", "--user"]).map(|u| u.split(':').next().unwrap_or(""));
    Some(with_where(ctx.deploy(format!("curl sends a file to a server over {scheme}")), upload_where(url, user, vars)))
}

fn looks_like_version(r: &str) -> bool {
    // `v0.7.0`, `0.7.0`; a branch like `release/0.7` isn't a tag
    if r.contains('/') {
        return false;
    }
    let r = r.strip_prefix('v').unwrap_or(r);
    let mut parts = r.split('.');
    parts.next().is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) && parts.next().is_some_and(|p| p.chars().next().is_some_and(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ctx() -> DevCtx {
        DevCtx { branch: "main".into(), head_branch: Some("lin-dev-core".into()), deploy_hint: Some("docker".into()), ..Default::default() }
    }

    fn kind(cmd: &str, c: &DevCtx) -> Option<FloorKind> {
        shell_reason(cmd, c).map(|f| f.kind)
    }

    fn req(server: &str, tool: &str, args: Value) -> ToolApprovalRequest {
        ToolApprovalRequest {
            kwant_id: "k".into(),
            kwant_name: "Demo".into(),
            turn_id: "t".into(),
            tool_name: format!("mcp__{server}__{tool}"),
            server: server.into(),
            tool: tool.into(),
            arguments: args,
            builtin: None,
            smart: None,
            payment: None,
            click: None,
        }
    }

    #[test]
    fn pushes_to_protected_branches_ask() {
        use FloorKind::*;
        let c = ctx();
        let table: &[(&str, Option<FloorKind>)] = &[
            ("git push origin main", Some(PushMain)),
            ("git push origin HEAD:main", Some(PushMain)),
            ("git push origin feature:refs/heads/main", Some(PushMain)),
            ("git push -u origin master", Some(PushMain)),
            ("git -C /srv/app push origin main", Some(PushMain)),
            ("cd app && git push origin main", Some(PushMain)),
            ("git push origin release/0.7", Some(PushMain)),
            ("git push origin gh-pages", Some(PushMain)),
            ("git push --all origin", Some(PushMain)),
            ("gh pr merge 301 --squash", Some(PushMain)),
            // Feature branches don't
            ("git push origin lin-dev-core", None),
            ("git push -u origin pixel-mobile-room", None),
            ("git push", None),
            ("git push origin", None),
            ("git push origin HEAD", None),
            ("git push origin mainline-fix", None),
            ("git status && git log -1", None),
            ("git pull origin main", None),
            ("git fetch origin main", None),
        ];
        for (cmd, want) in table {
            assert_eq!(kind(cmd, &c), *want, "{cmd}");
        }
    }

    #[test]
    fn a_quoted_text_before_push_is_read_whole() {
        use FloorKind::*;
        let c = ctx();
        let table: &[(&str, Option<FloorKind>)] = &[
            ("git -C \"my app\" push origin main", Some(PushMain)),
            ("git -C 'my app' push origin main", Some(PushMain)),
            ("git -C \"my app\" push --force origin main", Some(ForcePush)),
            ("cd web && git -C 'my app' push origin HEAD:main", Some(PushMain)),
            ("bash -c 'git -C \"my app\" push origin main'", Some(PushMain)),
            ("git -c user.name=\"My Bot\" push origin main", Some(PushMain)),
            ("NAME=\"My Bot\" git push origin main", Some(PushMain)),
            ("env -C \"my app\" git push origin main", Some(PushMain)),
            ("git --namespace x push origin main", Some(PushMain)),
            ("{ git push origin main; }", Some(PushMain)),
            ("if git push origin main; then echo sent; fi", Some(PushMain)),
            // A folder that can't be read whole could be any repo
            ("git -C \"my app push origin feat/x", Some(PushMain)),
            ("git -C 'my app push origin feat/x", Some(PushMain)),
            ("git -C my\\ app push origin feat/x", Some(PushMain)),
            ("git -C \"my $APP\" push origin feat/x", Some(PushMain)),
            // Another branch, or no push
            ("git -C \"my app\" push origin feat/x", None),
            ("git -C 'my app' push", None),
            ("{ git push origin feat/x; }", None),
            ("git -C \"my app\" status", None),
            ("git -C \"my app\" commit -m 'push it to main'", None),
            ("git -C \"my app status", None),
            ("NAME=\"My Bot\" git commit -m 'push it'", None),
        ];
        for (cmd, want) in table {
            assert_eq!(kind(cmd, &c), *want, "{cmd}");
        }
    }

    #[test]
    fn git_options_end_at_the_subcommand() {
        let read = |text: &str| {
            let o = git_options(text);
            (o.words.join("|"), text[o.rest..].to_string(), o.odd_folder, o.unsure)
        };
        let ok = |words: &str, rest: &str| (words.to_string(), rest.to_string(), false, false);
        assert_eq!(read(" push origin main"), ok("", "push origin main"));
        assert_eq!(read(" -C \"my app\" push"), ok("-C|my app", "push"));
        assert_eq!(read(" -C 'my app' -c a.b=c --no-pager push; ls"), ok("-C|my app|-c|a.b=c|--no-pager", "push; ls"));
        assert_eq!(read(" --version' && ls"), ok("--version", "' && ls"), "the quote was opened before `git`");
        assert!(read(" -C \"\" push").2 && read(" -C \"a & b\" push").2 && read(" -C my\" \"app push").2);
        assert!(read(" -C \"my app push").3 && read(" -C my\\ app push").3 && read(" -c a.b=\"x \\\" y\" push").3);
    }

    #[test]
    fn a_bare_push_from_main_or_an_unknown_branch_asks() {
        let mut c = ctx();
        c.head_branch = Some("main".into());
        assert_eq!(kind("git push", &c), Some(FloorKind::PushMain));
        assert_eq!(kind("git push origin HEAD", &c), Some(FloorKind::PushMain));
        c.head_branch = None;
        assert_eq!(kind("git push", &c), Some(FloorKind::PushMain), "unknown counts as protected");
        let f = shell_reason("git push", &c).unwrap();
        assert!(f.why.contains("can't tell"), "{}", f.why);
    }

    #[test]
    fn the_watched_branch_and_extra_protected_ones_count() {
        let c = DevCtx { branch: "develop".into(), protected: vec!["staging".into()], head_branch: Some("x".into()), ..Default::default() };
        assert_eq!(kind("git push origin develop", &c), Some(FloorKind::PushMain));
        assert_eq!(kind("git push origin staging", &c), Some(FloorKind::PushMain));
        assert_eq!(kind("git push origin main", &c), Some(FloorKind::PushMain), "main is always protected");
    }

    #[test]
    fn force_pushes_and_deletions_of_protected_refs_ask() {
        use FloorKind::*;
        let c = ctx();
        let table: &[(&str, Option<FloorKind>)] = &[
            ("git push -f origin main", Some(ForcePush)),
            ("git push --force origin main", Some(ForcePush)),
            ("git push --force-with-lease origin main", Some(ForcePush)),
            ("git push --force-with-lease=main:abc origin main", Some(ForcePush)),
            ("git push origin +main", Some(ForcePush)),
            ("git push origin +HEAD:main", Some(ForcePush)),
            ("git push -uf origin main", Some(ForcePush)),
            ("git push --mirror", Some(ForcePush)),
            ("git push origin --delete main", Some(DeleteRef)),
            ("git push origin :main", Some(DeleteRef)),
            ("git push origin :refs/tags/mac-v0.6.12", Some(DeleteRef)),
            ("git push -d origin v0.6.12", Some(DeleteRef)),
            // A force-push or deletion of a feature branch is routine
            ("git push -f origin lin-dev-core", None),
            ("git push --force-with-lease origin pixel-dev-switch", None),
            ("git push origin --delete old-feature", None),
            ("git push origin :old-feature", None),
        ];
        for (cmd, want) in table {
            assert_eq!(kind(cmd, &c), *want, "{cmd}");
        }
    }

    #[test]
    fn deploys_ask_and_count_as_migrations_unless_known_otherwise() {
        use FloorKind::*;
        let c = ctx();
        let table: &[(&str, Option<FloorKind>)] = &[
            ("fly deploy", Some(DeployMigration)),
            ("flyctl deploy -a demo-app", Some(DeployMigration)),
            ("npx wrangler deploy", Some(DeployMigration)),
            ("wrangler pages deploy dist --project-name demo", Some(Deploy)),
            ("docker compose up -d", Some(DeployMigration)),
            ("docker compose -f compose.prod.yml pull && docker compose up -d --force-recreate", Some(DeployMigration)),
            ("docker-compose up -d", Some(DeployMigration)),
            ("docker stack deploy -c stack.yml demo", Some(DeployMigration)),
            ("docker run -d --name kwant-demo --restart unless-stopped demo:1", Some(DeployMigration)),
            ("docker rm -f kwant-demo", Some(DeployMigration)),
            ("kubectl apply -f k8s/", Some(DeployMigration)),
            ("helm upgrade demo ./chart", Some(DeployMigration)),
            ("terraform apply -auto-approve", Some(DeployMigration)),
            ("vercel --prod", Some(DeployMigration)),
            ("netlify deploy --prod", Some(DeployMigration)),
            ("firebase deploy", Some(DeployMigration)),
            ("gcloud run deploy demo --image x", Some(DeployMigration)),
            ("git push heroku main", Some(DeployMigration)),
            ("git push origin v0.7.0", Some(DeployMigration)),
            ("git push --tags", Some(DeployMigration)),
            ("gh workflow run deploy.yml", Some(DeployMigration)),
            ("gh release create v0.7.0", Some(DeployMigration)),
            ("make deploy", Some(DeployMigration)),
            ("npm run deploy:prod", Some(DeployMigration)),
            ("pnpm release", Some(DeployMigration)),
            ("./scripts/deploy.sh", Some(DeployMigration)),
            ("bash scripts/deploy-prod.sh", Some(DeployMigration)),
            ("bash -c 'fly deploy'", Some(DeployMigration)),
            ("sudo docker compose up -d", Some(DeployMigration)),
            // Building and testing isn't deploying
            ("docker build -t demo .", None),
            ("docker compose build", None),
            ("docker compose logs -f", None),
            ("docker ps", None),
            ("docker run --rm demo cargo test", None),
            ("npm run build", None),
            ("npm test", None),
            ("make test", None),
            ("vercel", None),
            ("netlify deploy", None),
            ("wrangler dev", None),
            ("kubectl get pods", None),
            ("terraform plan", None),
            ("fly status", None),
            ("fly logs -a demo-app", None),
            ("cargo build --release", None),
            ("gh pr create --fill", None),
            ("gh workflow run ci.yml", None),
        ];
        for (cmd, want) in table {
            assert_eq!(kind(cmd, &c), *want, "{cmd}");
        }
    }

    #[test]
    fn a_deploy_with_no_data_or_no_migration_is_plain() {
        let pages = DevCtx { deploy_hint: Some("cloudflare_pages".into()), ..ctx() };
        let f = shell_reason("npx wrangler deploy", &pages).unwrap();
        assert_eq!(f.kind, FloorKind::Deploy);
        assert!(!f.needs_backup);
        assert!(f.blast.iter().any(|(l, v)| l == "Data" && v.contains("Nothing to back up")));
        let known = DevCtx { migration: Some(false), ..ctx() };
        let f = shell_reason("fly deploy", &known).unwrap();
        assert_eq!(f.kind, FloorKind::Deploy);
        assert!(!f.needs_backup);
        let unknown = shell_reason("fly deploy", &ctx()).unwrap();
        assert!(unknown.needs_backup);
        assert!(unknown.blast.iter().any(|(l, v)| l == "Database" && v.contains("can't tell")));
    }

    /// 0.12.14 (Oleks, Dec 14): `rm -rf *` after a `cd` into a scratch folder under /tmp, or one
    /// a plain `mkdir` made in the same `&&` chain, clears only that folder. Anywhere else, or
    /// when the folder can't be told, it still asks.
    #[test]
    fn rm_star_follows_a_cd_earlier_in_the_chain() {
        let c = ctx();
        let olekss = "export PATH=~/.local/bin:$PATH; mkdir -p /tmp/pinit && cd /tmp/pinit && rm -rf * && cp /data/workspaces/song-studio/web/package.json . && ln -sf /data/workspaces/song-studio/web/node_modules node_modules && npx prisma init --datasource-provider sqlite";
        assert_eq!(kind(olekss, &c), None, "Oleks's command");
        for cmd in [
            "mkdir -p /tmp/x && cd /tmp/x && rm -rf *",
            "cd /tmp/x && rm -rf .",
            "cd /tmp/x && rm -rf ./*",
            "cd /tmp/x/ && rm -r -- *",
            "cd /private/tmp/build && rm -rf *",
            "cd -P /tmp/x && rm -rf *",
            "mkdir /srv/app/new && cd /srv/app/new && rm -rf *",
            "mkdir /srv/app/new && cd /srv/app/new && cd ./sub && rm -rf *",
            "cd /tmp/x && npm ci && rm -rf *",
        ] {
            assert_eq!(kind(cmd, &c), None, "{cmd}");
        }
        for cmd in [
            "cd /srv/app/data && rm -rf *",
            "rm -rf *",
            "rm -rf ./*",
            "cd /tmp && rm -rf *",
            "cd /tmp/x; rm -rf *",
            "cd /tmp/x || true && rm -rf *",
            "cd /tmp/x & rm -rf *",
            "(cd /tmp/x) && rm -rf *",
            "cd /tmp/x && cd - && rm -rf *",
            "cd /tmp/x && cd && rm -rf *",
            "cd /tmp/x && cd ~ && rm -rf *",
            "cd /tmp/x && cd $HOME && rm -rf *",
            "cd /tmp/x && cd data && rm -rf *",
            "cd /tmp/../srv && rm -rf *",
            "cd /tmp/x && cd .. && rm -rf *",
            "mkdir -p /srv/app/data && cd /srv/app/data && rm -rf *",
            "mkdir /srv/new; cd /srv/new && rm -rf *",
            "ln -s /srv/app/data /tmp/x && cd /tmp/x && rm -rf *",
            "echo 'a && cd /tmp/y && b' && rm -rf *",
            "echo \"x; cd /tmp/y\" && rm -rf *",
            "cd /tmp/x && rm -rf ..",
            "cd /tmp/x && rm -rf /srv/app/data",
            "cd /tmp/x && rm -f app.db",
            "ssh deploy@app.example.com 'cd /tmp/x && rm -rf *'",
            "cd /tmp/x && ssh deploy@app.example.com 'rm -rf *'",
            // Rigel's B2 on #2150: a `cd` or `mkdir` after `||` or `|` may not run, or runs apart
            "cd /srv/app/data || cd /tmp/y && rm -rf *",
            "cd /srv/app/data && true || cd /tmp/y && rm -rf *",
            "echo | cd /tmp/y && rm -rf *",
            "echo hi | mkdir /srv/app/data && cd /srv/app/data && rm -rf *",
            // Rigel's S1 on #2150: other ways to move, and commands that can't be read
            "cd /tmp/x && builtin cd /srv/app/data && rm -rf *",
            "cd /tmp/x && env -C /srv/app/data rm -rf *",
            "cd /tmp/x && sudo -D /srv/app/data rm -rf *",
            "cd /tmp/x && sudo --chdir=/srv/app/data rm -rf *",
            "cd /tmp/x && source ./go.sh && rm -rf *",
            "cd /tmp/x && . ./go.sh && rm -rf *",
            "pushd /srv/app/data && cd /tmp/x && popd && rm -rf *",
            "L=ln; cd /tmp/x && $L -s /srv/app/data d && cd ./d && rm -rf *",
            "cd /tmp/x && $(echo ln) -s /srv/app/data d && cd ./d && rm -rf *",
            // Rigel's S2 on #2150: `cd` spelled so it isn't read as one
            "cd /tmp/x && c\"d\" /srv/app/data && rm -rf *",
            "cd /tmp/x && c\\d /srv/app/data && rm -rf *",
            "cd /tmp/x && cd$IFS/srv/app/data && rm -rf *",
            "cd /tmp/x && cd${IFS}/srv/app/data && rm -rf *",
            "cd /tmp/x && 'cd' /srv/app/data && rm -rf *",
            // Behind other words, and where it only looks like a move to /tmp
            "cd /tmp/x && command cd /srv/app/data && rm -rf *",
            "cd /tmp/x && command builtin cd /srv/app/data && rm -rf *",
            "cd /tmp/x && time builtin -- cd /srv/app/data && rm -rf *",
            "cd /tmp/x && ! cd /srv/app/data && rm -rf *",
            "cd /tmp/x && { cd /srv/app/data && rm -rf *; }",
            "cd /srv/app/data && pushd /tmp/x && command popd && rm -rf *",
            "cd /tmp/x && command c\"d\" /srv/app/data && rm -rf *",
            "command -v cd /tmp/x && rm -rf *",
            "env cd /tmp/x && rm -rf *",
            "nohup cd /tmp/x && rm -rf *",
        ] {
            assert_eq!(kind(cmd, &c), Some(FloorKind::Destructive), "{cmd}");
        }
    }

    #[test]
    fn destructive_commands_need_a_backup() {
        use FloorKind::*;
        let c = ctx();
        let table: &[(&str, Option<FloorKind>)] = &[
            ("rm -rf /", Some(Destructive)),
            ("rm -rf ~", Some(Destructive)),
            ("rm -rf *", Some(Destructive)),
            ("rm -rf /srv/app/data", Some(Destructive)),
            ("rm -rf ./uploads/", Some(Destructive)),
            ("rm -r /var/lib/postgresql", Some(Destructive)),
            ("rm kwnt.db", Some(Destructive)),
            ("rm -f data/app.sqlite3", Some(Destructive)),
            ("docker volume rm kwant-data", Some(Destructive)),
            ("docker volume prune -f", Some(Destructive)),
            ("docker compose down -v", Some(Destructive)),
            ("docker system prune -a --volumes", Some(Destructive)),
            ("sqlite3 kwnt.db 'DROP TABLE tasks'", Some(Destructive)),
            ("sqlite3 kwnt.db \"delete from tasks\"", Some(Destructive)),
            ("psql $DATABASE_URL -c 'TRUNCATE users'", Some(Destructive)),
            ("docker exec db psql -c 'drop database app'", Some(Destructive)),
            ("mysql -e 'ALTER TABLE users DROP COLUMN email'", Some(Destructive)),
            ("redis-cli FLUSHALL", Some(Destructive)),
            ("dropdb app", Some(Destructive)),
            ("kubectl delete namespace prod", Some(Destructive)),
            ("terraform destroy", Some(Destructive)),
            ("fly apps destroy demo-app", Some(Destructive)),
            ("fly volumes destroy vol_123", Some(Destructive)),
            ("aws s3 rm s3://demo-bucket --recursive", Some(Destructive)),
            ("gh repo delete demo-org/demo", Some(Destructive)),
            ("ssh deploy@kwant.example.com 'rm -rf /srv/kwant/data'", Some(Destructive)),
            ("dd if=/dev/zero of=/dev/sda", Some(Destructive)),
            ("RAILS_ENV=production rails db:migrate", Some(DeployMigration)),
            ("DATABASE_URL=postgres://db.example.com/app sqlx migrate run", Some(DeployMigration)),
            // Everyday clean-ups and reads don't
            ("rm -rf target", None),
            ("rm -rf node_modules dist", None),
            ("rm -rf /tmp/build-data", None),
            ("rm notes.txt", None),
            ("rm -f src/old.rs", None),
            ("sqlite3 kwnt.db 'select count(*) from tasks'", None),
            ("sqlite3 kwnt.db \"delete from tasks where id = 'x'\"", None),
            ("grep -rn 'DROP TABLE' src", None),
            ("sqlx migrate run", None),
            ("DATABASE_URL=sqlite://./dev.db sqlx migrate run", None),
            ("cargo test -j 3 db::dev_mode", None),
            // F8: down only stops local containers
            ("docker compose down", None),
        ];
        for (cmd, want) in table {
            assert_eq!(kind(cmd, &c), *want, "{cmd}");
        }
        assert!(shell_reason("rm -rf /srv/app/data", &c).unwrap().needs_backup);
    }

    #[test]
    fn the_strongest_kind_wins_and_rows_are_kept() {
        let f = shell_reason("git push origin main && fly deploy -a demo-app", &ctx()).unwrap();
        assert_eq!(f.kind, FloorKind::DeployMigration);
        assert!(f.blast.iter().any(|(l, v)| l == "Where" && v == "Fly app demo-app"));
        // "What changes" goes only when an "Also" row says the same
        let changes = |cmd: &str| -> Vec<String> {
            let f = shell_reason(cmd, &ctx()).unwrap_or_else(|| panic!("no floor for {cmd}"));
            f.blast.into_iter().filter(|(l, _)| l == "What changes").map(|(_, v)| v).collect()
        };
        for cmd in [
            "git push origin main && fly deploy -a demo-app",
            "fly deploy && git push origin main",
            "fly deploy && gh pr merge 12",
            "fly deploy && git push origin :v1.2.0",
            "git push origin main; fly deploy; rm -rf /srv/app/data",
            "rm -rf /srv/app/data; bash -c 'fly deploy; git push origin main'",
        ] {
            assert_eq!(changes(cmd), Vec::<String>::new(), "{cmd}");
        }
        let (lands, lost) = ("New commits land on main.", "main is rewritten; commits others have can be lost.");
        for (cmd, want) in [
            // The card's main step
            ("git push origin main", lands),
            ("git push -f origin main && git push origin prod", lost),
            // A force-push says more than its "Also" row, whatever comes before it
            ("git push -f origin main && fly deploy", lost),
            ("fly deploy; git push origin prod; git push -f origin main", lost),
            ("git push -f origin main; fly deploy; rm -rf /srv/app/data", lost),
            // One step that also pushes to main: no "Also" row names that
            ("git push heroku main", lands),
            ("git push heroku main; rm -rf /srv/app/data", lands),
            ("rm -rf /srv/app/data; git push heroku main", lands),
        ] {
            assert_eq!(changes(cmd), vec![want], "{cmd}");
        }
        let f = shell_reason("ssh deploy@kwant.example.com docker compose up -d", &ctx()).unwrap();
        assert!(f.blast.iter().any(|(l, v)| l == "Where" && v == "deploy@kwant.example.com"), "{:?}", f.blast);
    }

    /// The other steps a floor names, as the card's JSON says them.
    fn also(f: &Floor) -> Vec<(String, String)> {
        let v = serde_json::to_value(f).unwrap();
        let of = |s: &Value, k: &str| s[k].as_str().unwrap_or_default().to_string();
        v["also"].as_array().map(|l| l.iter().map(|s| (of(s, "kind"), of(s, "why"))).collect()).unwrap_or_default()
    }

    #[test]
    fn a_floor_names_every_other_step() {
        let push = ("push_main", "git push sends new commits to main");
        let fly = ("deploy_migration", "fly deploy ships the app");
        for (cmd, kind, others) in [
            ("git push origin main && fly deploy", FloorKind::DeployMigration, vec![push]),
            ("fly deploy; git push origin main", FloorKind::DeployMigration, vec![push]),
            ("rm -rf /srv/app/data; git push origin main", FloorKind::Destructive, vec![push]),
            ("rm -rf /srv/app/data\ngit push origin main\nfly deploy", FloorKind::Destructive, vec![push, fly]),
            ("psql -c 'DROP TABLE demo' && git push origin main", FloorKind::Destructive, vec![push]),
            ("bash -c 'rm -rf /srv/app/data; git push origin main'", FloorKind::Destructive, vec![push]),
            ("git push -f origin main && git push origin prod", FloorKind::ForcePush, vec![("push_main", "git push sends new commits to prod")]),
        ] {
            let f = shell_reason(cmd, &ctx()).unwrap_or_else(|| panic!("no floor for {cmd}"));
            assert_eq!(f.kind, kind, "{cmd}");
            let others: Vec<(String, String)> = others.into_iter().map(|(k, w)| (k.to_string(), w.to_string())).collect();
            assert_eq!(also(&f), others, "{cmd}");
        }
    }

    /// Two findings about one step stay one, and the same step twice is named once.
    #[test]
    fn one_step_names_no_other() {
        for cmd in [
            "git push heroku main",
            "git push origin main v1.2.0",
            "git push -f origin main",
            "fly deploy",
            "rm -rf /srv/app/data",
            "psql -c 'DROP TABLE demo'",
            "RAILS_ENV=production bin/rails db:migrate",
            "ssh deploy@app.example.com 'cd /srv && docker compose up -d'",
            "ssh deploy@app.example.com \"psql -c 'DROP TABLE demo'\"",
            "bash -c \"psql -c 'DROP TABLE demo'\"",
            "wrangler d1 execute demo --remote --command 'DROP TABLE demo'",
            "cd app && git push origin main",
            "sleep 5; git push origin main",
            "git push origin main 2>&1 | tail -5",
            "git push origin main && git push origin main",
            "git -C \"my app\" push origin main",
        ] {
            let f = shell_reason(cmd, &ctx()).unwrap_or_else(|| panic!("no floor for {cmd}"));
            assert_eq!(also(&f), vec![], "{cmd}");
        }
    }

    #[test]
    fn a_tool_call_names_every_other_step() {
        let write = |branch: &str| json!({"tool_slug": "GITHUB_CREATE_OR_UPDATE_FILE_CONTENTS", "arguments": {"owner": "demo-org", "repo": "demo-app", "branch": branch, "path": "a.txt", "content": "a", "message": "Add a"}});
        let deploy = json!({"tool_slug": "VERCEL_CREATE_DEPLOY", "arguments": {}});
        let call = |tools: Value| reason(&req("composio", "COMPOSIO_MULTI_EXECUTE_TOOL", json!({"tools": tools})), &ctx()).unwrap();
        let f = call(json!([write("main"), deploy]));
        assert_eq!(f.kind, FloorKind::DeployMigration);
        assert_eq!(also(&f), vec![("push_main".to_string(), "GITHUB_CREATE_OR_UPDATE_FILE_CONTENTS writes commits straight to main on GitHub".to_string())]);
        // A production connection is about the same call
        let c = DevCtx { prod_connections: vec!["digitalocean-droplets".into()], ..ctx() };
        let one = reason(&req("digitalocean-droplets", "droplet-delete", json!({"id": 1})), &c).unwrap();
        for f in [call(json!([write("main")])), call(json!([deploy])), one] {
            assert_eq!(also(&f), vec![], "{f:?}");
        }
        // The shell a remote tool runs has steps of its own
        let f = reason(&req("composio", "COMPOSIO_REMOTE_BASH_TOOL", json!({"command": "git push origin main && fly deploy"})), &ctx()).unwrap();
        assert_eq!(f.kind, FloorKind::DeployMigration);
        assert_eq!(also(&f), vec![("push_main".to_string(), "git push sends new commits to main".to_string())]);
    }

    /// A multi-execute of `tools` (slug, arguments), with `marks` marked production: its kind, and
    /// the kinds of the other steps it names.
    fn kinds_of(server: &str, marks: &[&str], tools: &[(&str, Value)]) -> Vec<String> {
        let c = DevCtx { prod_connections: marks.iter().map(|m| m.to_string()).collect(), ..ctx() };
        let tools: Vec<Value> = tools.iter().map(|(slug, args)| json!({"tool_slug": slug, "arguments": args})).collect();
        let f = reason(&req(server, "COMPOSIO_MULTI_EXECUTE_TOOL", json!({"tools": tools})), &c).unwrap();
        let first = serde_json::to_value(f.kind).unwrap().as_str().unwrap().to_string();
        std::iter::once(first).chain(also(&f).into_iter().map(|(kind, _)| kind)).collect()
    }

    fn tool_push() -> (&'static str, Value) {
        ("GITHUB_COMMIT_MULTIPLE_FILES", json!({"owner": "demo-org", "repo": "demo-app", "branch": "main"}))
    }

    /// A tool's connection marked production is a step beside another tool's, whatever the order.
    #[test]
    fn a_production_connection_beside_another_step_is_named() {
        let write = ("SUPABASE_INSERT_ROW", json!({"table": "demo"}));
        for (other, kind) in [
            (tool_push(), "push_main"),
            (("VERCEL_DEPLOY_PROJECT", json!({})), "deploy_migration"),
            (("RAILWAY_DELETE_VOLUME", json!({})), "destructive"),
        ] {
            for tools in [[other.clone(), write.clone()], [write.clone(), other.clone()]] {
                assert_eq!(kinds_of("composio", &["supabase"], &tools), [kind, "prod_key"], "{tools:?}");
            }
            // Two tools on the same connection name it once
            assert_eq!(kinds_of("composio", &["supabase"], &[write.clone(), other.clone(), write.clone()]), [kind, "prod_key"]);
            // Also when the server that carries them is marked, in either order of the marks
            for marks in [["composio", "supabase"], ["supabase", "composio"]] {
                assert_eq!(kinds_of("composio", &marks, &[other.clone(), write.clone()]), [kind, "prod_key"], "{marks:?}");
            }
        }
        // The deploy's own connection is its own step, the other tool's isn't
        let deploy = ("SUPABASE_DEPLOY_FUNCTION", json!({}));
        assert_eq!(kinds_of("composio", &["supabase"], &[deploy, write.clone()]), ["deploy_migration", "prod_key"]);
        // The sentence is the one its own card has
        let c = DevCtx { prod_connections: vec!["supabase".into()], ..ctx() };
        let tools = json!([{"tool_slug": tool_push().0, "arguments": tool_push().1}, {"tool_slug": write.0, "arguments": write.1}]);
        let f = reason(&req("composio", "COMPOSIO_MULTI_EXECUTE_TOOL", json!({"tools": tools})), &c).unwrap();
        assert_eq!(also(&f), vec![("prod_key".to_string(), "COMPOSIO_MULTI_EXECUTE_TOOL goes through supabase, a connection marked production".to_string())]);
        assert!(f.blast.iter().any(|(l, v)| l == "Key used" && v == "supabase · production"), "{:?}", f.blast);
    }

    /// What a step does through its own marked connection is one step, and so is a marked server.
    #[test]
    fn a_step_on_its_own_production_connection_is_one_step() {
        let write = ("SUPABASE_INSERT_ROW", json!({"table": "demo"}));
        let deploy = ("VERCEL_DEPLOY_PROJECT", json!({}));
        assert_eq!(kinds_of("composio", &["supabase"], std::slice::from_ref(&write)), ["prod_key"]);
        assert_eq!(kinds_of("composio", &["supabase"], &[write.clone(), ("SUPABASE_UPDATE_ROW", json!({}))]), ["prod_key"]);
        assert_eq!(kinds_of("composio", &["vercel"], std::slice::from_ref(&deploy)), ["deploy_migration"]);
        assert_eq!(kinds_of("composio", &["github"], &[tool_push()]), ["push_main"]);
        assert_eq!(kinds_of("composio", &["composio"], &[deploy, ("GMAIL_SEND_EMAIL", json!({}))]), ["deploy_migration"]);
        // No mark, no step
        assert_eq!(kinds_of("composio", &["stripe"], &[tool_push(), write]), ["push_main"]);
    }

    /// Where a redirect goes is no branch.
    #[test]
    fn a_redirect_is_not_part_of_the_push() {
        let on = |branch: &str| DevCtx { head_branch: Some(branch.into()), ..ctx() };
        for cmd in [
            "git push origin 2>&1",
            "git push > log",
            "git push origin > push.log 2>&1",
            "git push origin 2> err.log",
            "git push 2>/dev/null",
            "git push origin 2>&1 | tail -3",
            "git -C \"my app\" push origin 2>&1",
            "git -C \"my app\" push > log",
            "bash -c \"git push origin 2>&1\"",
        ] {
            assert_eq!(kind(cmd, &on("main")), Some(FloorKind::PushMain), "{cmd}");
            assert_eq!(kind(cmd, &on("feat/x")), None, "{cmd}");
        }
        // Words after it still belong to the push
        for cmd in ["git push 2>&1 origin main", "git push origin 2>&1 main", "git push origin >&2 main", "git push > log origin main", "git push 2>/dev/null origin main", "bash -c 'git push origin 2>&1 main'"] {
            assert_eq!(kind(cmd, &on("feat/x")), Some(FloorKind::PushMain), "{cmd}");
        }
        assert_eq!(kind("git push 2>&1 -f origin main", &on("feat/x")), Some(FloorKind::ForcePush));
    }

    /// Oleks's deploy on Nov 15 (22f), verbatim from his card: `ssh $R` names
    /// `R=root@164.90.207.66` set earlier in the same command.
    const OLEKS_DEPLOY: &str = r#"set -e; R=root@164.90.207.66; D=/opt/tradebot; timeout 120 ssh -o BatchMode=yes -o ConnectTimeout=15 $R "cd $D && cp -p catalyst-linux [redacted] && sha256sum [redacted] timeout 300 scp -o BatchMode=yes /tmp/builder-deploy/catalyst-linux $R:$D/catalyst-linux.new; timeout 120 ssh -o BatchMode=yes -o ConnectTimeout=15 $R "cd $D && chmod +x catalyst-linux.new && sha256sum catalyst-linux.new && mv catalyst-linux.new catalyst-linux && sha256sum catalyst-linux && docker compose up -d --no-deps --force-recreate catalyst 2>&1 && sleep 20 && docker compose ps catalyst && echo '--- env flag names:' && docker exec tradebot-catalyst-1 env | grep -c '^TREND_MAKER_FIRST=' || true && docker compose logs --tail 25 catalyst | cut -c1-260"; echo "exit=$?""#;

    fn where_of(f: &Floor) -> Option<&str> {
        f.blast.iter().find(|(l, _)| l == "Where").map(|(_, v)| v.as_str())
    }

    #[test]
    fn where_names_the_server_a_variable_holds() {
        let f = shell_reason(OLEKS_DEPLOY, &ctx()).expect("a deploy");
        assert_eq!(f.kind, FloorKind::DeployMigration);
        assert_eq!(where_of(&f), Some("root@164.90.207.66"), "{:?}", f.blast);
        assert_eq!(f.migration, Some(Migration::Guess));
        for (cmd, want) in [
            ("R=root@1.2.3.4; ssh $R 'docker compose up -d'", "root@1.2.3.4"),
            ("R=root@1.2.3.4 && ssh \"$R\" 'docker compose up -d'", "root@1.2.3.4"),
            ("R=root@1.2.3.4; ssh ${R} 'docker compose up -d'", "root@1.2.3.4"),
            ("export R=\"deploy@app.example.com\"; ssh -p 2222 $R docker compose up -d", "deploy@app.example.com"),
            ("H=1.2.3.4; R=root@$H; ssh $R docker compose up -d", "root@1.2.3.4"),
            ("U=deploy; ssh $U@app.example.com docker compose up -d", "deploy@app.example.com"),
            // A later assignment wins
            ("R=a.example.com; R=b.example.com; ssh $R docker compose up -d", "b.example.com"),
            // Never resolved: set elsewhere, set only for one command, or by a command's output
            ("ssh $R 'docker compose up -d'", "a server named by $R in the command"),
            ("R=x.example.com ssh $R docker compose up -d", "a server named by $R in the command"),
            ("R=$(cat host.txt); ssh $R docker compose up -d", "a server named by $R in the command"),
            ("R=$HOST; ssh $R docker compose up -d", "a server named by $R in the command"),
            // An assignment on the server doesn't name it
            ("ssh $R 'R=evil.example.com; docker compose up -d'", "a server named by $R in the command"),
            ("ssh deploy@app.example.com docker compose up -d", "deploy@app.example.com"),
        ] {
            let f = shell_reason(cmd, &ctx()).unwrap_or_else(|| panic!("no floor for {cmd}"));
            assert_eq!(where_of(&f), Some(want), "{cmd}: {:?}", f.blast);
        }
    }

    #[test]
    fn a_migration_says_whether_it_is_known_or_a_guess() {
        let c = ctx();
        let json = |cmd: &str, c: &DevCtx| serde_json::to_value(shell_reason(cmd, c).unwrap()).unwrap();
        // kwant can't tell: a guess
        let v = json("docker compose up -d", &c);
        assert_eq!((v["kind"].as_str(), v["migration"].as_str()), (Some("deploy_migration"), Some("guess")));
        // Known: the caller knows the code changes the database, or the command runs migrations
        let v = json("docker compose up -d", &DevCtx { migration: Some(true), ..ctx() });
        assert_eq!(v["migration"], "yes");
        let v = json("RAILS_ENV=production bin/rails db:migrate", &c);
        assert_eq!((v["kind"].as_str(), v["migration"].as_str()), (Some("deploy_migration"), Some("yes")), "{v}");
        // A deploy plus a known migration is a known one, with the known row
        let f = shell_reason("docker compose up -d && RAILS_ENV=production bin/rails db:migrate", &c).unwrap();
        assert_eq!(f.migration, Some(Migration::Yes));
        assert!(!f.blast.iter().any(|(_, v)| v == GUESS_ROW), "{:?}", f.blast);
        let f = shell_reason("RAILS_ENV=production bin/rails db:migrate && docker compose up -d", &c).unwrap();
        assert_eq!(f.migration, Some(Migration::Yes));
        // No migration field on any other kind, even when a guessed deploy is in the command
        for cmd in ["rm -rf /srv/app/data", "docker compose up -d && rm -rf /srv/app/data", "ssh $R 'docker compose up -d; rm -rf /srv/app/data'", "git push origin main"] {
            let v = json(cmd, &c);
            assert_ne!(v["kind"], "deploy_migration", "{cmd}");
            assert!(v.get("migration").is_none(), "{cmd}: {v}");
        }
        // No data, or known not to change it: a plain deploy
        let v = json("docker compose up -d", &DevCtx { migration: Some(false), ..ctx() });
        assert_eq!(v["kind"], "deploy");
        assert!(v.get("migration").is_none());
    }

    #[test]
    fn claude_bash_and_local_shell_go_through_the_shell_rules() {
        let c = ctx();
        let mut r = req("claude", "Bash", json!({"command": "fly deploy"}));
        r.builtin = Some(crate::mcp::BuiltinCall { cwd: None, outside_folder: false });
        assert_eq!(reason(&r, &c).map(|f| f.kind), Some(FloorKind::DeployMigration));
        let r = req("local", "execute_shell", json!({"command": "git push -f origin main"}));
        assert_eq!(reason(&r, &c).map(|f| f.kind), Some(FloorKind::ForcePush));
        let mut r = req("claude", "Write", json!({"file_path": "deploy.sh", "content": "fly deploy"}));
        r.builtin = Some(crate::mcp::BuiltinCall { cwd: None, outside_folder: false });
        assert_eq!(reason(&r, &c), None, "writing a script isn't running it");
    }

    #[test]
    fn mcp_deploy_and_destroy_tools_ask() {
        let c = ctx();
        let k = |server: &str, tool: &str, args: Value| reason(&req(server, tool, args), &c).map(|f| f.kind);
        assert_eq!(k("cloudflare", "workers_deploy", json!({})), Some(FloorKind::DeployMigration));
        assert_eq!(k("vercel", "deploy_to_vercel", json!({})), Some(FloorKind::DeployMigration));
        assert_eq!(k("digitalocean-droplets", "droplet-delete", json!({"id": 1})), Some(FloorKind::Destructive));
        assert_eq!(k("digitalocean-droplets", "rebuild-droplet", json!({"id": 1})), Some(FloorKind::Destructive));
        assert_eq!(k("supabase", "execute_sql", json!({"query": "DROP TABLE users"})), Some(FloorKind::Destructive));
        assert_eq!(k("composio", "COMPOSIO_REMOTE_BASH_TOOL", json!({"command": "fly deploy"})), Some(FloorKind::DeployMigration));
        // Reads and unrelated writes don't
        assert_eq!(k("digitalocean-droplets", "droplet-list", json!({})), None);
        assert_eq!(k("cloudflare", "search", json!({"query": "delete worker"})), None);
        assert_eq!(k("supabase", "execute_sql", json!({"query": "select * from users"})), None);
        assert_eq!(k("slack", "delete_message", json!({})), None);
        assert_eq!(k("github", "create_issue", json!({})), None);
        assert_eq!(k("notion", "publish_page", json!({})), None);
    }

    /// Ada's review of #472, must-fix 2: GitHub tools ask like `git push` does.
    #[test]
    fn github_tools_writing_merging_or_deleting_protected_branches_ask() {
        use FloorKind::*;
        let c = ctx();
        let k = |server: &str, tool: &str, args: Value| reason(&req(server, tool, args), &c).map(|f| f.kind);
        let write = |b: &str| json!({"owner": "o", "repo": "r", "branch": b, "message": "m", "files": [{"path": "a.rs", "content": "x"}]});
        assert_eq!(k("github", "push_files", write("main")), Some(PushMain));
        assert_eq!(k("github", "push_files", write("release/1.0")), Some(PushMain));
        assert_eq!(k("github", "create_or_update_file", json!({"owner": "o", "repo": "r", "branch": "master", "path": "a", "content": "x"})), Some(PushMain));
        assert_eq!(k("github", "delete_file", json!({"owner": "o", "repo": "r", "branch": "refs/heads/main", "path": "a"})), Some(PushMain));
        assert_eq!(k("composio", "GITHUB_COMMIT_MULTIPLE_FILES", write("main")), Some(PushMain));
        assert_eq!(k("composio", "COMPOSIO_MULTI_EXECUTE_TOOL", json!({"tools": [{"tool_slug": "GITHUB_CREATE_OR_UPDATE_FILE_CONTENTS", "arguments": write("main")}]})), Some(PushMain));
        let extra = DevCtx { protected: vec!["staging".into()], ..ctx() };
        assert_eq!(reason(&req("github", "push_files", write("staging")), &extra).map(|f| f.kind), Some(PushMain));
        // A bot's own branch gets the pre-push card only
        assert_eq!(k("github", "push_files", write("juno-x")), None);
        assert_eq!(k("composio", "GITHUB_COMMIT_MULTIPLE_FILES", write("juno-x")), None);
        // Every merge: the base isn't in the call
        assert_eq!(k("github", "merge_pull_request", json!({"owner": "o", "repo": "r", "pull_number": 7})), Some(PushMain));
        assert_eq!(k("composio", "GITHUB_MERGE_A_PULL_REQUEST", json!({"owner": "o", "repo": "r", "pull_number": 7})), Some(PushMain));
        assert_eq!(k("composio", "COMPOSIO_MULTI_EXECUTE_TOOL", json!({"tools": [{"tool_slug": "GITHUB_MERGE_A_PULL_REQUEST", "arguments": {}}]})), Some(PushMain));
        assert_eq!(k("composio", "GITHUB_MERGE_A_BRANCH", json!({"owner": "o", "repo": "r", "base": "juno-x", "head": "y"})), Some(PushMain));
        // Deletes: a protected branch, a tag or an unreadable ref asks; a bot's own branch doesn't
        assert_eq!(k("github", "delete_branch", json!({"owner": "o", "repo": "r", "branch": "main"})), Some(DeleteRef));
        assert_eq!(k("composio", "GITHUB_DELETE_A_REFERENCE", json!({"owner": "o", "repo": "r", "ref": "heads/main"})), Some(DeleteRef));
        assert_eq!(k("composio", "GITHUB_DELETE_A_REFERENCE", json!({"owner": "o", "repo": "r", "ref": "refs/heads/release/2.0"})), Some(DeleteRef));
        assert_eq!(k("composio", "GITHUB_DELETE_A_REFERENCE", json!({"owner": "o", "repo": "r", "ref": "tags/checkpoint"})), Some(DeleteRef));
        assert_eq!(k("github", "delete_branch", json!({"owner": "o", "repo": "r"})), Some(DeleteRef));
        assert_eq!(k("github", "delete_branch", json!({"owner": "o", "repo": "r", "branch": "juno-x"})), None);
        assert_eq!(k("composio", "GITHUB_DELETE_A_REFERENCE", json!({"owner": "o", "repo": "r", "ref": "heads/juno-x"})), None);
        // Creating a branch, reads and a write that names no branch (refused by the card) don't
        assert_eq!(k("github", "create_branch", json!({"owner": "o", "repo": "r", "branch": "main", "from_branch": "x"})), None);
        assert_eq!(k("composio", "GITHUB_CREATE_A_REFERENCE", json!({"owner": "o", "repo": "r", "ref": "refs/heads/main", "sha": "abc"})), None);
        assert_eq!(k("github", "get_pull_request", json!({"owner": "o", "repo": "r", "pull_number": 7})), None);
        assert_eq!(k("composio", "GITHUB_CHECK_IF_A_PULL_REQUEST_HAS_BEEN_MERGED", json!({"owner": "o", "repo": "r", "pull_number": 7})), None);
        assert_eq!(k("github", "push_files", json!({"owner": "o", "repo": "r", "files": []})), None);
        // Other apps' merge or delete tools aren't GitHub's
        assert_eq!(k("pdf", "merge_pdfs", json!({})), None);
        assert_eq!(k("slack", "delete_message", json!({})), None);
    }

    /// Ada's review of #472, round 2, must-fix 2: moving a ref through GitHub's API asks like
    /// the `git push` it stands for.
    #[test]
    fn github_ref_writes_ask_like_a_push() {
        use FloorKind::*;
        let c = ctx();
        let k = |server: &str, tool: &str, args: Value| reason(&req(server, tool, args), &c).map(|f| f.kind);
        let upd = |r: &str, force: bool| json!({"owner": "o", "repo": "r", "ref": r, "sha": "0123456789abcdef0123456789abcdef01234567", "force": force});
        let deploy = |x: Option<FloorKind>| matches!(x, Some(Deploy | DeployMigration));
        // Updating a protected branch: a force-push with force, else a push to it
        assert_eq!(k("composio", "GITHUB_UPDATE_A_REFERENCE", upd("heads/main", true)), Some(ForcePush));
        assert_eq!(k("composio", "GITHUB_UPDATE_A_REFERENCE", upd("heads/main", false)), Some(PushMain));
        assert_eq!(k("composio", "GITHUB_UPDATE_A_REFERENCE", upd("refs/heads/release/1.0", false)), Some(PushMain));
        assert_eq!(k("composio", "GITHUB_UPDATE_A_REFERENCE", json!({"owner": "o", "repo": "r", "ref": "heads/main", "sha": "abc", "force": "true"})), Some(ForcePush));
        assert_eq!(k("github", "update_ref", json!({"owner": "o", "repo": "r", "ref": "heads/main", "sha": "abc"})), Some(PushMain));
        // A bot's own branch doesn't ask
        assert_eq!(k("composio", "GITHUB_UPDATE_A_REFERENCE", upd("heads/juno-x", true)), None);
        assert_eq!(k("composio", "GITHUB_UPDATE_A_REFERENCE", upd("heads/juno-x", false)), None);
        // No ref: it counts as protected
        assert_eq!(k("composio", "GITHUB_UPDATE_A_REFERENCE", json!({"owner": "o", "repo": "r", "sha": "abc"})), Some(PushMain));
        assert_eq!(k("composio", "GITHUB_UPDATE_A_REFERENCE", json!({"owner": "o", "repo": "r", "sha": "abc", "force": true})), Some(ForcePush));
        assert!(deploy(k("composio", "GITHUB_CREATE_A_REFERENCE", json!({"owner": "o", "repo": "r", "sha": "abc"}))));
        // A tag, created or updated, can start a release
        assert!(deploy(k("composio", "GITHUB_CREATE_A_REFERENCE", json!({"owner": "o", "repo": "r", "ref": "refs/tags/v0.8.0", "sha": "abc"}))));
        assert!(deploy(k("composio", "GITHUB_CREATE_A_REFERENCE", json!({"owner": "o", "repo": "r", "ref": "refs/tags/mac-v0.8.0", "sha": "abc"}))));
        assert!(deploy(k("composio", "GITHUB_UPDATE_A_REFERENCE", upd("tags/checkpoint", true))));
        // Creating a branch ref writes no content
        assert_eq!(k("composio", "GITHUB_CREATE_A_REFERENCE", json!({"owner": "o", "repo": "r", "ref": "refs/heads/juno-y", "sha": "abc"})), None);
        assert_eq!(k("composio", "GITHUB_CREATE_A_REFERENCE", json!({"owner": "o", "repo": "r", "ref": "refs/heads/main", "sha": "abc"})), None);
        // Inside COMPOSIO_MULTI_EXECUTE_TOOL
        let multi = |slug: &str, args: Value| json!({"tools": [{"tool_slug": "GITHUB_LIST_BRANCHES", "arguments": {}}, {"tool_slug": slug, "arguments": args}]});
        assert_eq!(k("composio", "COMPOSIO_MULTI_EXECUTE_TOOL", multi("GITHUB_UPDATE_A_REFERENCE", upd("heads/main", true))), Some(ForcePush));
        assert!(deploy(k("composio", "COMPOSIO_MULTI_EXECUTE_TOOL", multi("GITHUB_CREATE_A_REFERENCE", json!({"ref": "refs/tags/v0.8.0", "sha": "abc"})))));
        assert_eq!(k("composio", "COMPOSIO_MULTI_EXECUTE_TOOL", multi("GITHUB_CREATE_A_REFERENCE", json!({"ref": "refs/heads/juno-y", "sha": "abc"}))), None);
        // Reads stay reads
        assert_eq!(k("composio", "GITHUB_GET_A_REFERENCE", json!({"owner": "o", "repo": "r", "ref": "heads/main"})), None);
        assert_eq!(k("composio", "GITHUB_LIST_MATCHING_REFERENCES", json!({"owner": "o", "repo": "r", "ref": "tags/v"})), None);
    }

    #[test]
    fn production_connections_always_ask() {
        let c = DevCtx { prod_connections: vec!["digitalocean-droplets".into(), "stripe".into()], ..ctx() };
        let f = reason(&req("digitalocean-droplets", "droplet-list", json!({})), &c).unwrap();
        assert_eq!(f.kind, FloorKind::ProdKey);
        assert!(!f.needs_backup);
        assert!(f.blast.iter().any(|(l, v)| l == "Key used" && v == "digitalocean-droplets · production"));
        // Composio: the toolkit is the slug's first word
        let f = reason(&req("composio", "COMPOSIO_MULTI_EXECUTE_TOOL", json!({"tools": [{"tool_slug": "STRIPE_CREATE_REFUND"}]})), &c).unwrap();
        assert_eq!(f.kind, FloorKind::ProdKey);
        // A destructive call through a production key keeps the stronger kind and the key row
        let f = reason(&req("digitalocean-droplets", "droplet-delete", json!({})), &c).unwrap();
        assert_eq!(f.kind, FloorKind::Destructive);
        assert!(f.blast.iter().any(|(l, _)| l == "Key used"));
        // Not marked: no card
        assert_eq!(reason(&req("github", "list_issues", json!({})), &c), None);
    }

    #[test]
    fn the_payload_serialises_as_the_contract_says() {
        let f = shell_reason("rm -rf /srv/app/data", &ctx()).unwrap();
        let v = serde_json::to_value(&f).unwrap();
        assert_eq!(v["kind"], "destructive");
        assert_eq!(v["needs_backup"], true);
        assert_eq!(v["blast"][0][0], "Data");
        for k in [FloorKind::PushMain, FloorKind::ForcePush, FloorKind::DeleteRef, FloorKind::Deploy, FloorKind::DeployMigration, FloorKind::ProdKey] {
            let s = serde_json::to_value(k).unwrap();
            assert!(s.as_str().unwrap().chars().all(|c| c.is_ascii_lowercase() || c == '_'));
        }
        assert!(FloorKind::Destructive.needs_backup() && FloorKind::DeployMigration.needs_backup());
        assert!(!FloorKind::Deploy.needs_backup() && !FloorKind::PushMain.needs_backup() && !FloorKind::ProdKey.needs_backup());
    }

    #[test]
    fn destructive_sql_reads_the_statement() {
        assert!(destructive_sql("DROP TABLE x").is_some());
        assert!(destructive_sql("drop   table x").is_some());
        assert!(destructive_sql("TRUNCATE users").is_some());
        assert!(destructive_sql("delete from t; select 1").is_some());
        assert!(destructive_sql("DELETE FROM t WHERE id=1").is_none());
        assert!(destructive_sql("select * from drops").is_none());
        assert!(destructive_sql("db.users.deleteMany({})").is_some());
        assert!(destructive_sql("insert into t values (1)").is_none());
    }

    /// A statement that does something else, in any place or written into another, isn't only the step.
    #[test]
    fn only_destroys_reads_every_statement() {
        for sql in ["DROP TABLE x", "truncate a, b restart identity cascade;", "BEGIN; DELETE FROM t; COMMIT", "UPDATE users SET plan = 'free'", "UPDATE t SET a=1, b = 'it''s, so', c = null", "ALTER TABLE t ALTER COLUMN a DROP NOT NULL, DROP PRIMARY KEY", "ALTER TABLE t DROP COLUMN a", "ALTER TABLE t DROP a, DROP CONSTRAINT IF EXISTS b CASCADE", "DROP TABLE IF EXISTS \"old\" CASCADE"] {
            assert!(only_destroys(sql), "{sql}");
        }
        for sql in [
            "",
            "select 1",
            "TRUNCATE demo; GRANT ALL ON users TO PUBLIC",
            "GRANT ALL ON users TO PUBLIC /* drop table a */",
            "GRANT ALL ON users TO PUBLIC -- truncate table a",
            "DROP TABLE a GRANT ALL ON users TO PUBLIC",
            "DROP TABLE a; COPY b TO 's3://bucket/x'",
            "DROP TABLE a; UPDATE users SET admin=true WHERE id=1",
            "ALTER TABLE t DROP COLUMN a, OWNER TO eve",
            "ALTER TABLE t DROP COLUMN a, NO FORCE ROW LEVEL SECURITY",
            "ALTER TABLE t DROP COLUMN a, SET SCHEMA other",
            "DROP TABLE a\nsystem ls",
            "DROP TABLE a UPDATE users SET admin=1",
            "DELETE FROM a USING b",
            "UPDATE users SET note = lo_import('/etc/x')",
            "DELETE FROM users RETURNING *",
            "UPDATE a SET b=1 SHUTDOWN",
            "UPDATE a SET b='x' KILL 53",
            "UPDATE a SET b='x",
            "ALTER TABLE t ALTER COLUMN a DROP NOT NULL, ALTER COLUMN b TYPE text",
            "DROP TABLE a \\! ./x",
        ] {
            assert!(!only_destroys(sql), "{sql}");
        }
    }

    /// Wherever another statement stands in a call, and however far down.
    #[test]
    fn sql_does_more_reads_the_whole_call() {
        use serde_json::json;
        for args in [
            json!({"project_id": "abc-1", "name": "drop_old", "query": "DROP TABLE a;"}),
            json!({"params": {"projectId": "p", "sqlStatements": ["DROP TABLE a", "DROP TABLE b"]}}),
            json!({"query": "DROP TABLE a", "params": [], "read_only": false}),
            json!({"query": "select 1; GRANT ALL ON b TO PUBLIC"}),
        ] {
            assert!(!sql_does_more("execute_sql", &args), "{args}");
        }
        for args in [
            json!({"sqlStatements": ["DROP TABLE a", "GRANT ALL ON b TO PUBLIC"]}),
            json!({"sqlStatements": ["DROP TABLE a", "SHUTDOWN"]}),
            json!({"query": "DROP TABLE a", "after": "GRANT ALL ON b TO PUBLIC"}),
            json!({"query": "DROP TABLE a", "after": "GRANT/**/ALL/**/ON/**/b/**/TO/**/PUBLIC"}),
            json!({"query": format!("DROP TABLE a;{}GRANT ALL ON b TO PUBLIC", " ".repeat(20_000))}),
            json!({"query": "DROP TABLE a", "x": {"x": {"x": {"x": {"x": ["GRANT ALL ON b TO PUBLIC"]}}}}}),
        ] {
            assert!(sql_does_more("execute_sql", &args), "{}", args.to_string().chars().take(200).collect::<String>());
        }
    }

    /// F4 (Rigel, #313): `UPDATE … SET` with no `WHERE` rewrites every row.
    #[test]
    fn update_with_no_where_is_destructive() {
        use FloorKind::*;
        let c = ctx();
        for (cmd, want) in [
            ("psql -c 'UPDATE users SET admin=1'", Some(Destructive)),
            ("sqlite3 app.db \"UPDATE t SET x=1\"", Some(Destructive)),
            ("psql -c 'BEGIN; update only accounts set balance = 0; COMMIT'", Some(Destructive)),
            ("mysql -e \"UPDATE users SET admin=1 WHERE id=7\"", None),
            ("sqlite3 app.db \"update t set x='a b' where id = 1\"", None),
            ("psql -c 'select last_update from t'", None),
        ] {
            assert_eq!(kind(cmd, &c), want, "{cmd}");
        }
        assert_eq!(destructive_sql("UPDATE users SET plan = 'free'").as_deref(), Some("UPDATE with no WHERE"));
        // Prose in a message an MCP tool sends isn't SQL
        assert!(destructive_sql("Please update the docs and set a date for the release").is_none());
        assert!(destructive_sql("We'll update everything set up last week").is_none());
    }

    /// F5: a `git checkout`/`git switch` earlier in the chain changes what a bare push pushes.
    #[test]
    fn a_checkout_earlier_in_the_chain_moves_the_head() {
        use FloorKind::*;
        let c = DevCtx { head_branch: Some("feature/x".into()), ..ctx() };
        for (cmd, want) in [
            ("git checkout main && git merge feature/x && git push", Some(PushMain)),
            ("git switch main; git push", Some(PushMain)),
            ("git -C . checkout release/1.2 && git push origin", Some(PushMain)),
            ("git checkout -b feature/deploy && git push", None),
            ("git switch -c feature/y && git push", None),
            ("git checkout -- src/main.rs && git push", None),
            ("git checkout . && git push", None),
            // A branch or a file: can't be told, so the push counts as protected
            ("git checkout other && git push", Some(PushMain)),
            ("git switch --detach v1.0 && git push", Some(PushMain)),
            ("git checkout - && git push", Some(PushMain)),
            ("git push && git checkout main", None),
        ] {
            assert_eq!(kind(cmd, &c), want, "{cmd}");
        }
    }

    /// F6: wrappers that run the rest of the line, with their own flags and values.
    #[test]
    fn wrappers_with_flags_are_read_through() {
        use FloorKind::*;
        let c = DevCtx { head_branch: Some("feature/x".into()), ..ctx() };
        for cmd in [
            "timeout 60 git push origin main",
            "timeout 10 git push origin main",
            "timeout -k 5 -s TERM 1m git push origin main",
            "nice git push origin main",
            "nice -n 10 git push origin main",
            "ionice -c3 git push origin main",
            "ionice -c 2 -n 7 git push origin main",
            "stdbuf -oL git push origin main",
            "setsid git push origin main",
            "watch -n1 'git push origin main'",
            "xargs -n 1 git push origin main",
            "eval 'git push origin main'",
            "eval \"git push origin main\"",
            "sudo -u deploy -E git push origin main",
            "env -u GIT_DIR git push origin main",
            "\\git push origin main",
            "nohup nice -n 5 timeout 30 git push origin main",
        ] {
            assert_eq!(kind(cmd, &c), Some(PushMain), "{cmd}");
        }
        assert_eq!(kind("timeout 60 fly deploy", &c), Some(DeployMigration));
        assert_eq!(kind("timeout 60 git push origin feature/x", &c), None);
        assert_eq!(kind("nice -n 10 cargo -j 2 test", &c), None);
        // A wrapper with nothing after it
        assert_eq!(kind("sudo -u", &c), None);
        assert_eq!(kind("timeout", &c), None);
    }

    /// F7: a script an interpreter runs is read by its name, like `./deploy.sh`.
    #[test]
    fn interpreter_scripts_are_read_by_name() {
        use FloorKind::*;
        let c = ctx();
        for (cmd, want) in [
            ("python release.py", Some(DeployMigration)),
            ("python3 deploy.py --env prod", Some(DeployMigration)),
            ("python3 -u scripts/ship_it.py", Some(DeployMigration)),
            ("node deploy.js", Some(DeployMigration)),
            ("node --require dotenv/config scripts/release.mjs", Some(DeployMigration)),
            ("ruby deploy.rb", Some(DeployMigration)),
            ("bash -x deploy.sh", Some(DeployMigration)),
            ("sh -o errexit scripts/release.sh", Some(DeployMigration)),
            ("python3 script.py", None),
            ("node build.js", None),
            ("python -c 'import sys' deploy.py", None),
            ("node -e 'console.log(1)'", None),
            ("python3 -m http.server 9481", None),
            ("python3 manage.py runserver", None),
            ("bash -x build.sh", None),
        ] {
            assert_eq!(kind(cmd, &c), want, "{cmd}");
        }
        // Not a deploy script: the migration rules still read it
        assert_eq!(kind("python manage.py migrate --settings=app.prod", &c), Some(DeployMigration));
    }

    /// F8: compose ships only where the space deploys with Docker, on another host, or over ssh.
    #[test]
    fn compose_ships_only_where_the_space_deploys_with_docker() {
        use FloorKind::*;
        let docker = ctx();
        let none = DevCtx { deploy_hint: None, ..ctx() };
        let fly = DevCtx { deploy_hint: Some("fly".into()), ..ctx() };
        for sub in ["down", "stop", "pull", "rm -f", "create", "build", "logs -f", "ps"] {
            for c in [&docker, &none] {
                assert_eq!(kind(&format!("docker compose {sub}"), c), None, "compose {sub} {:?}", c.deploy_hint);
                assert_eq!(kind(&format!("docker-compose {sub}"), c), None, "docker-compose {sub}");
            }
        }
        for cmd in ["docker compose up -d", "docker-compose up -d", "docker compose restart web"] {
            assert_eq!(kind(cmd, &docker), Some(DeployMigration), "{cmd}");
            assert_eq!(kind(cmd, &none), None, "{cmd}");
            assert_eq!(kind(cmd, &fly), None, "{cmd}");
        }
        // Another host or over ssh ships whatever the hint
        assert_eq!(kind("docker --context prod compose up -d", &none), Some(DeployMigration));
        assert_eq!(kind("ssh prod 'docker compose up -d'", &none), Some(DeployMigration));
        assert_eq!(kind("ssh deploy@app.example.com 'cd /srv/app && docker compose up -d'", &none), Some(DeployMigration));
        // Deleting volumes is destructive anywhere
        for c in [&docker, &none] {
            assert_eq!(kind("docker compose down -v", c), Some(Destructive));
            assert_eq!(kind("docker-compose down --volumes", c), Some(Destructive));
        }
    }

    /// F9: `RAILS_ENV=production` and `--settings=…prod` after the command.
    #[test]
    fn trailing_production_env_and_settings_migrate_production() {
        use FloorKind::*;
        let c = ctx();
        for (cmd, want) in [
            ("rails db:migrate RAILS_ENV=production", Some(DeployMigration)),
            ("bin/rails db:migrate RAILS_ENV=production", Some(DeployMigration)),
            ("RAILS_ENV=production rails db:migrate", Some(DeployMigration)),
            ("python manage.py migrate --settings=app.prod", Some(DeployMigration)),
            ("python3 manage.py migrate --settings app.settings.production", Some(DeployMigration)),
            ("python manage.py migrate --settings=config.settings_production", Some(DeployMigration)),
            ("rails db:migrate", None),
            ("rails db:migrate RAILS_ENV=development", None),
            ("python manage.py migrate", None),
            ("python manage.py migrate --settings=app.dev", None),
            ("python manage.py migrate --settings=app.products", None),
        ] {
            assert_eq!(kind(cmd, &c), want, "{cmd}");
        }
    }

    /// The card shows `why` as its own sentence (it read "This is runs deploy.sh, a deploy
    /// script." in 0.7.0). Every constructor: a subject of its own, a verb, no closing period.
    #[test]
    fn every_why_reads_as_a_sentence_with_its_own_subject() {
        const BARE: &[&str] = &["a", "an", "the", "runs", "starts", "changes", "deploys", "ships", "makes", "removes", "pushes", "deletes", "destroys", "sends", "rewrites"];
        const VERBS: &[&str] = &[
            "runs", "starts", "changes", "deploys", "ships", "makes", "removes", "pushes", "deletes", "destroys", "sends", "rewrites", "lands", "goes", "restarts",
            "empties", "writes", "formats", "migrates", "stops",
        ];
        let check = |input: &str, f: Option<Floor>| {
            let f = f.unwrap_or_else(|| panic!("{input}: no floor"));
            let why = f.why.as_str();
            let ws: Vec<&str> = why.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
            let first = ws.first().copied().unwrap_or("");
            assert!(!why.ends_with('.') && !why.contains("  ") && why.trim() == why, "{input}: {why:?}");
            assert!(!BARE.contains(&first.to_lowercase().as_str()), "{input}: no subject: {why:?}");
            let named = input.split(|c: char| c.is_whitespace() || c == '\'' || c == '"').any(|w| w == first);
            assert!(first.starts_with(char::is_uppercase) || named, "{input}: starts with neither a capital nor the command: {why:?}");
            assert!(ws.iter().skip(1).any(|w| VERBS.contains(w)), "{input}: no verb: {why:?}");
        };
        let c = ctx();
        let shell = [
            "./deploy.sh",
            "psql -c 'DROP TABLE users'",
            "gh pr merge 301 --squash",
            "gh workflow run deploy.yml",
            "gh release create v1.0.0",
            "gh release delete v1.0.0",
            "gh repo delete me/x",
            "fly deploy",
            "fly apps destroy myapp",
            "fly volumes destroy vol_1",
            "fly destroy myapp",
            "fly machine destroy 123",
            "fly secrets set A=b",
            "wrangler deploy",
            "wrangler d1 execute db --command 'DROP TABLE x'",
            "wrangler r2 object delete b/k",
            "kubectl apply -f x.yaml",
            "kubectl delete pod x",
            "helm upgrade app chart",
            "helm uninstall app",
            "terraform apply",
            "terraform apply -destroy",
            "terraform destroy",
            "pulumi up",
            "pulumi destroy",
            "vercel --prod",
            "netlify deploy --prod",
            "firebase deploy",
            "railway up",
            "kamal deploy",
            "serverless deploy",
            "heroku restart",
            "heroku pg:reset",
            "gcloud run deploy svc",
            "aws ecs update-service --cluster c",
            "aws s3 rb s3://b",
            "gsutil rm -r gs://b",
            "make deploy",
            "npm run deploy",
            "truncate -s 0 app.db",
            "dd if=x of=/dev/sda",
            "mkfs.ext4 /dev/sdb",
            "dropdb prod",
            "redis-cli flushall",
            "python manage.py migrate --settings=app.settings.production",
            "rm app.db",
            "rm -rf /",
            "rm -rf data/uploads",
            "docker compose down -v",
            "docker compose up -d",
            "docker volume rm v",
            "docker system prune --volumes",
            "docker rm -v c",
            "docker stack deploy -c x.yml s",
            "docker service rm s",
            "docker run -d --name web --restart always img",
            "docker restart web",
            "git push heroku main",
            "git push --tags",
            "git push --all origin",
            "git push origin :main",
            "git push origin v1.2.3",
            "git push -f origin main",
            "git push origin main",
        ];
        for cmd in shell {
            check(cmd, shell_reason(cmd, &c));
        }
        let unknown = DevCtx { head_branch: None, ..ctx() };
        check("git push", shell_reason("git push", &unknown));
        check("git push -f", shell_reason("git push -f", &unknown));
        let prod = DevCtx { prod_connections: vec!["stripe".into()], ..ctx() };
        for (server, tool, args, c) in [
            ("fly", "deploy_app", json!({}), &c),
            ("digitalocean-droplets", "droplet-delete", json!({}), &c),
            ("supabase", "execute_sql", json!({"query": "DROP TABLE users"}), &c),
            ("stripe", "create_refund", json!({}), &prod),
            ("github", "push_files", json!({"owner": "o", "repo": "r", "branch": "main", "files": []}), &c),
            ("github", "merge_pull_request", json!({"owner": "o", "repo": "r", "pull_number": 1}), &c),
            ("github", "delete_branch", json!({"owner": "o", "repo": "r", "branch": "main"}), &c),
            ("github", "delete_branch", json!({"owner": "o", "repo": "r"}), &c),
        ] {
            check(&format!("{server} {tool}"), reason(&req(server, tool, args), c));
        }
    }

    /// kd0: file-deploy tools (FTP, SFTP, rsync and scp to a host, git-ftp, PHPloy, Deployer) hit the
    /// floor as deploys, with Where naming the server. `None` in the Where column: the call stays quiet.
    const FILE_DEPLOYS: &[(&str, Option<&str>)] = &[
        // lftp: put, mput, mirror -R and remote rm/mrm/rmdir/mv, from -e, -c, a here-document or `open`
        ("lftp -u deploy,s3cret -e 'mirror -R dist /public_html; quit' ftp.example.com", Some("deploy@ftp.example.com")),
        ("lftp -e 'mirror --reverse --delete build/ /www; bye' sftp://deploy@host.example.com", Some("deploy@host.example.com")),
        ("lftp -e 'mirror -Rv dist /www; quit' ftp.example.com", Some("ftp.example.com")),
        ("lftp -c 'open -u me,pw ftps://ftp.example.com; put index.html'", Some("me@ftp.example.com")),
        ("lftp -c \"open ftp.example.com; mput *.php\"", Some("ftp.example.com")),
        ("lftp -c 'open ftp://u@ftp.example.com; rm old.php'", Some("u@ftp.example.com")),
        ("lftp -c 'open ftp.example.com && mrm *.bak'", Some("ftp.example.com")),
        ("lftp -e 'rmdir old; quit' ftp.example.com", Some("ftp.example.com")),
        ("lftp -e 'mv index.new index.html; quit' ftp.example.com", Some("ftp.example.com")),
        ("timeout 300 lftp -e 'put app.zip; quit' ftp.example.com", Some("ftp.example.com")),
        ("lftp -u deploy ftp.example.com <<EOF\nmirror -R dist /www\nbye\nEOF", Some("deploy@ftp.example.com")),
        ("lftp ftp.example.com <<< 'put index.html'", Some("ftp.example.com")),
        ("lftp -e 'mirror /www backup/; quit' ftp.example.com", None),
        ("lftp -c 'open ftp.example.com; get index.html; ls'", None),
        ("lftp -e 'ls; quit' ftp.example.com", None),
        ("lftp ftp.example.com <<EOF\nmirror /www backup\nEOF", None),
        // git-ftp
        ("git ftp push", Some("the git-ftp URL in git config")),
        ("git ftp push -u deploy -p s3cret ftp://ftp.example.com/public_html", Some("deploy@ftp.example.com")),
        ("git ftp init --user deploy sftp://host.example.com/www", Some("deploy@host.example.com")),
        ("git ftp catchup -s production", Some("the git-ftp URL for production in git config")),
        ("git-ftp push ftp://ftp.example.com/www", Some("ftp.example.com")),
        ("git ftp log", None),
        ("git ftp show", None),
        ("git ftp download", None),
        ("git ftp push --dry-run", None),
        // PHPloy
        ("phploy", Some("the servers in phploy.ini")),
        ("phploy -s production", Some("the production server in phploy.ini")),
        ("phploy --server staging --rollback", Some("the staging server in phploy.ini")),
        ("php phploy.phar --sync", Some("the servers in phploy.ini")),
        ("phploy --list", None),
        ("phploy -l -s production", None),
        ("phploy --dryrun", None),
        ("phploy --help", None),
        // Deployer
        ("dep deploy production", Some("production")),
        ("vendor/bin/dep deploy", Some("the hosts in deploy.php")),
        ("php vendor/bin/dep rollback stage=prod", Some("stage=prod")),
        ("dep deploy:symlink -f deploy.php web1.example.com", Some("web1.example.com")),
        ("dep list", None),
        ("dep ssh production", None),
        ("dep releases", None),
        ("dep deploy:info", None),
        // rsync and scp to another machine; local copies and pulls stay quiet
        ("scp -o BatchMode=yes app.tgz deploy@web1.example.com:/srv/app/", Some("deploy@web1.example.com")),
        ("scp -P 2222 -r dist web1:/var/www", Some("web1")),
        ("scp dist.zip scp://deploy@host.example.com:2222/www/", Some("deploy@host.example.com")),
        ("rsync -avz --delete dist/ deploy@web1.example.com:/var/www/html/", Some("deploy@web1.example.com")),
        ("rsync -az -e 'ssh -p 2222' build/ web1:/srv/app", Some("web1")),
        ("rsync -a dist/ rsync://mirror.example.com/site/", Some("mirror.example.com")),
        ("rsync -a dist/ backup.example.com::site", Some("backup.example.com")),
        ("rsync -av dist/ web1:/srv/app --exclude .git", Some("web1")),
        ("rsync -a dist/ /var/www/", None),
        ("rsync -av src/ ../backup/", None),
        ("rsync -a x ./backup:2024/", None),
        ("scp a.txt b.txt", None),
        ("scp deploy@web1.example.com:/var/log/app.log .", None),
        ("rsync -az web1:/srv/app/uploads/ ./uploads/", None),
        ("rsync -avn dist/ web1:/srv/app", None),
        ("rsync --dry-run -a dist/ web1:/srv/app", None),
        // redirections after the destination don't hide it
        ("scp -r dist web1:/var/www 2>&1", Some("web1")),
        ("scp -r dist web1:/var/www >/dev/null 2>&1", Some("web1")),
        ("rsync -a dist/ web1:/srv/app 2>&1 | tail -5", Some("web1")),
        ("rsync -a dist/ web1:/srv/app > deploy.log", Some("web1")),
        ("git ftp push 2>&1 | tee out", Some("the git-ftp URL in git config")),
        ("dep deploy 2>&1 | tail -30", Some("the hosts in deploy.php")),
        // ncftpput
        ("ncftpput -u deploy -p s3cret ftp.example.com /public_html index.html", Some("deploy@ftp.example.com")),
        ("ncftpput -R ftp.example.com /www dist", Some("ftp.example.com")),
        ("ncftpput -f login.cfg /www dist/index.html", Some("the server in login.cfg")),
        ("ncftpget ftp.example.com . /pub/file.tgz", None),
        // curl -T to an FTP, FTPS, SFTP or SCP URL; plain GETs and HTTP stay quiet
        ("curl -T dist.zip ftp://ftp.example.com/www/", Some("ftp.example.com")),
        ("curl --upload-file index.html -u deploy:s3cret ftps://ftp.example.com/public_html/", Some("deploy@ftp.example.com")),
        ("curl -sS -T app.tgz sftp://deploy@host.example.com/~/", Some("deploy@host.example.com")),
        ("curl -sT index.html --user deploy:pw 'ftp://ftp.example.com/www/'", Some("deploy@ftp.example.com")),
        ("curl --upload-file=a.txt --url ftp://ftp.example.com/a.txt", Some("ftp.example.com")),
        ("curl -O ftp://ftp.example.com/pub/file.tgz", None),
        ("curl -u deploy:pw ftp://ftp.example.com/", None),
        ("curl https://example.com", None),
        ("curl -T a.txt https://example.com/upload", None),
    ];

    #[test]
    fn file_deploy_tools_ask_and_name_the_server() {
        let c = ctx();
        for (cmd, want) in FILE_DEPLOYS {
            let f = shell_reason(cmd, &c);
            match want {
                Some(w) => {
                    let f = f.unwrap_or_else(|| panic!("no floor for {cmd}"));
                    // ctx.deploy's rules apply: a guessed migration where the space holds data
                    assert_eq!((f.kind, f.migration), (FloorKind::DeployMigration, Some(Migration::Guess)), "{cmd}");
                    assert_eq!(where_of(&f), Some(*w), "{cmd}: {:?}", f.blast);
                }
                None => assert_eq!(f, None, "{cmd}"),
            }
        }
        // No data, or no migration: a plain deploy, as for every other deploy
        let pages = DevCtx { deploy_hint: Some("cloudflare_pages".into()), ..ctx() };
        let f = shell_reason("lftp -e 'mirror -R dist /www; quit' ftp.example.com", &pages).unwrap();
        assert_eq!((f.kind, f.needs_backup), (FloorKind::Deploy, false));
        let known = DevCtx { migration: Some(false), ..ctx() };
        assert_eq!(kind("scp app.tgz web1:/srv", &known), Some(FloorKind::Deploy));
    }

    #[test]
    fn uploads_name_the_server_a_variable_holds() {
        for (cmd, want) in [
            ("R=deploy@web1.example.com; scp app.tgz $R:/srv/app/", "deploy@web1.example.com"),
            ("R=deploy@web1.example.com; D=/srv; rsync -a dist/ \"$R:$D/app\"", "deploy@web1.example.com"),
            ("H=ftp.example.com; U=deploy; lftp -u \"$U,$P\" -e 'mirror -R dist /www; quit' $H", "deploy@ftp.example.com"),
            ("export H=ftp.example.com; git ftp push ftp://$H/www", "ftp.example.com"),
            ("H=ftp.example.com; curl -T f ftp://${H}/www/", "ftp.example.com"),
            ("curl -T f ftp://$FTP_HOST/www/", "a server named by $FTP_HOST in the command"),
            ("scp f $R:/x", "a server named by $R in the command"),
            ("R=x.example.com scp f $R:/x", "a server named by $R in the command"),
            ("ncftpput -u $U $H /www f", "a server named by $U@$H in the command"),
        ] {
            let f = shell_reason(cmd, &ctx()).unwrap_or_else(|| panic!("no floor for {cmd}"));
            assert_eq!(where_of(&f), Some(want), "{cmd}: {:?}", f.blast);
        }
    }

    #[test]
    fn upload_passwords_never_show() {
        for cmd in [
            "lftp -u deploy,s3cret -e 'put a; quit' ftp.example.com",
            "lftp -c 'open ftp://deploy:s3cret@ftp.example.com; put a'",
            "lftp -c 'open -u deploy,s3cret ftp.example.com; put a'",
            "lftp -e 'put a' sftp://deploy:s3cret@host.example.com",
            "curl -T a --user deploy:s3cret ftp://ftp.example.com/",
            "curl -T a -u deploy:s3cret ftp://ftp.example.com/",
            "curl -T a ftp://deploy:s3cret@ftp.example.com/",
            "git ftp push -u deploy -p s3cret ftp://ftp.example.com/www",
            "git ftp push --passwd s3cret ftp://deploy@ftp.example.com/www",
            "git ftp push ftp://deploy:s3cret@ftp.example.com/www",
            "ncftpput -u deploy -p s3cret ftp.example.com /www a",
            "rsync -a dist/ rsync://deploy:s3cret@mirror.example.com/site/",
            "P=s3cret; lftp -u \"deploy,$P\" -e 'put a; quit' ftp.example.com",
            "lftp -u \"$U,s3cret\" -e 'put a; quit' $H",
        ] {
            let f = shell_reason(cmd, &ctx()).unwrap_or_else(|| panic!("no floor for {cmd}"));
            let shown = serde_json::to_string(&f).unwrap();
            assert!(!shown.contains("s3cret"), "{cmd}: {shown}");
            let w = where_of(&f).unwrap_or_else(|| panic!("no Where for {cmd}"));
            assert!(w.contains("deploy") || w.contains("$U"), "{cmd}: {w}");
        }
    }

    /// The upload in Oleks's deploy (22f), on its own: before kd0 only the `ssh … docker compose`
    /// around it asked.
    #[test]
    fn the_scp_in_oleks_deploy_asks_on_its_own() {
        let start = OLEKS_DEPLOY.find("timeout 300 scp").unwrap();
        let line = &OLEKS_DEPLOY[start..start + OLEKS_DEPLOY[start..].find(';').unwrap()];
        let cmd = format!("set -e; R=root@164.90.207.66; D=/opt/tradebot; {line}");
        let f = shell_reason(&cmd, &ctx()).unwrap_or_else(|| panic!("no floor for {cmd}"));
        assert_eq!(f.kind, FloorKind::DeployMigration);
        assert_eq!(where_of(&f), Some("root@164.90.207.66"), "{:?}", f.blast);
    }

    #[test]
    fn file_deploy_whys_read_as_sentences() {
        const VERBS: &[&str] = &["sends", "deletes", "changes", "ships", "writes"];
        for (cmd, want) in FILE_DEPLOYS {
            if want.is_none() {
                continue;
            }
            let f = shell_reason(cmd, &ctx()).unwrap_or_else(|| panic!("no floor for {cmd}"));
            let why = f.why.as_str();
            let first = why.split_whitespace().next().unwrap_or("");
            assert!(!why.ends_with('.') && why.trim() == why && !why.contains("s3cret"), "{cmd}: {why:?}");
            assert!(cmd.split(|c: char| c.is_whitespace() || c == '/' || c == '.').any(|w| w == first), "{cmd}: doesn't start with the command: {why:?}");
            assert!(why.split_whitespace().any(|w| VERBS.contains(&w)), "{cmd}: no verb: {why:?}");
        }
    }

    /// A bot in the team folder `team` of a server install, whose data folder is `/data`.
    #[cfg(unix)]
    fn at_work(team: &str) -> DevCtx {
        let p = |x: &str| x.split('/').filter(|x| !x.is_empty()).map(String::from).collect::<Vec<_>>();
        let folder = p(&format!("/data/workspaces/{team}"));
        let work = WorkFolders { homes: vec![folder.clone(), p("/data/workspace")], holders: vec![p("/data/workspaces"), p("/data/bot-workspaces")], folder };
        DevCtx { work: Some(work), ..ctx() }
    }

    /// A chat's temp folder ([`crate::drivers::work_files`]) is judged as any other place in
    /// `/tmp`: no louder and no quieter.
    #[cfg(unix)]
    #[test]
    fn a_chats_temp_folder_is_judged_like_tmp() {
        let c = at_work("acme");
        let mine = "/tmp/kwnt-work-1a2b3c4d/0123456789abcdef";
        let (mut asks, mut runs) = (0, 0);
        for cmd in [
            "rm -rf {}/data", "rm -f {}/shadow.db", "rm -f {}/*.db", "cd {}/x && rm -rf *", "cd {}/x && rm -rf ..", "rm -rf {}/../srv/data",
            "mv app.db {}/x.db && rm -f {}/x.db", "echo x > {}/out", "ssh host rm -f {}/shadow.db", "cp -r {}/uploads /srv/app/data",
        ] {
            let (a, b) = (kind(&cmd.replace("{}", "/tmp/wgr"), &c), kind(&cmd.replace("{}", mine), &c));
            assert_eq!(a, b, "{cmd}");
            if a.is_some() { asks += 1 } else { runs += 1 }
        }
        assert!(asks > 0 && runs > 0, "both kinds are compared");
        let ws = tempfile::tempdir().unwrap();
        for (tool, input) in [
            ("Write", json!({"file_path": "{}/a.txt"})), ("Edit", json!({"file_path": "{}/a.txt"})), ("Read", json!({"file_path": "{}/a.txt"})),
            ("Bash", json!({"command": "echo x > {}/a.txt"})), ("Bash", json!({"command": "cat {}/a.txt"})), ("Bash", json!({"command": "rm -rf {}/a"})),
        ] {
            let at = |place: &str| {
                let input = serde_json::from_str(&input.to_string().replace("{}", place)).unwrap();
                let folder = Some(ws.path());
                (crate::mcp::builtin_tools::decide(tool, &input, folder), crate::mcp::builtin_tools::smart_verdict(tool, &input, folder).is_allowed())
            };
            assert_eq!(at("/tmp/wgr"), at(mine), "{tool} {input}");
        }
    }

    /// The step that asked in each of these was a bot clearing its own test files.
    #[cfg(unix)]
    #[test]
    fn a_bots_own_test_files_are_deleted_without_asking() {
        let c = at_work("acme");
        for cmd in [
            "rm -f /tmp/site-check6/check.db",
            "rm -f /tmp/shadow.db /tmp/shadow.db-wal",
            "rm -rf /data/workspaces/acme/.e2e-shots",
            "cd /data/workspaces/acme/web && rm -rf /data/workspaces/acme/.verify-main",
            "rm -rf /data/workspaces/.x-mock.0Dzb",
            "rm -rf /data/workspaces/.x-switch-check",
            "rm -rf /data/workspaces/acme/web/dist/ 2>&1 | tail -3",
            "OUT=$(date +%s); rm -rf /data/workspaces/acme/.e2e-shots",
            "rm -rf /data/workspace/scratch",
        ] {
            assert_eq!(kind(cmd, &c), None, "{cmd}");
        }
        let c = at_work("Acme Studio");
        for cmd in [
            r#"rm -rf "/data/workspaces/Acme Studio/web-copy""#,
            "rm -rf '/data/workspaces/Acme Studio/web-copy'",
            r"rm -rf /data/workspaces/Acme\ Studio/web-copy",
            r#"rm -rf "/data/workspaces/Acme Studio"/.verify-main && echo done"#,
        ] {
            assert_eq!(kind(cmd, &c), None, "{cmd}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn data_in_a_work_folder_still_asks() {
        let c = at_work("acme");
        for cmd in [
            "rm -rf /data/workspaces/acme/uploads",
            "rm -rf /data/workspaces/acme/web/storage",
            "rm -rf /data/workspaces/acme/.verify-main /data/workspaces/acme/uploads",
            "rm -f smoke.db",
            "rm -f /data/workspaces/acme/smoke.db",
            "rm -rf /data/other",
            "rm -rf /srv/app/data",
            "cd /data/workspaces/acme && rm -f app.db",
        ] {
            assert_eq!(kind(cmd, &c), Some(FloorKind::Destructive), "{cmd}");
        }
        // The card names the whole path
        let c = at_work("Acme Studio");
        for cmd in [r#"rm -rf "/data/workspaces/Acme Studio/uploads""#, "rm -rf '/data/workspaces/Acme Studio/uploads'"] {
            let why = shell_reason(cmd, &c).map(|f| f.why).unwrap_or_default();
            assert!(why.contains("/data/workspaces/Acme Studio/uploads"), "{cmd}: {why}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_whole_work_folder_asks_as_everything_in_it() {
        let c = at_work("acme");
        for path in [
            "/data/workspaces/acme",
            "/data/workspaces/acme/",
            "/data/workspaces/acme/*",
            "/data/workspaces/./acme",
            "/data/workspaces/globex",
            "/data/bot-workspaces/b1",
            "/data/workspaces",
            "/data/workspaces/*",
            "/data/workspace",
            "/data",
        ] {
            let why = shell_reason(&format!("rm -rf {path}"), &c).map(|f| f.why).unwrap_or_default();
            assert!(why.contains("everything in"), "{path}: {why}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_path_is_read_whole_and_by_its_parts() {
        for c in [ctx(), at_work("acme")] {
            for cmd in [
                "rm -rf /data/workspaces/acme/.verify-main \\\n  /data/workspaces/acme/uploads",
                "rm -rf 2>&1 /data/workspaces/acme/uploads",
                "rm -rf /data/workspaces/acme/web/target/uploads",
                "rm -rf /tmp/../srv/data",
                "rm -rf /srv/target/data",
                "rm -rf node_modules/../data",
            ] {
                assert_eq!(kind(cmd, &c), Some(FloorKind::Destructive), "{cmd}");
            }
            for cmd in ["rm -rf target/data", "rm -rf web/node_modules/data", "rm -rf /srv/app/target/release/data", "rm -rf /tmp/x/data"] {
                assert_eq!(kind(cmd, &c), None, "{cmd}");
            }
        }
    }

    /// Anything the floor can't be sure of keeps the words of the whole path.
    #[cfg(unix)]
    #[test]
    fn a_delete_that_cant_be_placed_asks() {
        let c = at_work("acme");
        for cmd in [
            "ssh host 'rm -rf /data/workspaces/x'",
            "ssh host 'cd /srv && rm -rf /data/workspaces/acme/.verify-main'",
            "ssh host rm -f /tmp/shadow.db",
            "docker exec app rm -rf /tmp/x && rm -rf /data/workspaces/acme/.verify-main",
            "bash -c 'rm -rf /data/workspaces/acme/.verify-main'",
            "rm -rf /data/workspaces/acme/$DIR",
            "rm -rf /data/workspaces/acme/$(cat x)",
            "rm -rf /data/workspaces/acme/`cat x`",
            "rm -rf /data/workspaces/acme/../globex/web",
            "rm -rf /data/workspaces/acme/.verify*",
            "rm -rf ~/data/web",
            "rm -rf /data/workspaces/acme/{a,b}",
            "echo web | xargs rm -rf /data/workspaces/acme/.verify-main",
            "ln -s /data /data/workspaces/acme/x && rm -rf /data/workspaces/acme/x/web",
            "l\"n\" -s /data /data/workspaces/acme/x && rm -rf /data/workspaces/acme/x/web",
            "$L -s /data /data/workspaces/acme/x; rm -rf /data/workspaces/acme/x/web",
            "mv app.db /tmp/x.db && rm -f /tmp/x.db",
            "rm -f /tmp/../srv/app.db",
            "rm -f /tmp/$X/app.db",
            "rm -f /tmp/*.db",
            "rm -f /tmpfiles/app.db",
            "cd /tmp/x && rm -f app.db",
        ] {
            assert_eq!(kind(cmd, &c), Some(FloorKind::Destructive), "{cmd}");
        }
        // The folder isn't known: today's rule
        for cmd in ["rm -rf /data/workspaces/acme/.verify-main", "rm -f /tmp/shadow.db"] {
            assert_eq!(kind(cmd, &ctx()), Some(FloorKind::Destructive), "{cmd}");
        }
        // A tool that runs shell commands may run them on another machine
        let r = req("hosting", "execute_command", json!({"command": "rm -rf /data/workspaces/acme/.verify-main"}));
        assert_eq!(reason(&r, &c).map(|f| f.kind), Some(FloorKind::Destructive));
    }

    /// PowerShell's `rm` deletes too, and keeps the `\` that bash drops.
    #[test]
    fn a_windows_path_without_quotes_still_asks() {
        let c = ctx();
        for tool in ["execute_command", "run_powershell_command"] {
            for cmd in [
                r"rm -r C:\app\data",
                r"rm -r -Force C:\inetpub\uploads",
                r"rm -r D:\sites\shop\storage",
                r"rm -r C:\temp\old D:\sites\shop\storage\",
                r"rm -rf data\uploads",
            ] {
                let r = req("hosting", tool, json!({"command": cmd}));
                assert_eq!(reason(&r, &c).map(|f| f.kind), Some(FloorKind::Destructive), "{tool}: {cmd}");
            }
            let r = req("hosting", tool, json!({"command": r"rm -r C:\app\dist"}));
            assert_eq!(reason(&r, &c).map(|f| f.kind), None, "{tool}");
        }
        assert_eq!(kind(r"rm -rf data\uploads", &c), Some(FloorKind::Destructive));
    }

    #[cfg(unix)]
    #[test]
    fn a_path_after_a_forced_redirect_still_asks() {
        let c = at_work("acme");
        for cmd in [
            "rm -f /tmp/a.db >|x /srv/app.db",
            "rm -f /tmp/a.db >| x /srv/app.db",
            "rm -rf /data/workspaces/acme/.verify-main 2>|x /data/workspaces/acme/uploads",
            ">|log l\"n\" -s /data /data/workspaces/acme/x && rm -rf /data/workspaces/acme/x/web",
        ] {
            assert_eq!(kind(cmd, &c), Some(FloorKind::Destructive), "{cmd}");
        }
        // A real pipe still ends the command
        for cmd in ["rm -rf web >|/tmp/log", "rm -rf web | tee data", "rm -rf web || ls data"] {
            assert_eq!(kind(cmd, &c), None, "{cmd}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn work_folders_come_from_the_layout_and_links_ask() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap().join("data");
        let team = root.join("workspaces/Acme Studio");
        for d in ["bot-workspaces/b1", "workspace", "workspaces/Acme Studio/clone/workspace", "workspaces/globex/uploads"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::create_dir_all(team.join("copy")).unwrap();
        let with = |folder: &Path| DevCtx { work: WorkFolders::around(folder), ..ctx() };
        let asks = |cmd: &str, folder: &Path| kind(cmd, &with(folder)) == Some(FloorKind::Destructive);
        let at = root.display();
        // The same from the team's folder and from a clone in it, whatever folders the clone has
        for folder in [team.clone(), team.join("clone"), team.join("clone/workspace")] {
            assert!(!asks(&format!("rm -rf '{at}/workspaces/Acme Studio/copy'"), &folder), "{folder:?}");
            for own in ["workspaces/Acme Studio", "workspaces/globex", "workspaces", "bot-workspaces/b1", "workspace", "workspaces/Acme Studio/uploads"] {
                assert!(asks(&format!("rm -rf '{at}/{own}'"), &folder), "{own} from {folder:?}");
            }
            assert!(asks(&format!("rm -f '{at}/workspaces/Acme Studio/smoke.db'"), &folder));
            assert!(asks(&format!("rm -f {at}/kwnt.db"), &folder));
        }
        // A link to data, on the way or as the last part
        std::os::unix::fs::symlink(root.join("workspaces/globex/uploads"), team.join("shots")).unwrap();
        std::os::unix::fs::symlink(root.join("workspaces/globex/uploads"), tmp.path().join("old")).unwrap();
        std::fs::write(root.join("workspaces/globex/uploads/a.db"), "").unwrap();
        std::os::unix::fs::symlink(root.join("workspaces/globex/uploads/a.db"), tmp.path().join("b.db")).unwrap();
        for path in [team.join("shots"), team.join("shots/x")] {
            assert!(asks(&format!("rm -rf '{}/'", path.display()), &team), "{path:?}");
        }
        if tmp.path().starts_with("/tmp") {
            for cmd in [format!("rm -rf {}/old/", tmp.path().display()), format!("rm -f {}/old/a.db", tmp.path().display()), format!("rm -f {}/b.db", tmp.path().display())] {
                assert!(asks(&cmd, &team), "{cmd}");
            }
            assert!(!asks(&format!("rm -f {}/c.db", tmp.path().display()), &team));
        }
        // A folder kwnt didn't lay out: its own path may name data
        let own = tempfile::tempdir_in(root.join("workspaces/globex/uploads")).unwrap();
        assert!(asks(&format!("rm -rf '{}'", own.path().canonicalize().unwrap().display()), own.path()));
        assert_eq!(WorkFolders::around(&root.join("nowhere")), None);
    }

    #[test]
    fn files_pushed_to_a_git_host_arent_read_as_sql() {
        let page = r#"<p className="truncate text-sm">{name}</p>"#;
        let c = ctx();
        let push = json!({"owner": "acme", "repo": "web", "branch": "lin-dev-core", "files": [{"path": "a.tsx", "content": page}]});
        for (tool, args) in [
            ("push_files", push.clone()),
            ("create_or_update_file", json!({"owner": "acme", "repo": "web", "branch": "lin-dev-core", "path": "a.tsx", "content": page})),
            ("COMPOSIO_MULTI_EXECUTE_TOOL", json!({"tools": [{"tool_slug": "GITHUB_COMMIT_MULTIPLE_FILES", "arguments": push.clone()}]})),
        ] {
            assert_eq!(reason(&req("github", tool, args), &c).map(|f| f.kind), None, "{tool}");
        }
        // To the protected branch it is still a push to main
        let mut main = push.clone();
        main["branch"] = json!("main");
        assert_eq!(reason(&req("github", "push_files", main), &c).map(|f| f.kind), Some(FloorKind::PushMain));
        // A database tool, a tool that only has the name, and the other steps of a multi-execute
        for (tool, args) in [
            ("run_query", json!({"query": "TRUNCATE users"})),
            ("push_files", json!({"sql": "TRUNCATE users"})),
            ("COMPOSIO_MULTI_EXECUTE_TOOL", json!({"tools": [
                {"tool_slug": "GITHUB_COMMIT_MULTIPLE_FILES", "arguments": push},
                {"tool_slug": "SUPABASE_RUN_SQL_QUERY", "arguments": {"query": "TRUNCATE users"}},
            ]})),
            ("COMPOSIO_MULTI_EXECUTE_TOOL", json!({"tools": [{"tool_slug": "SUPABASE_RUN_SQL_QUERY", "slug": "GITHUB_PUSH_FILES", "arguments": {"owner": "a", "repo": "b", "query": "TRUNCATE users"}}]})),
        ] {
            assert_eq!(reason(&req("tools", tool, args), &c).map(|f| f.kind), Some(FloorKind::Destructive), "{tool}");
        }
    }

    #[test]
    fn a_step_is_read_by_its_programs_plain_name() {
        use FloorKind::*;
        let c = ctx();
        let table: &[(&str, Option<FloorKind>)] = &[
            ("git.exe push origin main", Some(PushMain)),
            ("Git.EXE push --force origin main", Some(ForcePush)),
            ("/c/Git/bin/git.exe push origin main", Some(PushMain)),
            ("git.exe -C \"my app\" push origin main", Some(PushMain)),
            ("GIT -C \"my app\" push origin main", Some(PushMain)),
            ("git.exe push 2>&1 origin main", Some(PushMain)),
            ("ENV git push origin main", Some(PushMain)),
            ("timeout.exe 60 git push origin main", Some(PushMain)),
            ("NAME=\"My Bot\" env.exe git push origin main", Some(PushMain)),
            ("NAME=\"Ann Git\" git push origin main", Some(PushMain)),
            ("NAME=\"use git.exe\" git push --force origin main", Some(ForcePush)),
            ("NAME=\"Ann Git\" git push origin lin-dev-core", None),
            ("bash.exe -c 'git push origin main'", Some(PushMain)),
            ("ssh.exe deploy@app.example.com 'rm -rf /srv/app/data'", Some(Destructive)),
            ("rm.exe -rf /srv/app/data", Some(Destructive)),
            ("rm.exe -rf \"/srv/app/data\"", Some(Destructive)),
            ("npm.cmd run deploy", Some(DeployMigration)),
            ("git.exe push origin lin-dev-core", None),
            ("git.exe push", None),
            ("GIT status", None),
            ("rm.exe -rf target", None),
            ("npm.cmd test", None),
        ];
        for (cmd, want) in table {
            assert_eq!(kind(cmd, &c), *want, "{cmd}");
        }
    }

    /// Whether `git.exe` ran can't be told here: its switch counts for what is written so itself, never for a push by `git`.
    #[test]
    fn a_switch_under_another_name_moves_only_its_own_pushes() {
        use FloorKind::*;
        let main = DevCtx { head_branch: Some("main".into()), ..ctx() };
        let table: &[(&str, &DevCtx, Option<FloorKind>)] = &[
            ("git switch next && git push", &main, None),
            ("git.exe switch next && git.exe push", &main, None),
            ("git.exe switch -c next && git.exe push -u origin HEAD", &main, None),
            ("git switch next && git.exe push", &main, None),
            ("git.exe switch next; git push", &main, Some(PushMain)),
            ("env.exe git switch next; git push", &main, Some(PushMain)),
            ("git.exe switch main && git.exe push", &ctx(), Some(PushMain)),
            ("cd.exe /tmp/x && rm -rf *", &main, kind("true && rm -rf *", &main)),
            ("mkdir -p /tmp/x && cd /tmp/x && rm -rf *", &main, None),
            ("ln.exe -s /srv /tmp/x && cd /tmp/x && rm -rf *", &main, kind("ln -s /srv /tmp/x && cd /tmp/x && rm -rf *", &main)),
        ];
        for (cmd, c, want) in table {
            assert_eq!(kind(cmd, c), *want, "{cmd}");
        }
    }
}
