//! git-fetch-connection: a bot's `git fetch` from github.com reads with the GitHub account
//! connected in Apps & accounts, the way its `git push` already sends ([`super::connected_push`]).
//!
//! Dec 18 live watch (song-studio): pushes went through the connection, but every `git fetch`,
//! `git pull` and `git ls-remote` failed with "could not read Username for 'https://github.com'"
//! (11 failed steps since Dec 14). StudioFrontend couldn't branch from GitHub's `main`, built on a
//! stale base instead, and StudioLead asked the person three times in six minutes to "reconnect
//! GitHub", which was connected all along.
//!
//! **How the token travels.** Never through the bot. kwant fetches every branch of the repo into a
//! throwaway mirror under `<data>/dev/<space>/` with the connection's token as an
//! `http.<origin>/.extraheader` in that git's own environment ([`git::Repo::fetch_heads_with`],
//! the same safe call as [`git::push_as`]), then copies the branches the bot asked for from the
//! mirror's path into the bot's repo with a plain local fetch that has no token at all
//! ([`git::Repo::fetch_from_mirror`]). The mirror is deleted when the fetch ends. The bot gets one
//! line in place of git's output, as for a push ([`Fetched::bash_command`]).
//!
//! **When it applies:** only the pinned shapes ([`parse`]): `[cd <dir> && ...] git fetch [-q]
//! [--prune] [<remote> [<branch>...]]` and `git pull --ff-only [-q] [<remote> [<branch>]]`, maybe
//! after a few looks (`ls;`, `git status &&`: [`look`]), with `2>&1`, and followed by more of the
//! bot's command after `&&` or `;` (the looks and the rest run as written), in a Dev mode space,
//! by a bot with an active GitHub server, from a remote whose fetch address is a plain https
//! `github.com/<owner>/<repo>` (no user or token in it, after the repo's own `insteadOf` rules), on
//! a server whose own git has no login for github.com.
//!
//! **Everything else that names a fetch** (every-fetch-uses-the-connection): [`lend`]. The lists
//! above always missed the next way a bot writes it, so kwant no longer reads those commands: it
//! fills the mirror the same way, and the bot's command runs unchanged with one setting for git
//! that says "GitHub's address of this repo is that folder" ([`Lent::command`]). There is no
//! token in the command, its environment or the mirror. The setting is a file beside the mirror
//! that git includes: once the command has ended both are gone, git skips an include that isn't
//! there, and whatever still runs asks GitHub as it always has.

use super::connected_push::{basic, github_repo, github_token};
use super::git::{self, Auth, GitError, Repo};
use super::prepush::{pushes_in, Parsed};
use crate::server::AppState;
use std::path::{Path, PathBuf};

/// The most branches one pinned fetch may name.
const MAX_BRANCHES: usize = 10;
/// The most branches the bot's line lists by name.
const LISTED: usize = 10;

/// A fetch [`parse`] read: what kwant fetches, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedFetch {
    /// Where git runs, relative to the bot's folder (its `cd`s and `-C`s applied).
    pub dir: PathBuf,
    /// The remote's name (`origin` when the bot named none).
    pub remote: String,
    /// The branches named; empty for every branch.
    pub branches: Vec<String>,
    /// `--prune`/`-p`: remote-tracking branches GitHub no longer has are dropped.
    pub prune: bool,
    /// `-q`/`--quiet` (only the merge of a pull is told).
    pub quiet: bool,
    /// `git pull --ff-only`: the fetch, then the bot's own `git merge --ff-only`.
    pub pull: bool,
    /// Where the bot's shell is after its `cd`s (relative to the folder), when it had any: the
    /// rest of its command runs there.
    pub cd: Option<PathBuf>,
    /// What the bot's command does after the fetch, as written, from its `&&` or `;` on (Rigel
    /// R1: `git fetch origin main && git checkout -b x origin/main`). It runs as the bot's own.
    pub rest: Option<String>,
}

/// A word git gets as is: no quote, `$`, glob, redirect, pipe or `&` in it.
fn plain(w: &str) -> bool {
    !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '@' | '+' | ':'))
}

/// A remote's name: what [`git::Repo::fetch_url_of`] takes.
fn remote_name(r: &str) -> bool {
    !r.is_empty() && r.len() <= 64 && !r.starts_with(['-', '.']) && r.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// A branch the bot names: a plain branch name, never a refspec (`a:b`, `+a`), a ref outside
/// `refs/heads/` or `HEAD`. `refs/heads/<b>` is read as `<b>`.
fn branch_name(w: &str) -> Option<String> {
    let b = w.strip_prefix("refs/heads/").unwrap_or(w);
    let ok = !b.starts_with(['-', '+']) && !b.contains(':') && !b.starts_with("refs/") && b != "HEAD" && b != "@" && super::routes::valid_branch(b);
    ok.then(|| b.to_string())
}

/// How many words the filter at the end of `w` takes: `| tail -<n>` or `| head -<n>` (`-n <n>`
/// too); 0 without one.
fn filter_words(w: &[&str]) -> usize {
    fn digits(n: &str) -> bool {
        !n.is_empty() && n.len() <= 6 && n.chars().all(|c| c.is_ascii_digit())
    }
    match w {
        [.., "|", "tail" | "head", "-n", n] if digits(n) => 4,
        [.., "|", "tail" | "head", n] if n.strip_prefix('-').is_some_and(digits) => 3,
        _ => 0,
    }
}

/// fetch-after-a-look-uses-the-connection: a segment that only looks around, so it may stand before
/// the fetch: `ls`, `pwd`, `date`, `git status`, `git remote -v`, `git branch` (listing) or `git
/// log`, plain words only, maybe with `2>/dev/null` or `2>&1`, then one `| head -<n>` or `| tail
/// -<n>`. It runs as the bot wrote it ([`Fetched::before`]). kwant's fetch goes first, so
/// nothing here may change what a fetch reads or what the bot meant by the state before it: `git
/// branch <name>`, `git remote set-url`, `date <time>` and `git log --output` are not looks.
fn look(segment: &str) -> bool {
    // The shell's own blanks only: any other space is part of a word, and no such word is plain
    let mut w: Vec<&str> = segment.split([' ', '\t']).filter(|w| !w.is_empty()).collect();
    w.truncate(w.len() - filter_words(&w));
    if matches!(w.last(), Some(&("2>/dev/null" | "2>&1"))) {
        w.pop();
    }
    if !w.iter().all(|w| plain(w)) {
        return false;
    }
    match w.as_slice() {
        ["ls", ..] | ["pwd"] | ["pwd", "-P" | "-L"] | ["date"] | ["date", "-u"] | ["git", "status", ..] | ["git", "remote", "-v"] => true,
        ["git", "branch", a @ ..] => a.iter().all(|a| matches!(*a, "-a" | "-r" | "-v" | "-vv" | "-av" | "-avv" | "-rv" | "--all" | "--remotes" | "--list" | "--show-current")),
        // git takes a long option cut short (`--outp`), so of those with an `o` only `--oneline`
        ["git", "log", a @ ..] => !a.iter().any(|a| a.starts_with("--o") && *a != "--oneline"),
        _ => false,
    }
}

/// `command` when it starts with one fetch kwant may run for the bot, in `folder` (the bot's
/// folder for the turn, set by the host): `[cd <dir> && ...] [git -C <dir>] git fetch [-q|--quiet]
/// [-p|--prune] [<remote> [<branch>...]] [2>&1]` or `git pull --ff-only [-q|--quiet] [<remote>
/// [<branch>]] [2>&1]`, plain words only (a `cd` may quote its path or escape its spaces:
/// [`super::prepush::quoted_cd`]), each `cd` inside the folder (`sleep <n>`, `true` and `:`
/// before it are dropped). A few looks may stand before it too ([`look`]; [`parse_with_looks`] keeps
/// them). The fetch may start with `timeout <n>[s]` and end in `| tail -<n>` or `| head -<n>` (`-n
/// <n>` too), which kwant drops (Ada's addendum: 7 of the 9 live failed steps, Dec 14-18, had
/// these shapes). Whatever follows the fetch's `&&` or `;` is kept as written in
/// [`PinnedFetch::rest`]. `None` for anything else (another flag, a refspec, a pipe, `$`, `||`),
/// which runs as the bot wrote it.
pub fn parse(command: &str, folder: &Path) -> Option<PinnedFetch> {
    parse_with_looks(command, folder).map(|(p, _)| p)
}

/// [`parse`], and what the bot's command does before the fetch when a [`look`] is in it: as
/// written, its `cd`s included, up to and with the last `&&` or `;` (`cd app; ls;`).
fn parse_with_looks(command: &str, folder: &Path) -> Option<(PinnedFetch, Option<String>)> {
    if super::prepush::odd_space(command) || command.len() > 1000 {
        return None;
    }
    let root = folder.canonicalize().ok()?;
    let mut here = PathBuf::new();
    let mut cd = false;
    let enter = |d: &str, here: &mut PathBuf| -> Option<()> {
        if super::prepush::has_parent(d) {
            return None;
        }
        *here = super::prepush::moved(Some(root.as_path()), here.as_path(), d)?;
        Some(())
    };
    let step = |d: &str, here: &mut PathBuf| if plain(d) && !d.contains(':') { enter(d, here) } else { None };
    // The segments before the fetch are plain words, a [`look`] or a quoted `cd` with neither in
    // its path ([`super::prepush::quoted_cd`]), so the first `&&` or `;` after each is the shell's
    // own (never inside quotes)
    let mut pos = 0;
    // A look came before; one came since the last `;`, so what follows it runs only if it worked
    let (mut looked, mut depends) = (false, false);
    let (mut w, rest) = loop {
        let tail = &command[pos..];
        let cut = [tail.find("&&"), tail.find(';')].into_iter().flatten().min();
        let seg = tail[..cut.unwrap_or(tail.len())].trim_matches([' ', '\t']);
        let mut w: Vec<&str> = seg.split_whitespace().collect();
        // Ada's addendum (Dec 16-18 live steps): `timeout <n>[s] git fetch ...`; kwant's fetch
        // keeps its own limit
        let timeout = match w.as_slice() {
            ["timeout", n, "git", ..] => {
                let n = n.strip_suffix('s').unwrap_or(*n);
                !n.is_empty() && n.len() <= 5 && n.chars().all(|c| c.is_ascii_digit())
            }
            _ => false,
        };
        if timeout {
            w.drain(..2);
        }
        let quoted = super::prepush::quoted_cd(seg);
        match w.as_slice() {
            // `ls x && cd app; git fetch`: where the fetch runs depends on the look
            ["cd", ..] if depends => return None,
            _ if quoted.is_some() => {
                enter(&quoted?, &mut here)?;
                cd = true;
            }
            _ if look(seg) => (looked, depends) = (true, true),
            ["sleep", n] if n.chars().all(|c| c.is_ascii_digit()) => {}
            ["true" | ":"] => {}
            ["cd", d] => {
                step(d, &mut here)?;
                cd = true;
            }
            ["git", ..] => {
                let rest = cut.map(|c| tail[c..].trim()).filter(|r| !r.trim_start_matches(['&', ';']).trim().is_empty());
                break (w.clone(), rest.map(str::to_string));
            }
            _ => return None,
        }
        let c = cut?;
        let and = tail[c..].starts_with("&&");
        depends &= and;
        pos += c + if and { 2 } else { 1 };
    };
    let shell = cd.then(|| here.clone());
    let before = looked.then(|| command[..pos].trim().to_string());
    // `... [2>&1] | tail -<n>` (or `head`, `-n <n>`): kwant prints one line, so the filter
    // changes nothing. Any other pipe runs as written.
    w.truncate(w.len() - filter_words(&w));
    if w.last() == Some(&"2>&1") {
        w.pop();
    }
    if w.len() >= 3 && w[0] == "git" && w[1] == "-C" {
        step(w[2], &mut here)?;
        w.drain(1..3);
    }
    if !super::prepush::stays_inside(Some(root.as_path()), &here) {
        return None;
    }
    let (pull, args) = match w.as_slice() {
        ["git", "fetch", a @ ..] => (false, a),
        ["git", "pull", a @ ..] => (true, a),
        _ => return None,
    };
    let (mut quiet, mut prune, mut ff_only) = (false, false, false);
    let mut words = Vec::new();
    for a in args {
        if !plain(a) {
            return None;
        }
        match *a {
            "-q" | "--quiet" => quiet = true,
            "-p" | "--prune" if !pull => prune = true,
            "--ff-only" if pull => ff_only = true,
            a if a.starts_with('-') => return None,
            a => words.push(a),
        }
    }
    if pull && (!ff_only || words.len() > 2) {
        return None;
    }
    let remote = match words.first() {
        Some(r) if remote_name(r) => r.to_string(),
        Some(_) => return None,
        None => "origin".to_string(),
    };
    let branches: Vec<String> = words.iter().skip(1).map(|w| branch_name(w)).collect::<Option<_>>()?;
    if branches.len() > MAX_BRANCHES {
        return None;
    }
    let mut seen = Vec::new();
    for b in branches {
        if !seen.contains(&b) {
            seen.push(b);
        }
    }
    Some((PinnedFetch { dir: here, remote, branches: seen, prune, quiet, pull, cd: shell, rest }, before))
}

/// What the bot is told after kwant fetched (or tried to fetch) for it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fetched {
    pub ok: bool,
    pub text: String,
    /// A pull's merge, run by the bot's own command once the fetch went: `git -C <dir> merge
    /// --ff-only <ref>` (no token, no network).
    pub merge: Option<String>,
    /// The folder the bot's `cd`s took its shell to (absolute), so the rest runs where it would.
    pub cd: Option<PathBuf>,
    /// What the bot's command does before the fetch, as written, its `cd`s included
    /// ([`parse_with_looks`]).
    pub before: Option<String>,
    /// The rest of the bot's command, as written ([`PinnedFetch::rest`]).
    pub rest: Option<String>,
}

/// `s` single-quoted for `sh`, nothing in it expanded.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

impl Fetched {
    /// The command claude's `Bash` (or kwant's own shell) runs in place of the bot's: it prints
    /// the line (on stderr, failing, when nothing was fetched), then a pull's merge, then the rest
    /// of the bot's command as it wrote it, in the folder its `cd`s took it to. With looks before
    /// the fetch, they and the `cd`s run first, as the bot wrote them.
    pub fn bash_command(&self) -> String {
        let line = quoted(&self.text);
        let fetch = match (self.ok, &self.merge) {
            (false, _) => format!("printf '%s\\n' {line} >&2; false"),
            (true, Some(m)) => format!("printf '%s\\n' {line} && {m}"),
            (true, None) => format!("printf '%s\\n' {line}"),
        };
        let mut out = format!("{{ {fetch}; }}");
        if let Some(b) = &self.before {
            out = format!("{b} {out}");
        } else if let Some(d) = &self.cd {
            out = format!("cd {} && {out}", quoted(&d.to_string_lossy()));
        }
        if let Some(r) = &self.rest {
            out = format!("{out} {r}");
        }
        out
    }
}

/// Runs `command` for `kwant_id` with its GitHub connection when it is a pinned fetch that
/// applies (see the module doc): `None` when it doesn't, so it runs as the bot wrote it; else what
/// the bot is told. `folder` is the bot's folder for the turn. Call only once the command was
/// approved to run.
pub async fn run(state: &AppState, kwant_id: &str, command: &str, folder: &Path) -> Option<Fetched> {
    let lower = command.to_ascii_lowercase();
    if !(lower.contains("git") && (lower.contains("fetch") || lower.contains("pull"))) {
        return None;
    }
    let (p, before) = parse_with_looks(command, folder)?;
    let root = folder.canonicalize().ok()?;
    let dir = root.join(&p.dir);
    let src = source(state, kwant_id, &root, &dir, &p.remote).await?;
    let slug = src.slug.clone();
    let fetched = fetch(state, src, &dir, &p).await;
    match &fetched {
        Ok(_) => tracing::info!(kwant = %kwant_id, repo = %slug, branches = p.branches.len(), "dev: fetched with the GitHub connection"),
        Err(e) => tracing::info!(kwant = %kwant_id, repo = %slug, "dev: a fetch with the GitHub connection didn't go: {e:?}"),
    }
    let told = match fetched {
        Ok(heads) => {
            let merge = p.pull.then(|| {
                let target = match p.branches.first() {
                    Some(b) => format!("refs/remotes/{}/{b}", p.remote),
                    None => "@{upstream}".to_string(),
                };
                let q = if p.quiet { " --quiet" } else { "" };
                format!("git -C {} merge --ff-only{q} {}", quoted(&dir.to_string_lossy()), quoted(&target))
            });
            Fetched { ok: true, text: fetched_line(&slug, &p.remote, &heads), merge, ..Default::default() }
        }
        Err(Failed::NoBranch(missing)) => Fetched { ok: false, text: no_branch(&slug, &missing), ..Default::default() },
        Err(Failed::Git(e)) => Fetched { ok: false, text: failed(&slug, e), ..Default::default() },
        Err(Failed::Local(e)) => {
            tracing::warn!(kwant = %kwant_id, repo = %slug, "dev: fetched with the GitHub connection, but couldn't copy into the bot's repo: {e}");
            Fetched { ok: false, text: format!("kwant fetched {slug} from GitHub but couldn't write it into this repo's git ({e}). Nothing in the repo changed."), ..Default::default() }
        }
    };
    Some(Fetched { cd: p.cd.as_ref().map(|d| root.join(d)), before, rest: p.rest.clone(), ..told })
}

/// A repo kwant may read from GitHub with a bot's connection.
struct Source {
    space_id: String,
    /// The bot's own repo.
    repo: Repo,
    /// The remote's address as the bot's git works it out.
    raw: String,
    /// The same, as kwant asks for it.
    url: String,
    /// `<owner>/<repo>`.
    slug: String,
    auth: Auth,
    test: bool,
}

/// `remote` of the repo in `dir` (inside `root`, the bot's folder), when kwant may fetch it with
/// `kwant_id`'s GitHub connection: Dev mode is on in its space, it has the connection, the address
/// is a plain GitHub one, and the server's own git has no login for it.
async fn source(state: &AppState, kwant_id: &str, root: &Path, dir: &Path, remote: &str) -> Option<Source> {
    let (space_id, _) = super::floor::ctx_for_kwant(&state.db, kwant_id, Some((root, dir))).await?;
    let token = github_token(&state.db, kwant_id).await?;
    let repo = Repo::local(dir, &state.config.data_dir).await.ok()?;
    // As git works it out: the repo's own `insteadOf` rules applied, so one that moves the
    // address off GitHub means kwant fetches nothing
    let raw = repo.fetch_url_of(remote).await.ok()?;
    let (origin, test) = super::connected_push::origin();
    let (owner, name) = github_repo(&raw, &origin)?;
    let url = format!("{origin}/{owner}/{name}.git");
    if git::server_has_login(&url).await {
        return None;
    }
    let auth = Auth::header(&url, basic(&token))?;
    Some(Source { space_id, repo, raw, url, slug: format!("{owner}/{name}"), auth, test })
}

/// Why [`fetch`] didn't go.
#[derive(Debug)]
enum Failed {
    /// GitHub (or the mirror) said no.
    Git(GitError),
    /// The repo has none of these branches.
    NoBranch(Vec<String>),
    /// The copy into the bot's repo failed.
    Local(GitError),
}

/// The throwaway mirror's folder, deleted however the fetch ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.0.exists() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
        let _ = std::fs::remove_file(git::too_big_mark(&self.0));
    }
}

/// A mirror filled from GitHub: its folder (deleted with the [`Scratch`]), the repo, and each
/// branch with its tip.
struct Filled {
    scratch: Scratch,
    mirror: Repo,
    heads: Vec<(String, String)>,
}

/// Every branch of `src` (and the refspecs in `more`) from GitHub into a new throwaway mirror.
/// It starts from what the repo in `dir` already has ([`Repo::borrow_known`]), so GitHub sends only
/// what is new; where that can't be borrowed, or a fetch on top of it fails (the repo lacks an
/// object it names), into an empty one.
async fn fill(state: &AppState, src: &Source, dir: &Path, more: &[String]) -> Result<Filled, GitError> {
    let pin = if src.test { Vec::new() } else { git::checked_push_remote(&src.url).await? };
    let data_dir = &state.config.data_dir;
    for borrow in [true, false] {
        let key = format!("fetch-{}", uuid::Uuid::new_v4().simple());
        let scratch = Scratch(git::mirror_dir(data_dir, &src.space_id, &key));
        let mirror = Repo::mirror(data_dir, &src.space_id, &key).await?;
        if borrow {
            if let Err(e) = mirror.borrow_known(&src.repo, dir, data_dir).await {
                tracing::debug!(repo = %src.slug, "dev: a fetch gets the whole repo, the folder's own copy can't be built on: {e:?}");
                continue;
            }
        }
        match mirror.fetch_refs_with(&src.url, &src.auth, &pin, more).await {
            Ok(heads) => return Ok(Filled { scratch, mirror, heads }),
            Err(GitError::Failed) if borrow => tracing::debug!(repo = %src.slug, "dev: a fetch on top of the folder's own copy failed, so it gets the whole repo"),
            Err(e) => return Err(e),
        }
    }
    Err(GitError::Failed)
}

/// The fetch itself: GitHub into a throwaway mirror ([`fill`]), then the mirror into the repo in
/// `dir`. The branches the bot gets, with their tips.
async fn fetch(state: &AppState, src: Source, dir: &Path, p: &PinnedFetch) -> Result<Vec<(String, String)>, Failed> {
    let Filled { scratch: _scratch, mirror, heads } = fill(state, &src, dir, &[]).await.map_err(Failed::Git)?;
    let Source { repo, slug, auth, .. } = src;
    drop(auth);
    let wanted: Vec<(String, String)> = if p.branches.is_empty() {
        heads
    } else {
        let missing: Vec<String> = p.branches.iter().filter(|b| !heads.iter().any(|(h, _)| h == *b)).cloned().collect();
        if !missing.is_empty() {
            return Err(Failed::NoBranch(missing));
        }
        p.branches.iter().filter_map(|b| heads.iter().find(|(h, _)| h == b).cloned()).collect()
    };
    if wanted.is_empty() {
        tracing::debug!(repo = %slug, "dev: the repo has no branches to fetch");
        return Ok(wanted);
    }
    repo.fetch_from_mirror(&mirror, &p.remote, &p.branches, p.prune).await.map_err(Failed::Local)?;
    Ok(wanted)
}

// ---------------------------------------------------------------------------------------------
// every-fetch-uses-the-connection: the mirror stands in for GitHub while one command runs

/// The longest command [`lend`] reads.
const MAX_READ: usize = 32 * 1024;
/// The most pull requests, or commits, one command may fetch by number or id.
const MAX_PULLS: usize = 20;
/// The folder in the system's temp folder each [`Lent`] has, before its id.
const LENT_PREFIX: &str = "kwant-fetch-";

/// What a command wants from GitHub, for [`lend`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Wants {
    /// `refs/pull/<n>/head` or `/merge` for each pull request it names.
    pulls: Vec<String>,
    /// The commits it fetches by their full id, which may be on no branch.
    ids: Vec<String>,
    /// A `git pull` that doesn't say how it ends (`--ff-only`, `--rebase`): the repo's settings do.
    pull: bool,
}

/// Every `git <subcommand> <words>` in `command`, read loosely: a `git` in a string, a comment or a
/// here-document counts too. Only decides whether kwant fetches first; the command runs as it is.
fn git_calls(command: &str) -> Vec<Vec<&str>> {
    const TAKES: [&str; 6] = ["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--config-env"];
    fn bare(w: &str) -> &str {
        w.trim_start_matches(['\'', '"', '\\']).trim_end_matches(['\'', '"'])
    }
    let mut out = Vec::new();
    for segment in command.split([';', '&', '|', '\n', '(', ')', '`']) {
        let raw: Vec<&str> = segment.split_whitespace().collect();
        for (i, _) in raw.iter().enumerate().filter(|(_, w)| bare(w).rsplit('/').next().is_some_and(|w| w == "git")) {
            let mut at = i + 1;
            while raw.get(at).is_some_and(|w| w.starts_with('-')) {
                if TAKES.contains(&raw[at]) {
                    at += 1;
                    // Its value, to the end of its quotes or escaped spaces (`-C "my app"`)
                    let quote = raw.get(at).and_then(|w| w.chars().next()).filter(|c| matches!(c, '\'' | '"'));
                    let first = at;
                    let goes_on = |w: &str, at: usize| match quote {
                        Some(q) => !w.ends_with(q) || (at == first && w.len() == 1),
                        None => w.ends_with('\\'),
                    };
                    while raw.get(at).is_some_and(|w| goes_on(w, at)) {
                        at += 1;
                    }
                }
                at += 1;
            }
            let words: Vec<&str> = raw.iter().skip(at).map(|w| bare(w)).filter(|w| !w.is_empty()).collect();
            if !words.is_empty() {
                out.push(words);
            }
        }
    }
    out
}

/// `refs/pull/<n>/head` (or `/merge`) for the `<n>/head` after a `pull/`.
fn pull_ref(rest: &str) -> Option<String> {
    let (n, kind) = rest.split_once('/')?;
    let ok = (1..=9).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) && matches!(kind, "head" | "merge");
    ok.then(|| format!("refs/pull/{n}/{kind}"))
}

/// The pull requests `command` names by number (`pull/12/head`), wherever they stand in it. `None`
/// when one of its fetches (`calls`) asks for refs the mirror wouldn't have (`refs/pull/*`,
/// `pull/$n/head`, `refs/notes/x`): git would say they don't exist, which isn't so. What a refspec
/// writes in the bot's own repo (after the `:`) may be any ref.
fn pulls_in(command: &str, calls: &[Vec<&str>]) -> Option<Vec<String>> {
    for from in sources(calls) {
        let short = from.strip_prefix("refs/");
        let fine = match (short.unwrap_or(from).strip_prefix("pull/"), short) {
            (Some(rest), _) => pull_ref(rest).is_some(),
            (None, Some(short)) => ["heads", "tags", "remotes"].iter().any(|k| short.starts_with(k)),
            (None, None) => true,
        };
        if !fine {
            return None;
        }
    }
    let mut out: Vec<String> = Vec::new();
    for (at, _) in command.match_indices("pull/") {
        let rest = &command[at + "pull/".len()..];
        let word = &rest[..rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '/').unwrap_or(rest.len())];
        if let Some(one) = pull_ref(word).filter(|r| !out.contains(r)) {
            out.push(one);
        }
    }
    (out.len() <= MAX_PULLS).then_some(out)
}

/// What each fetch in `calls` asks for: its words, without what a refspec writes in the bot's repo.
fn sources<'a>(calls: &'a [Vec<&'a str>]) -> impl Iterator<Item = &'a str> {
    calls.iter().filter(|c| fetches(c)).flat_map(|c| &c[1..]).map(|w| w.trim_start_matches(['+', '^']).split(':').next().unwrap_or_default())
}

/// The commits `command` fetches by their full id. With a variable in a fetch, every full id in the
/// command may be the one. `None` when there are too many.
fn ids_in(command: &str, calls: &[Vec<&str>]) -> Option<Vec<String>> {
    let mut out: Vec<String> = sources(calls).filter(|w| git::is_sha(w)).map(str::to_string).collect();
    if sources(calls).any(|w| w.contains('$')) {
        out.extend(command.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| git::is_sha(w)).map(str::to_string));
    }
    out.sort();
    out.dedup();
    (out.len() <= MAX_PULLS).then_some(out)
}

/// Whether a [`git_calls`] call asks the remote for something a mirror can answer.
fn fetches(call: &[&str]) -> bool {
    matches!(call[0], "fetch" | "pull") || (call[0] == "ls-remote" && !call.contains(&"--get-url"))
}

/// What `command` wants from GitHub, when it names a `git fetch`, `git pull` or `git ls-remote`
/// that the mirror can answer as GitHub would. `None` for the rest, which runs as it always has:
/// - refs the mirror wouldn't have ([`pulls_in`]);
/// - a merge that writes the address it read into its commit message for good (`git merge
///   FETCH_HEAD`, `git pull --no-rebase`), which would be the mirror's;
/// - a command that reads the remote's address and stores one (`git remote add x $(git remote
///   get-url origin)`), or brings settings for git of its own.
fn wants(command: &str) -> Option<Wants> {
    if command.len() > MAX_READ || command.contains("GIT_CONFIG") {
        return None;
    }
    // A line that ends in a backslash goes on in the next
    let joined = command.replace("\\\n", " ");
    let calls = git_calls(&joined);
    let any = |f: &dyn Fn(&str, &[&str]) -> bool| calls.iter().any(|c| f(c[0], &c[1..]));
    if !calls.iter().any(|c| fetches(c)) {
        return None;
    }
    if command.contains("FETCH_HEAD") && any(&|sub, _| matches!(sub, "merge" | "fmt-merge-msg")) {
        return None;
    }
    if any(&|sub, a| sub == "pull" && a.iter().any(|a| matches!(*a, "--ff" | "--no-ff" | "--no-rebase" | "--rebase=false"))) {
        return None;
    }
    // `git -c pull.rebase=false pull`, `git config pull.ff true; git pull`
    let only = |key: &str, value: &str| command.match_indices(key).all(|(at, _)| command[at + key.len()..].trim_start_matches(['=', ' ']).starts_with(value));
    if any(&|sub, _| sub == "pull") && !(only("pull.rebase", "true") && only("pull.ff", "only")) {
        return None;
    }
    let reads = any(&|sub, a| (sub == "remote" && matches!(a.first(), Some(&("-v" | "--verbose" | "get-url" | "show")))) || a.contains(&"--get-url"));
    let stores = any(&|sub, a| matches!(sub, "clone" | "submodule") || (sub == "config" && a.iter().any(|a| a.contains("url"))) || (sub == "remote" && matches!(a.first(), Some(&("add" | "set-url")))));
    if reads && stores {
        return None;
    }
    let says = |a: &&str| *a == "--ff-only" || *a == "-r" || a.starts_with("--rebase");
    Some(Wants { pulls: pulls_in(command, &calls)?, ids: ids_in(command, &calls)?, pull: any(&|sub, a| sub == "pull" && !a.iter().any(says)) })
}

/// The remote of a repo with these `settings` ([`Repo::remote_settings`]) that [`lend`] stands in
/// for, and its address as written there: `origin`, or the only one. `None` when it has two
/// addresses, or fetches more than branches and tags (`+refs/pull/*/head:…`), which the mirror
/// doesn't have, so a pruning fetch would drop the bot's copies of them.
fn remote_in(settings: &[(String, String)]) -> Option<(String, String)> {
    let named = |k: &str| k.strip_prefix("remote.").and_then(|k| k.strip_suffix(".url")).map(str::to_string);
    let mut names: Vec<String> = settings.iter().filter_map(|(k, _)| named(k)).collect();
    names.dedup();
    let name = if names.iter().any(|n| n == "origin") { "origin".to_string() } else { names.pop().filter(|_| names.is_empty())? };
    let of = |key: &str| settings.iter().filter(|(k, _)| *k == format!("remote.{name}.{key}")).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
    let plain_rules = of("fetch").iter().all(|r| {
        let from = r.trim_start_matches(['+', '^']);
        from.starts_with("refs/heads/") || from.starts_with("refs/tags/")
    });
    match of("url").as_slice() {
        [url] if plain_rules && remote_name(&name) => Some((name.clone(), url.to_string())),
        _ => None,
    }
}

/// Whether a plain `git pull` may make a merge commit in a repo with these `settings`.
fn pull_merges(settings: &[(String, String)]) -> bool {
    let off = |v: &str| matches!(v.to_ascii_lowercase().as_str(), "false" | "no" | "off" | "0");
    settings.iter().any(|(k, v)| (k == "pull.ff" && !v.eq_ignore_ascii_case("only")) || (k == "pull.rebase" || k == "merge.ff" || (k.starts_with("branch.") && k.ends_with(".rebase"))) && off(v))
}

/// The settings that make git read `url`, a GitHub address, from the folder `copy`: written with
/// or without `.git`, and no other address that starts the same (`…/app` is not `…/app-docs`; git
/// takes the longest rule that fits). With `push_too`, a push still goes to `url` itself.
fn stand_in_settings(url: &str, copy: &str, push_too: bool) -> String {
    let base = url.trim_end_matches('/');
    let base = base.strip_suffix(".git").unwrap_or(base);
    let same = |a: &str| format!("[url \"{a}\"]\n\tinsteadOf = {a}\n");
    let word = || ('a'..='z').chain('A'..='Z').chain('0'..='9').chain(['-', '_']);
    let copy = copy.replace('\\', "\\\\").replace('"', "\\\"");
    let mut out = format!("[url \"{copy}\"]\n\tinsteadOf = {base}\n\tinsteadOf = {base}.git\n");
    out.extend(word().chain(['.']).map(|c| same(&format!("{base}{c}"))));
    out.extend(word().chain(['.']).map(|c| same(&format!("{base}.git{c}"))));
    if push_too {
        out.push_str(&format!("[url \"{base}\"]\n\tpushInsteadOf = {base}\n"));
    }
    out
}

/// A mirror standing in for GitHub while one command of a bot runs ([`lend`]). Dropped when the
/// command has ended, which deletes both it and the setting that names it.
pub struct Lent {
    /// `<temp>/kwant-fetch-<id>`: the settings file and a link to the mirror. git shows the bot this
    /// path where it would show GitHub's address, so it says whose copy it is and nothing about
    /// the server's own folders.
    shown: PathBuf,
    _copy: Scratch,
}

impl Drop for Lent {
    fn drop(&mut self) {
        // First, so nothing names a mirror that is half gone
        let _ = std::fs::remove_dir_all(&self.shown);
    }
}

impl Lent {
    fn new(scratch: Scratch, temp: &Path, slug: &str, url: &str, push_too: bool) -> std::io::Result<Lent> {
        let lent = Lent { shown: temp.join(format!("{LENT_PREFIX}{}", uuid::Uuid::new_v4().simple())), _copy: scratch };
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut private = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
        // Not made recursively: it must be new
        private.create(&lent.shown)?;
        let link = lent.shown.join("github.com").join(format!("{slug}.git"));
        std::fs::create_dir_all(link.parent().unwrap_or(&lent.shown))?;
        #[cfg(unix)]
        {
            let copy = lent._copy.0.canonicalize()?;
            std::os::unix::fs::symlink(&copy, lent.shown.join("copy"))?;
            std::os::unix::fs::symlink(&copy, &link)?;
        }
        let copy = link.to_str().filter(|p| !p.contains(char::is_control)).ok_or(std::io::ErrorKind::InvalidInput)?;
        std::fs::write(lent.settings(), stand_in_settings(url, copy, push_too))?;
        Ok(lent)
    }

    fn settings(&self) -> PathBuf {
        self.shown.join("settings")
    }

    /// `command`, unchanged, after the one setting that names the mirror. No token in it.
    pub fn command(&self, command: &str) -> String {
        format!("export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=include.path GIT_CONFIG_VALUE_0={}\n{command}", quoted(&self.settings().to_string_lossy()))
    }
}

/// every-fetch-uses-the-connection: for a command [`run`] didn't take that still names a fetch, pull
/// or `ls-remote` ([`wants`]), a mirror of the GitHub repo in the bot's own folder, filled with its
/// connection, to stand in for GitHub while the command runs ([`Lent::command`]). `None` when it
/// doesn't apply or GitHub didn't let kwant fetch: the command then runs as the bot wrote it.
///
/// Only for a command that runs on this computer as kwant's user, once it was approved. One that
/// also pushes is left alone, by the same reading as the check before a push.
pub async fn lend(state: &AppState, kwant_id: &str, command: &str, folder: &Path) -> Option<Lent> {
    // Windows' git bash writes paths its own way: nothing new there. Settings kwant itself was
    // started with reach the bot's git too, and these would hide them
    if !cfg!(unix) || !state.db.any_dev_mode_on() || std::env::var_os("GIT_CONFIG_COUNT").is_some() {
        return None;
    }
    let wants = wants(command)?;
    if pushes_in(command, Some(folder)) != Parsed::NoPush {
        return None;
    }
    // In the VM the mirror's path isn't there, so don't fetch for nothing
    if crate::server::computer::isolate_claude_setting(state).await && crate::server::computer::current_mode(state).await == crate::sandbox::computer::ComputerMode::Vm {
        return None;
    }
    let root = folder.canonicalize().ok()?;
    let settings = Repo::local(&root, &state.config.data_dir).await.ok()?.remote_settings().await.ok()?;
    let (remote, written) = remote_in(&settings)?;
    if wants.pull && pull_merges(&settings) {
        return None;
    }
    let src = source(state, kwant_id, &root, &root, &remote).await?;
    // The rule names the address as it stands in the repo, so no rule of the bot's may be at work,
    // and nothing in it may mean something in a settings file
    if src.raw != written || !written.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:".contains(c)) {
        return None;
    }
    // The person's own way to push (`pushInsteadOf` to ssh) stays in charge
    let push_too = src.repo.push_url(&remote).await.is_ok_and(|p| p == src.raw);
    let mut more = vec!["+refs/tags/*:refs/tags/*".to_string(), git::head_spec()];
    more.extend(wants.pulls.iter().map(|r| format!("+{r}:{r}")));
    more.extend(wants.ids.iter().map(|id| git::id_spec(id)));
    let lent = async {
        let Filled { scratch, mirror, .. } = fill(state, &src, &root, &more).await?;
        mirror.stand_in().await?;
        Lent::new(scratch, &std::env::temp_dir(), &src.slug, &written, push_too).map_err(|_| GitError::Failed)
    }
    .await;
    match lent {
        Ok(lent) => {
            tracing::info!(kwant = %kwant_id, repo = %src.slug, "dev: fetched with the GitHub connection for a command that runs as written");
            Some(lent)
        }
        Err(e) => {
            tracing::info!(kwant = %kwant_id, repo = %src.slug, "dev: a fetch with the GitHub connection didn't go, so the command runs without it: {e:?}");
            None
        }
    }
}

/// Whether `name` is a mirror's folder (or its too-big note) made for one fetch:
/// `fetch-<32 hex>-<8 hex>.git`.
fn is_scratch(name: &str) -> bool {
    let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit());
    let name = name.strip_suffix(".too-big").unwrap_or(name);
    name.strip_prefix("fetch-").and_then(|n| n.strip_suffix(".git")).and_then(|n| n.split_once('-')).is_some_and(|(a, b)| hex(a, 32) && hex(b, 8))
}

/// The mirrors under `data_dir`, and the folders in `temp` that name one of them, which a kwant
/// that stopped in the middle left behind. Read before this one makes any.
fn leftovers(data_dir: &Path, temp: &Path) -> Vec<PathBuf> {
    let list = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let named = |p: &Path, f: &dyn Fn(&str) -> bool| p.file_name().and_then(|n| n.to_str()).is_some_and(f);
    let dev = data_dir.join("dev");
    let dev = dev.canonicalize().unwrap_or(dev);
    let mut out: Vec<PathBuf> = list(&dev).iter().flat_map(|space| list(space)).filter(|p| named(p, &is_scratch)).collect();
    // Another kwant on this computer has its own: only those that link into this data folder
    out.extend(list(temp).into_iter().filter(|p| named(p, &|n| n.starts_with(LENT_PREFIX)) && std::fs::read_link(p.join("copy")).is_ok_and(|to| to.starts_with(&dev))));
    out
}

/// At server start: deletes what a kwant that stopped mid-command left ([`leftovers`]).
pub fn spawn_sweep(state: &AppState) {
    let old = leftovers(&state.config.data_dir, &std::env::temp_dir());
    if !old.is_empty() {
        tokio::task::spawn_blocking(move || {
            for p in &old {
                let _ = if p.symlink_metadata().is_ok_and(|m| m.is_dir()) { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
            }
            tracing::info!(count = old.len(), "dev: deleted copies of repos a stopped fetch left");
        });
    }
}

/// What the bot reads when the fetch went: each branch it got, with its short sha.
pub fn fetched_line(slug: &str, remote: &str, heads: &[(String, String)]) -> String {
    const VIA: &str = "with the GitHub account connected in Apps & accounts";
    let one = |(b, sha): &(String, String)| format!("{remote}/{b} ({})", sha.get(..7).unwrap_or(sha));
    match heads {
        [] => format!("kwant fetched {slug} {VIA}: it has no branches yet."),
        [h] => format!("kwant fetched {} from {slug} {VIA}.", one(h)),
        _ => {
            let mut list: Vec<String> = heads.iter().take(LISTED).map(one).collect();
            if heads.len() > LISTED {
                list.push(format!("and {} more", heads.len() - LISTED));
            }
            format!("kwant fetched {} branches from {slug} {VIA}: {}.", heads.len(), list.join(", "))
        }
    }
}

/// What the bot reads when a branch it named isn't on GitHub.
pub fn no_branch(slug: &str, missing: &[String]) -> String {
    let names: Vec<String> = missing.iter().map(|b| crate::server::dev::scan::as_data_up_to(b, 80)).collect();
    let s = if names.len() == 1 { "" } else { "es" };
    format!("Nothing was fetched: {slug} on GitHub has no branch{s} named {}. Run `git fetch origin` to get every branch it has.", names.join(", "))
}

/// What the bot reads when GitHub didn't let the fetch go. Never "add a token" or "reconnect":
/// the connection is there, and git on the server needs no login of its own.
pub fn failed(slug: &str, e: GitError) -> String {
    match e {
        // GitHub answers a token without access to a private repo with "not found"
        GitError::Auth | GitError::NotFound => no_read(slug),
        GitError::Timeout => format!("Nothing was fetched: GitHub took too long to send {slug}. Try the fetch again in a few minutes."),
        GitError::Unreachable => "Nothing was fetched: kwant couldn't reach GitHub. Try the fetch again in a few minutes.".to_string(),
        GitError::RepoTooBig => format!("Nothing was fetched: {slug} is bigger than the copy kwant fetches into allows."),
        _ => format!("Nothing was fetched: GitHub didn't answer this fetch of {slug}."),
    }
}

/// A 401, 403 or 404 from GitHub with the connection's token.
pub fn no_read(slug: &str) -> String {
    format!(
        "Nothing was fetched: the GitHub account connected in Apps & accounts can't read {slug} (GitHub says no access, or no such repo). \
         Check the repo's name; if it's right, tell the person that connection needs read access to {slug}. git on the server needs no login of its own."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("app")).unwrap();
        t
    }

    fn f(dir: &str, remote: &str, branches: &[&str], prune: bool, quiet: bool, pull: bool) -> Option<PinnedFetch> {
        Some(PinnedFetch { dir: PathBuf::from(dir), remote: remote.into(), branches: branches.iter().map(|b| b.to_string()).collect(), prune, quiet, pull, cd: None, rest: None })
    }

    /// The fetch itself, without where the shell is or what follows it.
    fn bare(p: Option<PinnedFetch>) -> Option<PinnedFetch> {
        p.map(|p| PinnedFetch { cd: None, rest: None, ..p })
    }

    #[test]
    fn the_pinned_fetch_shapes_are_read() {
        let t = folder();
        let p = |c: &str| bare(parse(c, t.path()));
        assert_eq!(p("git fetch"), f("", "origin", &[], false, false, false));
        assert_eq!(p("git fetch origin"), f("", "origin", &[], false, false, false));
        assert_eq!(p("git fetch origin main"), f("", "origin", &["main"], false, false, false));
        assert_eq!(p("git fetch -q origin main feat/x"), f("", "origin", &["main", "feat/x"], false, true, false));
        assert_eq!(p("git fetch --prune origin"), f("", "origin", &[], true, false, false));
        assert_eq!(p("git fetch origin refs/heads/main main"), f("", "origin", &["main"], false, false, false));
        assert_eq!(p("cd app && git fetch origin main"), f("app", "origin", &["main"], false, false, false));
        assert_eq!(p("sleep 2; cd app && git fetch --quiet origin main"), f("app", "origin", &["main"], false, true, false));
        assert_eq!(p("git -C app fetch origin"), f("app", "origin", &[], false, false, false));
        let abs = format!("cd {} && git fetch origin main", t.path().join("app").display());
        assert_eq!(p(&abs), f("app", "origin", &["main"], false, false, false));
        assert_eq!(p("git pull --ff-only"), f("", "origin", &[], false, false, true));
        assert_eq!(p("cd app && git pull --ff-only -q origin main"), f("app", "origin", &["main"], false, true, true));
        // Rigel R1: `2>&1`, and more of the bot's command after the fetch, kept as written
        assert_eq!(p("git fetch origin main 2>&1"), f("", "origin", &["main"], false, false, false));
        let full = parse("cd app && git fetch origin main 2>&1 && git checkout -b \"x;y\" origin/main; echo 'a && b'", t.path()).unwrap();
        assert_eq!((full.cd, full.rest.as_deref()), (Some(PathBuf::from("app")), Some("&& git checkout -b \"x;y\" origin/main; echo 'a && b'")));
        let semi = parse("git -C app fetch origin; git branch -r", t.path()).unwrap();
        assert_eq!((semi.dir, semi.cd, semi.rest.as_deref()), (PathBuf::from("app"), None, Some("; git branch -r")));
        assert_eq!(parse("git fetch origin main &&", t.path()).unwrap().rest, None);
        // Ada's addendum: the live shapes of Dec 16-18 (StudioLead 17:05, 17:55, Dec 18 09:20
        // and 09:24; StudioFrontend 17:51), verbatim up to a made-up rest
        let live = [
            ("timeout 30 git fetch origin main 2>&1 | tail -3; git log --oneline -1 origin/main", f("", "origin", &["main"], false, false, false), "; git log --oneline -1 origin/main"),
            ("timeout 30 git fetch origin main 2>&1 | tail -2; git log --oneline -1 origin/main", f("", "origin", &["main"], false, false, false), "; git log --oneline -1 origin/main"),
            ("timeout 60 git fetch origin main 2>&1 | tail -3; git cat-file -t 1dde279 2>&1", f("", "origin", &["main"], false, false, false), "; git cat-file -t 1dde279 2>&1"),
            ("git fetch -q origin 2>&1 | tail -2; git log --oneline origin/main | head -5; git status -sb", f("", "origin", &[], false, true, false), "; git log --oneline origin/main | head -5; git status -sb"),
        ];
        for (c, want, rest) in live {
            let got = parse(c, t.path()).unwrap_or_else(|| panic!("{c}"));
            assert_eq!(got.rest.as_deref(), Some(rest), "{c}");
            assert_eq!(bare(Some(got)), want, "{c}");
        }
        assert_eq!(p("timeout 30s git fetch origin main"), f("", "origin", &["main"], false, false, false));
        assert_eq!(p("cd app && timeout 30 git fetch origin main | head -n 5"), f("app", "origin", &["main"], false, false, false));
        assert_eq!(p("git fetch origin main 2>&1 | tail -n 2"), f("", "origin", &["main"], false, false, false));
    }

    /// push-to-main-uses-the-connection: a folder with a space, quoted.
    #[test]
    fn a_quoted_cd_is_followed() {
        let t = folder();
        std::fs::create_dir_all(t.path().join("my app")).unwrap();
        for c in ["cd \"my app\" && git fetch origin main", "cd 'my app'; git fetch origin main"] {
            let got = parse(c, t.path()).unwrap_or_else(|| panic!("{c}"));
            assert_eq!(got.cd, Some(PathBuf::from("my app")), "{c}");
            assert_eq!(bare(Some(got)), f("my app", "origin", &["main"], false, false, false), "{c}");
        }
        for c in [
            "cd \"my $APP\" && git fetch origin main",
            "cd \"my `pwd`\" && git fetch origin main",
            "cd 'my \"app' && git fetch origin main",
            "cd \"my app && git fetch origin main",
            "cd \"../my app\" && git fetch origin main",
            "cd \"/tmp\" && git fetch origin main",
            "cd \"my app\"\u{a0} && git fetch origin main",
        ] {
            assert_eq!(parse(c, t.path()), None, "{c}");
        }
    }

    /// fetch-after-a-look-uses-the-connection: the shapes bots write, with made-up folders.
    #[test]
    fn a_fetch_after_a_look_is_read() {
        let t = folder();
        std::fs::create_dir_all(t.path().join("my app")).unwrap();
        let abs = t.path().canonicalize().unwrap().join("my app").display().to_string();
        for (before, fetch, quiet, rest) in [
            (format!("cd \"{abs}\" && git status -sb &&"), "git fetch origin main 2>&1 | tail -2", false, Some("; ls; git branch -r")),
            (format!("cd \"{abs}\"; ls;"), "git fetch origin main 2>&1 | tail -2", false, Some("; git log --oneline -3 origin/main")),
            (format!("cd {}; ls -a; ls sub 2>/dev/null; git remote -v;", abs.replace(' ', "\\ ")), "git fetch origin main 2>&1 | tail -2", false, Some("; git log -1")),
            (format!("cd \"{abs}\" && ls;"), "git fetch -q origin main", true, None),
            (format!("cd \"{abs}\"; ls;"), "git fetch origin main -q", true, Some("; git log --oneline -3; cat 'a && b'")),
        ] {
            let c = format!("{before} {fetch}{}", rest.unwrap_or(""));
            let got = parse(&c, t.path()).unwrap_or_else(|| panic!("{c}"));
            assert_eq!((got.cd.clone(), got.rest.as_deref()), (Some(PathBuf::from("my app")), rest), "{c}");
            assert_eq!(bare(Some(got)), f("my app", "origin", &["main"], false, quiet, false), "{c}");
        }
    }

    #[test]
    fn every_look_on_the_list_may_stand_before_the_fetch() {
        let t = folder();
        for look in [
            "ls",
            "ls -la app",
            "pwd",
            "date",
            "date -u",
            "git status",
            "git status --short",
            "git remote -v",
            "git branch",
            "git branch -vv",
            "git branch --show-current",
            "git log --oneline -5",
            "git log origin/main..HEAD",
            "ls nope 2>/dev/null",
            "ls nope 2>&1",
            "git log --oneline | head -5",
            "git status 2>&1 | tail -n 3",
            "ls; git status",
            "sleep 1; ls && git branch",
        ] {
            for join in ["&&", ";"] {
                let c = format!("{look} {join} git fetch origin main");
                assert_eq!(parse(&c, t.path()), f("", "origin", &["main"], false, false, false), "{c}");
            }
        }
        // Around a `cd` too, when the shell gets there whatever the look says
        for c in ["ls; cd app && git fetch origin main", "cd app; ls && git -C . fetch origin main", "cd app && ls && git pull --ff-only origin main"] {
            assert_eq!(parse(c, t.path()).unwrap_or_else(|| panic!("{c}")).dir, PathBuf::from("app"), "{c}");
        }
    }

    #[test]
    fn anything_but_a_look_before_the_fetch_runs_as_written() {
        let t = folder();
        for before in [
            // The two live shapes that stay out
            "find / -maxdepth 6 \\( -name a.txt -o -name b.txt \\) -type f 2>/dev/null;",
            "cd app\nls\ngit status\n",
            // Quotes, `$`, backticks, globs, parentheses, newlines, `||`, a background `&`
            "ls \"app\";",
            "ls 'app';",
            "ls $HOME;",
            "ls `pwd`;",
            "ls *.md;",
            "ls ~;",
            "(ls);",
            "ls $(pwd);",
            "ls app\\ x;",
            "ls\n",
            "ls ||",
            "ls || true;",
            "ls &",
            "ls & sleep 1;",
            "ls\u{a0}app;",
            // Another redirect or pipe
            "ls > out.txt;",
            "ls >/dev/null;",
            "ls 2> err.txt;",
            "ls < in.txt;",
            "ls | cat;",
            "ls | head -3 | tail -1;",
            "ls | tail -f;",
            "ls | head -3 2>&1;",
            // A command that can change something, or isn't on the list
            "touch x;",
            "env ls;",
            "X=1 ls;",
            "! ls;",
            "date 12271508;",
            "git branch new;",
            "git branch -D old;",
            "git branch -m old new;",
            "git remote set-url origin app;",
            "git remote -v update;",
            "git remote;",
            "git log --output out.txt;",
            "git log --outp out.txt;",
            "git -C app status;",
            "git checkout main;",
            "git stash;",
            "ls;;",
            "ls && &&",
            // Where the fetch runs would depend on the look
            "ls nope && cd app;",
            "git status && cd \"app\";",
        ] {
            for fetch in ["git fetch origin main", "git pull --ff-only origin main"] {
                let c = format!("{before} {fetch}");
                assert_eq!(parse(&c, t.path()), None, "{c}");
            }
        }
        assert_eq!(parse("ls; git status", t.path()), None, "no fetch");
    }

    /// A folder with a space, each space escaped ([`crate::server::dev::prepush::quoted_cd`]).
    #[test]
    fn a_cd_with_escaped_spaces_is_followed() {
        let t = folder();
        std::fs::create_dir_all(t.path().join("my big app")).unwrap();
        let c = "cd my\\ big\\ app && git fetch origin main";
        let got = parse(c, t.path()).unwrap_or_else(|| panic!("{c}"));
        assert_eq!(got.cd, Some(PathBuf::from("my big app")));
        assert_eq!(bare(Some(got)), f("my big app", "origin", &["main"], false, false, false));
        for cd in ["cd my\\ big app", "cd my\\ $APP", "cd my\\  app", "cd my\\\\ app", "cd my\\\tapp", "cd \"my\\ app\"", "cd my\\ *", "cd ../my\\ app", "cd -\\ app", "cd my\\ app\\"] {
            let c = format!("{cd} && git fetch origin main");
            assert_eq!(parse(&c, t.path()), None, "{c}");
        }
    }

    /// A push is judged and checked in the folder it runs in ([`crate::server::dev::prepush::pushes_in`]):
    /// a fetch after the same `cd`s goes into that folder's repo, so the check compares with what
    /// it brought.
    #[test]
    fn a_fetch_goes_where_a_push_would_run() {
        use crate::server::dev::prepush::{pushes_in, Parsed};
        let t = folder();
        std::fs::create_dir_all(t.path().join("my app/web")).unwrap();
        let root = t.path().canonicalize().unwrap();
        let abs = root.display();
        for (cds, dir) in [
            ("".to_string(), ""),
            ("cd app && ".to_string(), "app"),
            ("cd app; ".to_string(), "app"),
            ("cd \"my app\" && ".to_string(), "my app"),
            ("cd 'my app'; ".to_string(), "my app"),
            ("cd my\\ app && ".to_string(), "my app"),
            ("cd my\\ app && cd web && ".to_string(), "my app/web"),
            (format!("cd {abs}/my\\ app/web && "), "my app/web"),
            (format!("cd \"{abs}/my app\"; "), "my app"),
        ] {
            for git in ["git", "git -C ."] {
                let push = match pushes_in(&format!("{cds}{git} push origin feat/x"), Some(&root)) {
                    Parsed::Pushes(list) => list[0].dir.clone(),
                    other => panic!("{cds}{git}: {other:?}"),
                };
                assert_eq!(push, PathBuf::from(dir), "{cds}{git}");
                for look in ["", "ls; ", "git status -sb && "] {
                    let c = format!("{cds}{look}{git} fetch origin main");
                    assert_eq!(parse(&c, &root).unwrap_or_else(|| panic!("{c}")).dir, push, "{c}");
                    // In one command the push would be checked before the fetch ran
                    let both = format!("{c} && git push origin feat/x");
                    assert!(matches!(pushes_in(&both, Some(&root)), Parsed::Refused(_)), "{both}");
                }
            }
        }
    }

    #[test]
    fn any_other_shape_runs_as_written() {
        let t = folder();
        for c in [
            "git fetch origin main:main",
            "git fetch origin +main",
            "git fetch origin refs/pull/1/head",
            "git fetch origin HEAD",
            "git fetch --depth 5 origin main",
            "git fetch --all",
            "git fetch --unshallow",
            "git fetch https://github.com/demo-org/demo-app.git main",
            "git fetch origin $BRANCH",
            "git fetch origin 'main'",
            "git fetch origin main | cat",
            "git fetch origin main > out.txt",
            "git fetch origin main & echo hi",
            "git fetch origin main || true",
            "git fetch origin main | grep x",
            "timeout 30s git fetch $X",
            "timeout 30 git fetch origin $X 2>&1 | tail -3",
            "timeout -k 5 30 git fetch origin main",
            "timeout 30 cd app && git fetch origin",
            "timeout 30 git push origin main",
            "git fetch origin main | tail -3 | cat",
            "git fetch origin main | tail +3",
            "git fetch origin main | tail -f",
            "git fetch origin main 2>&1|tail -3",
            "git fetch origin main >/dev/null 2>&1",
            "cd app",
            "rm -rf x && git fetch origin",
            "cd .. && git fetch origin",
            "cd /tmp && git fetch origin",
            "cd app/../.. && git fetch origin",
            "git -C .. fetch origin",
            "git --git-dir=/tmp/x fetch origin",
            "git pull",
            "git pull origin main",
            "git pull --ff-only origin main feat",
            "git pull --rebase origin main",
            "git ls-remote origin",
            "git push origin main",
            "git fetch origin main\ngit push",
            "git fetch origin\u{a0}main",
            "git fetch origin main\u{a0}",
            "git fetch origin main\r",
            "git fetch\u{c} origin main",
            "echo git fetch",
        ] {
            assert_eq!(parse(c, t.path()), None, "{c}");
        }
        let many = format!("git fetch origin {}", (0..11).map(|i| format!("b{i}")).collect::<Vec<_>>().join(" "));
        assert_eq!(parse(&many, t.path()), None);
    }

    #[test]
    fn the_stand_in_prints_the_line_then_merges_a_pull() {
        let ok = Fetched { ok: true, text: fetched_line("demo-org/demo-app", "origin", &[("main".into(), "a".repeat(40))]), ..Default::default() };
        assert_eq!(ok.text, "kwant fetched origin/main (aaaaaaa) from demo-org/demo-app with the GitHub account connected in Apps & accounts.");
        let bad = Fetched { ok: false, text: format!("{} It's $HOME `id` \"q\"", no_read("demo-org/demo-app")), ..Default::default() };
        for (sent, code) in [(&ok, 0), (&bad, 1)] {
            let out = std::process::Command::new("sh").arg("-c").arg(sent.bash_command()).output().unwrap();
            assert_eq!(out.status.code(), Some(code), "{sent:?}");
            let shown = String::from_utf8_lossy(if sent.ok { &out.stdout } else { &out.stderr }).into_owned();
            assert_eq!(shown, format!("{}\n", sent.text), "printed as is, nothing expanded");
        }
        let sh = |f: &Fetched| {
            let out = std::process::Command::new("sh").arg("-c").arg(f.bash_command()).output().unwrap();
            (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned())
        };
        let pull = Fetched { ok: true, text: "x".into(), merge: Some("echo merged".into()), ..Default::default() };
        assert_eq!(sh(&pull), (Some(0), "x\nmerged\n".into()));
        // The rest of the bot's command runs where its `cd`s took it, after a fetch that went;
        // after `&&` only then, after `;` either way
        let t = tempfile::tempdir().unwrap();
        let here = t.path().canonicalize().unwrap();
        let then = Fetched { ok: true, text: "x".into(), cd: Some(here.clone()), rest: Some("&& pwd".into()), ..Default::default() };
        assert_eq!(sh(&then), (Some(0), format!("x\n{}\n", here.display())));
        let skipped = Fetched { ok: false, text: "x".into(), rest: Some("&& echo ran".into()), ..Default::default() };
        assert_eq!(sh(&skipped), (Some(1), String::new()));
        let anyway = Fetched { ok: false, text: "x".into(), rest: Some("; echo ran".into()), ..Default::default() };
        assert_eq!(sh(&anyway), (Some(0), "ran\n".into()));
    }

    // ---- every-fetch-uses-the-connection ----

    fn wanted(pulls: &[&str], pull: bool) -> Option<Wants> {
        Some(Wants { pulls: pulls.iter().map(|p| p.to_string()).collect(), ids: Vec::new(), pull })
    }

    #[test]
    fn a_fetch_is_seen_however_the_command_is_written() {
        for c in [
            "cd /w/side && git fetch origin main",
            "git worktree list; git fetch origin main",
            "git status -sb | head; git fetch",
            "git -C . fetch --all",
            "git -c core.pager=cat -C \"my app\" fetch",
            "git -C my\\ app --no-pager fetch origin",
            "for r in a b; do git fetch origin $r; done",
            "if ! git fetch -q; then echo no; fi",
            "x=$(git ls-remote origin main | cut -f1)",
            "bash -c 'git fetch origin'",
            "timeout 60 /usr/bin/git fetch origin",
            "git \\\n  fetch origin",
            "git worktree list\ngit fetch origin main:main",
            "git remote -v; git fetch upstream",
            "git merge origin/main; git fetch",
            "git pull --ff-only origin main; git log",
            "git pull --rebase",
            "git -c pull.ff=only -c pull.rebase=true pull --rebase",
            "git fetch origin main:refs/qa/main; git show refs/qa/main:src/pull/mod.rs",
        ] {
            assert_eq!(wants(c), wanted(&[], false), "{c}");
        }
        for c in ["git status | head; git pull", "git pull origin main", "(git pull -q)"] {
            assert_eq!(wants(c), wanted(&[], true), "{c}");
        }
        let two = "git fetch origin pull/12/head:pr-12; git fetch origin refs/pull/7/merge pull/12/head # https://github.com/o/r/pull/9";
        assert_eq!(wants(two), wanted(&["refs/pull/12/head", "refs/pull/7/merge"], false));
        // Where it is written in the bot's repo is the bot's business, and a loop names them elsewhere
        let mine = "git fetch origin +pull/12/head:refs/qa/12; for r in pull/7/head; do git fetch origin $r; done";
        assert_eq!(wants(mine), wanted(&["refs/pull/12/head", "refs/pull/7/head"], false));
    }

    #[test]
    fn a_commit_fetched_by_its_full_id_is_named_to_github() {
        let (a, b) = ("a1".repeat(20), "b2".repeat(20));
        let ids = |c: &str| wants(c).unwrap().ids;
        assert_eq!(ids(&format!("git worktree list; git fetch origin {a} +{b}:refs/qa/b")), [a.clone(), b.clone()]);
        assert_eq!(ids(&format!("S={a}; git fetch -q origin \"$S\" && git checkout -q $S")), std::slice::from_ref(&a));
        assert_eq!(ids(&format!("git fetch origin main; git show {a}")), Vec::<String>::new(), "only shown");
        assert_eq!(ids(&format!("git fetch origin main:{a}")), Vec::<String>::new());
        assert_eq!(ids("git fetch origin a1b2c3d"), Vec::<String>::new(), "GitHub takes full ids only");
    }

    #[test]
    fn a_command_the_copy_cant_answer_for_runs_as_it_always_has() {
        for c in [
            // No fetch in it
            "git status; git log origin/main",
            "ls fetch; cat pull",
            "git stash pull",
            "git ls-remote --get-url origin",
            "git config alias.f fetch",
            // Refs the copy doesn't have: git would say they aren't on GitHub
            "git fetch origin '+refs/pull/*/head:refs/remotes/origin/pr/*'",
            "git fetch origin pull/$n/head",
            "git ls-remote origin 'refs/pull/12/*'",
            "git fetch origin refs/notes/commits",
            "git fetch origin '+refs/*:refs/*'",
            // The copy's name would stay in a commit message, or in the repo's settings
            "git fetch origin main; git merge FETCH_HEAD",
            "git pull --no-rebase origin main",
            "git pull --no-ff",
            "git pull --ff origin main",
            "git -c pull.rebase=false pull",
            "git config pull.ff true && git pull",
            "git fetch; git remote add x $(git remote get-url origin)",
            "git fetch; git clone \"$(git remote get-url origin)\" /tmp/x",
            // Its own settings for git
            "GIT_CONFIG_COUNT=0 git fetch origin",
        ] {
            assert_eq!(wants(c), None, "{c}");
        }
        assert_eq!(wants(&format!("git fetch origin # {}", "x".repeat(MAX_READ))), None, "too long to read");
    }

    #[test]
    fn only_origin_or_the_one_remote_is_stood_in_for() {
        let set = |list: &[(&str, &str)]| list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        let some = |n: &str, u: &str| Some((n.to_string(), u.to_string()));
        let rule = "+refs/heads/*:refs/remotes/origin/*";
        assert_eq!(remote_in(&set(&[("remote.origin.url", "u"), ("remote.origin.fetch", rule), ("remote.up.url", "v")])), some("origin", "u"));
        assert_eq!(remote_in(&set(&[("remote.up.url", "v"), ("remote.up.fetch", "+refs/heads/main:refs/remotes/up/main")])), some("up", "v"));
        assert_eq!(remote_in(&set(&[("remote.a.url", "u"), ("remote.b.url", "v")])), None, "which one?");
        assert_eq!(remote_in(&set(&[("remote.origin.url", "u"), ("remote.origin.url", "v")])), None, "two addresses");
        assert_eq!(remote_in(&set(&[("remote.origin.url", "u"), ("remote.origin.fetch", rule), ("remote.origin.fetch", "+refs/pull/*/head:refs/pr/*")])), None);
        assert_eq!(remote_in(&[]), None);
        assert!(pull_merges(&set(&[("pull.rebase", "false")])) && pull_merges(&set(&[("branch.main.rebase", "No")])) && pull_merges(&set(&[("pull.ff", "true")])));
        assert!(!pull_merges(&set(&[("pull.rebase", "true"), ("pull.ff", "only"), ("branch.main.remote", "origin")])));
    }

    #[test]
    #[cfg(unix)]
    fn the_settings_move_only_this_repos_address_and_go_with_the_copy() {
        let t = tempfile::tempdir().unwrap();
        let (data, temp) = (t.path().join("da ta"), t.path().join("te \"mp\""));
        let mirror = data.join("dev").join("s1").join(format!("fetch-{}-0a1b2c3d.git", "a".repeat(32)));
        std::fs::create_dir_all(&mirror).unwrap();
        std::fs::create_dir_all(&temp).unwrap();
        let app = "https://github.com/demo-org/demo-app";
        let lent = Lent::new(Scratch(mirror.clone()), &temp, "demo-org/demo-app", app, true).unwrap();
        let copy = lent.shown.join("github.com/demo-org/demo-app.git");
        assert_eq!(copy.canonicalize().unwrap(), mirror.canonicalize().unwrap());
        // As git reads them
        let ask = |address: &str, push: bool| {
            let push = if push { "--push" } else { "--all" };
            let script = lent.command(&format!("git init -q . && git config remote.origin.url {address} && git remote get-url {push} origin"));
            let out = std::process::Command::new("sh").arg("-c").arg(script).current_dir(t.path()).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim_end().to_string()
        };
        let there = copy.display().to_string();
        for (address, reads) in [
            (app.to_string(), there.clone()),
            (format!("{app}.git"), there.clone()),
            (format!("{app}-docs.git"), format!("{app}-docs.git")),
            (format!("{app}2"), format!("{app}2")),
            (format!("{app}.github.io.git"), format!("{app}.github.io.git")),
            ("https://github.com/demo-org/other.git".to_string(), "https://github.com/demo-org/other.git".to_string()),
        ] {
            assert_eq!(ask(&address, false), reads, "{address}");
            assert_eq!(ask(&address, true), address, "a push goes where it always went");
        }
        // What a stopped kwant leaves is found again, and nothing else is
        let other = temp.join(format!("{LENT_PREFIX}other"));
        std::fs::create_dir_all(&other).unwrap();
        std::os::unix::fs::symlink("/somewhere/else", other.join("copy")).unwrap();
        std::fs::create_dir_all(data.join("dev").join("s1").join("github.com_demo-org_demo-app-0a1b2c3d.git")).unwrap();
        let mut found = leftovers(&data, &temp);
        found.sort();
        let mut want = vec![mirror.canonicalize().unwrap(), lent.shown.clone()];
        want.sort();
        assert_eq!(found, want);
        let shown = lent.shown.clone();
        drop(lent);
        assert!(!shown.exists() && !mirror.exists(), "both are gone");
        assert!(leftovers(&data, &temp).is_empty());
    }

    #[test]
    fn the_lines_never_send_the_person_for_a_token() {
        let heads: Vec<(String, String)> = (0..12).map(|i| (format!("b{i:02}"), format!("{i:040}"))).collect();
        let many = fetched_line("o/r", "origin", &heads);
        assert!(many.starts_with("kwant fetched 12 branches from o/r") && many.ends_with("and 2 more."), "{many}");
        for e in [GitError::Auth, GitError::NotFound, GitError::Timeout, GitError::Unreachable, GitError::RepoTooBig, GitError::Failed] {
            let t = failed("o/r", e).to_lowercase();
            assert!(t.starts_with("nothing was fetched"), "{t}");
            for never in ["add a token", "reconnect", "personal access token"] {
                assert!(!t.contains(never), "{t}");
            }
        }
        assert!(no_branch("o/r", &["nope".into()]).contains("has no branch named `nope`."));
    }
}
