//! What a repo's manifests point at (brief item 3): packages counted per registry, and links to
//! folders and repos outside it, each with the line that declares it. Read from the manifests'
//! text at the drawn commit; nothing is installed, built or run, and no other folder is read
//! (only whether a linked path exists).
//!
//! Read: Cargo path and git deps and workspace members; package.json `file:`, `link:`,
//! `workspace:` and git deps and workspaces; go.mod `replace … => ../x`; pyproject and
//! requirements path and git deps (`-e ../x`); `.gitmodules`; docker-compose `build` contexts
//! outside the repo. Gradle, .csproj and SwiftPM come later.
//!
//! A project's linked folders (project-map-linked B2a) are read the same way, within the same
//! per-map caps ([`read_folders`]): each line they declare keeps its folder's id, and only that
//! folder's parts use it.

use super::{path_holds, Part, MAIN_FOLDER, WHY_NOT_YET};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Manifests read per map.
pub const MAX_MANIFESTS: usize = 200;
/// Bytes of one manifest read; a bigger one is skipped.
pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
/// Links kept per map.
pub const MAX_LINKS: usize = 50;
/// Lines kept per link.
pub const MAX_DECLARED: usize = 10;
/// In-repo path deps kept.
pub const MAX_INSIDE_LINKS: usize = 30;
/// Characters of a declaring line kept.
const MAX_LINE_TEXT: usize = 200;
/// Folders never read.
pub const SKIP_DIRS: [&str; 8] = ["node_modules", "target", ".git", "vendor", ".venv", "venv", "site-packages", "__pycache__"];

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Deps {
    pub registries: Vec<Registry>,
    pub links: Vec<Link>,
    pub inside_links: Vec<InsideLink>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Registry {
    pub ecosystem: String,
    pub label: String,
    pub count: usize,
    pub registry: String,
    /// The repo's own manifests that declare these packages (repo paths).
    pub manifests: Vec<String>,
    /// The linked folders' manifests that declare them, each with its folder's id.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub in_linked: Vec<LinkedManifest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkedManifest {
    pub folder_id: String,
    /// From that folder's top.
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Link {
    pub id: String,
    pub name: String,
    /// `local_folder` or `git_repo`.
    pub kind: String,
    /// local_folder: `{path, exists}`; git_repo: `{url, ref, copy_here}`.
    #[serde(rename = "where")]
    pub place: Value,
    pub declared_in: Vec<Declared>,
    pub used_by: Vec<String>,
    pub linked: bool,
    pub can_add: bool,
    pub why_not: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Declared {
    /// From the top of the folder that declares it.
    pub file: String,
    pub line: usize,
    pub text: String,
    /// The linked folder whose manifest declares it; absent for the repo's own folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
}

/// A path dep that stays inside the repo (or inside the linked folder that declares it, or
/// points from a linked folder into the repo's own folder): drawn as an arrow, never a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InsideLink {
    pub from: String,
    pub text: String,
    pub note: String,
    /// The linked folder `from` is in; absent for the repo's own folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
}

pub const INSIDE_REPO: &str = "inside this repo";
pub const INSIDE_LINKED: &str = "inside its own folder";
pub const INTO_MAIN: &str = "inside this project's own folder";

/// Whether repo path `path` is a manifest this reads.
pub fn is_manifest(path: &str) -> bool {
    let segs: Vec<&str> = path.split('/').collect();
    if segs[..segs.len() - 1].iter().any(|s| SKIP_DIRS.contains(s)) {
        return false;
    }
    let name = segs[segs.len() - 1];
    let lower = name.to_ascii_lowercase();
    matches!(name, "Cargo.toml" | "package.json" | "go.mod" | "pyproject.toml")
        || (name == ".gitmodules" && segs.len() == 1)
        || is_requirements(path)
        || is_compose(&lower)
}

fn is_requirements(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    lower.ends_with(".txt") && (name.starts_with("requirements") || lower.split('/').rev().nth(1) == Some("requirements"))
}

fn is_compose(lower_name: &str) -> bool {
    (lower_name.starts_with("docker-compose") || lower_name.starts_with("compose.")) && (lower_name.ends_with(".yml") || lower_name.ends_with(".yaml"))
}

/// Which manifests to read out of `(path, size)` pairs: the top ones first, at most
/// [`MAX_MANIFESTS`], none over [`MAX_MANIFEST_BYTES`].
pub fn pick<'a>(files: impl Iterator<Item = (&'a str, u64)>) -> Vec<&'a str> {
    let mut picked: Vec<&str> = files.filter(|(p, size)| *size <= MAX_MANIFEST_BYTES && is_manifest(p)).map(|(p, _)| p).collect();
    picked.sort_by_key(|p| (p.matches('/').count(), *p));
    picked.truncate(MAX_MANIFESTS);
    picked
}

/// What's left of a map's manifest caps ([`MAX_MANIFESTS`] and the caller's byte cap) as its
/// folders are read in turn, the repo's own first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Left {
    pub manifests: usize,
    pub bytes: usize,
}

impl Left {
    pub fn new(bytes: usize) -> Left {
        Left { manifests: MAX_MANIFESTS, bytes }
    }

    /// Whether one more manifest may be read.
    pub fn open(&self) -> bool {
        self.manifests > 0 && self.bytes > 0
    }

    /// One manifest of `bytes` was read.
    pub fn took(&mut self, bytes: usize) {
        self.manifests = self.manifests.saturating_sub(1);
        self.bytes = self.bytes.saturating_sub(bytes);
    }
}

/// Where linked paths resolve: the repo's own folder on this machine, and the home folder
/// shown as `~`. Without a folder, a link keeps its repo-relative path and `exists: false`.
#[derive(Debug, Clone, Default)]
pub struct Place {
    pub root: Option<PathBuf>,
    pub home: Option<PathBuf>,
}

/// What one manifest line declares.
#[derive(Debug, Clone, PartialEq)]
enum Found {
    Package { eco: &'static str, name: String },
    Path { at: Declared, rel: String, note_inside: bool },
    Git { at: Declared, url: String, rev: Option<String>, copy_here: bool },
}

type Packages = (BTreeSet<String>, Vec<String>, Vec<LinkedManifest>);

/// One folder's manifests for [`read_folders`]: the repo's own (`folder_id: None`) or a linked
/// folder's, with paths from that folder's top.
#[derive(Debug, Clone)]
pub struct Folder<'a> {
    pub folder_id: Option<&'a str>,
    pub manifests: &'a [(String, String)],
    pub place: Place,
}

/// The deps of `manifests` (`(repo path, text)`), resolved against `place`.
pub fn read(manifests: &[(String, String)], place: &Place) -> Deps {
    read_folders(&[Folder { folder_id: None, manifests, place: place.clone() }])
}

/// The deps of a project's folders together, the repo's own first: one link per place it points
/// at, whichever folders declare it (each line keeps its folder's id), and at most [`MAX_LINKS`],
/// [`MAX_DECLARED`] and [`MAX_INSIDE_LINKS`] in all. A linked folder's path into the repo's own
/// folder is an inside arrow, not a link. The caller keeps all folders' manifests within
/// [`MAX_MANIFESTS`] and the byte cap.
pub fn read_folders(folders: &[Folder]) -> Deps {
    // Per ecosystem: the package names, the repo's own manifests and the linked folders'
    let mut packages: BTreeMap<&'static str, Packages> = BTreeMap::new();
    let mut deps = Deps::default();
    // Links in the order first seen, merged by where they point
    let mut links: Vec<(String, Link)> = Vec::new();
    // The repo's own folder as written and as it really is (a linked folder's paths resolve from
    // its real path, and /tmp or /var may be shortcuts)
    let main_roots: Vec<PathBuf> = folders
        .iter()
        .find(|f| f.folder_id.is_none())
        .and_then(|f| f.place.root.clone())
        .map(|r| {
            let real = std::fs::canonicalize(&r).ok().filter(|real| *real != r);
            std::iter::once(r).chain(real).collect()
        })
        .unwrap_or_default();
    for folder in folders {
        let place = &folder.place;
        let tag = |mut d: Declared| {
            d.folder_id = folder.folder_id.map(str::to_string);
            d
        };
        for (file, text) in folder.manifests {
            let name = file.rsplit('/').next().unwrap_or(file);
            let found = match name {
                "Cargo.toml" => cargo(file, text),
                "package.json" => package_json(file, text),
                "go.mod" => go_mod(file, text),
                "pyproject.toml" => pyproject(file, text),
                ".gitmodules" => gitmodules(file, text),
                _ if is_requirements(file) => requirements(file, text),
                _ if is_compose(&name.to_ascii_lowercase()) => compose(file, text),
                _ => Vec::new(),
            };
            for f in found {
                match f {
                    Found::Package { eco, name } => {
                        let (names, files, in_linked) = packages.entry(eco).or_default();
                        names.insert(name);
                        match folder.folder_id {
                            None if !files.contains(file) => files.push(file.clone()),
                            Some(id) => {
                                let m = LinkedManifest { folder_id: id.into(), file: file.clone() };
                                if !in_linked.contains(&m) {
                                    in_linked.push(m);
                                }
                            }
                            None => {}
                        }
                    }
                    Found::Path { at, rel, note_inside } => match resolve(file, &rel, place) {
                        Resolved::Inside => {
                            if note_inside && deps.inside_links.len() < MAX_INSIDE_LINKS {
                                let note = if folder.folder_id.is_some() { INSIDE_LINKED } else { INSIDE_REPO };
                                deps.inside_links.push(InsideLink { from: at.file.clone(), text: at.text.clone(), note: note.into(), folder_id: folder.folder_id.map(Into::into) });
                            }
                        }
                        Resolved::Outside { key, .. } if folder.folder_id.is_some() && main_roots.iter().any(|r| Path::new(&key).starts_with(r)) => {
                            if note_inside && deps.inside_links.len() < MAX_INSIDE_LINKS {
                                deps.inside_links.push(InsideLink { from: at.file.clone(), text: at.text.clone(), note: INTO_MAIN.into(), folder_id: folder.folder_id.map(Into::into) });
                            }
                        }
                        Resolved::Outside { key, shown, exists, name } => {
                            add_link(&mut links, key, tag(at), || Link {
                                id: String::new(),
                                name,
                                kind: "local_folder".into(),
                                place: json!({"path": shown, "exists": exists}),
                                declared_in: Vec::new(),
                                used_by: Vec::new(),
                                linked: false,
                                can_add: false,
                                why_not: Some(WHY_NOT_YET.into()),
                            });
                        }
                    },
                    Found::Git { at, url, rev, copy_here } => {
                        let shown = clean_url(&url);
                        let name = shown.trim_end_matches('/').rsplit(['/', ':']).next().unwrap_or(&shown).to_string();
                        let key = format!("git:{shown}#{}", rev.as_deref().unwrap_or(""));
                        add_link(&mut links, key, tag(at), || Link {
                            id: String::new(),
                            name,
                            kind: "git_repo".into(),
                            place: json!({"url": shown, "ref": rev, "copy_here": copy_here}),
                            declared_in: Vec::new(),
                            used_by: Vec::new(),
                            linked: false,
                            can_add: false,
                            why_not: Some(WHY_NOT_YET.into()),
                        });
                    }
                }
            }
        }
    }
    let mut ids = BTreeSet::new();
    for (_, mut link) in links {
        let base = slug(&link.name);
        let mut id = base.clone();
        let mut n = 2;
        while !ids.insert(id.clone()) {
            id = format!("{base}-{n}");
            n += 1;
        }
        link.id = id;
        deps.links.push(link);
    }
    for (eco, (names, files, in_linked)) in packages {
        let (label, registry) = match eco {
            "cargo" => ("Rust crates", "crates.io"),
            "npm" => ("npm packages", "npmjs.com"),
            "go" => ("Go modules", "proxy.golang.org"),
            "pypi" => ("Python packages", "pypi.org"),
            _ => ("Docker images", "Docker Hub"),
        };
        deps.registries.push(Registry { ecosystem: eco.into(), label: label.into(), count: names.len(), registry: registry.into(), manifests: files, in_linked });
    }
    deps
}

/// Each link's `used_by`: the inside parts whose paths hold a manifest that declares it, in the
/// folder that declares it (a part with no `folder_id` is the repo's own folder's).
pub fn fill_used_by(deps: &mut Deps, parts: &[Part]) {
    for link in deps.links.iter_mut() {
        link.used_by = parts
            .iter()
            .filter(|p| {
                let folder = p.folder_id.as_deref().unwrap_or(MAIN_FOLDER);
                p.place == "inside"
                    && link.declared_in.iter().any(|d| d.folder_id.as_deref().unwrap_or(MAIN_FOLDER) == folder && p.paths.iter().any(|path| path_holds(path, &d.file)))
            })
            .map(|p| p.id.clone())
            .collect();
    }
}

fn add_link(links: &mut Vec<(String, Link)>, key: String, at: Declared, new: impl FnOnce() -> Link) {
    if let Some((_, link)) = links.iter_mut().find(|(k, _)| *k == key) {
        if link.declared_in.len() < MAX_DECLARED && !link.declared_in.contains(&at) {
            link.declared_in.push(at);
        }
        return;
    }
    if links.len() < MAX_LINKS {
        let mut link = new();
        link.declared_in.push(at);
        links.push((key, link));
    }
}

enum Resolved {
    Inside,
    Outside { key: String, shown: String, exists: bool, name: String },
}

/// `rel` as written in `file`, resolved by its words alone (nothing is followed).
fn resolve(file: &str, rel: &str, place: &Place) -> Resolved {
    let rel = rel.trim();
    let abs_written = rel.starts_with('/') || rel.starts_with("~/");
    if !abs_written {
        let dir = file.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        let (up, segs) = normalize(&format!("{dir}/{rel}"));
        if up == 0 {
            return Resolved::Inside;
        }
        let shown_rel = format!("{}{}", "../".repeat(up), segs.join("/"));
        let name = segs.last().cloned().unwrap_or_else(|| "folder".into());
        return match &place.root {
            Some(root) => {
                let abs = lexical(root, &shown_rel);
                let exists = abs.exists();
                let shown = tilde(&abs, place.home.as_deref());
                Resolved::Outside { key: abs.to_string_lossy().into_owned(), shown, exists, name }
            }
            None => Resolved::Outside { key: shown_rel.clone(), shown: shown_rel.trim_end_matches('/').to_string(), exists: false, name },
        };
    }
    let abs = match (rel.strip_prefix("~/"), &place.home) {
        (Some(rest), Some(home)) => lexical(home, rest),
        (Some(_), None) => PathBuf::from(rel),
        (None, _) => lexical(Path::new("/"), rel),
    };
    let name = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "folder".into());
    // Inside the repo after all (an absolute path into its own folder)
    if place.root.as_ref().is_some_and(|r| abs.starts_with(r)) {
        return Resolved::Inside;
    }
    let exists = abs.is_absolute() && abs.exists();
    Resolved::Outside { key: abs.to_string_lossy().into_owned(), shown: tilde(&abs, place.home.as_deref()), exists, name }
}

/// A repo-relative path's segments, and how many folders above the repo's top it goes.
fn normalize(path: &str) -> (usize, Vec<String>) {
    let mut up = 0;
    let mut segs: Vec<String> = Vec::new();
    for s in path.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                if segs.pop().is_none() {
                    up += 1;
                }
            }
            s => segs.push(s.to_string()),
        }
    }
    (up, segs)
}

fn lexical(base: &Path, rel: &str) -> PathBuf {
    let mut out = base.to_path_buf();
    for s in rel.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    out
}

fn tilde(abs: &Path, home: Option<&Path>) -> String {
    if let Some(rest) = home.and_then(|h| abs.strip_prefix(h).ok()) {
        if rest.as_os_str().is_empty() {
            return "~".into();
        }
        return format!("~/{}", rest.to_string_lossy());
    }
    abs.to_string_lossy().into_owned()
}

fn slug(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let s = s.trim_matches('-').chars().take(40).collect::<String>();
    if s.is_empty() {
        "link".into()
    } else {
        s
    }
}

/// A git URL as shown: no scheme, no user or password, no query, no `.git`.
/// `git@github.com:you/x.git` → `github.com/you/x`; npm's `you/x` → `github.com/you/x`.
pub fn clean_url(url: &str) -> String {
    let mut u = url.trim().trim_start_matches("git+");
    for p in ["github:", "gitlab:", "bitbucket:"] {
        if let Some(rest) = u.strip_prefix(p) {
            let host = format!("{}.{}", &p[..p.len() - 1], if p == "bitbucket:" { "org" } else { "com" });
            return clean_url(&format!("https://{host}/{rest}"));
        }
    }
    let had_scheme = u.contains("://");
    if let Some((_, rest)) = u.split_once("://") {
        u = rest;
    }
    // userinfo: everything before the first @ of the host part
    let host_end = u.find('/').unwrap_or(u.len());
    let host_part = &u[..host_end];
    let after_user = match host_part.rfind('@') {
        Some(at) => &u[at + 1..],
        None => u,
    };
    let mut s = after_user.split(['?', '#']).next().unwrap_or("").to_string();
    if !had_scheme {
        if let Some((host, path)) = s.split_once(':') {
            if !host.contains('/') {
                s = format!("{host}/{path}");
            }
        }
        if !s.contains('.') || s.split('/').next().is_some_and(|h| !h.contains('.')) {
            s = format!("github.com/{s}");
        }
    }
    let s = s.trim_end_matches('/');
    s.strip_suffix(".git").unwrap_or(s).to_string()
}

/// A declaring line as kept: trimmed, cut, any `user:password@` taken out of URLs.
fn line_text(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw.trim();
    while let Some(i) = rest.find("://") {
        out.push_str(&rest[..i + 3]);
        rest = &rest[i + 3..];
        let end = rest.find(|c: char| c == '/' || c.is_whitespace() || c == '"' || c == '\'').unwrap_or(rest.len());
        if let Some(at) = rest[..end].rfind('@') {
            rest = &rest[at + 1..];
        }
    }
    out.push_str(rest);
    if out.chars().count() > MAX_LINE_TEXT {
        out = format!("{}…", out.chars().take(MAX_LINE_TEXT).collect::<String>());
    }
    out
}

fn at(file: &str, line: usize, raw: &str) -> Declared {
    Declared { file: file.into(), line, text: line_text(raw), folder_id: None }
}

/// A line without its `#` comment (outside quotes).
fn uncomment(line: &str) -> &str {
    let mut quote = None;
    for (i, c) in line.char_indices() {
        match (c, quote) {
            ('"' | '\'', None) => quote = Some(c),
            (c, Some(q)) if c == q => quote = None,
            ('#', None) => return &line[..i],
            _ => {}
        }
    }
    line
}

/// The quoted strings on a line, in order.
fn quoted(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = line.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        if c == '"' || c == '\'' {
            let mut s = String::new();
            for (_, d) in chars.by_ref() {
                if d == c {
                    break;
                }
                s.push(d);
            }
            out.push(s);
        }
    }
    out
}

/// `key = "value"` inside an inline table or on its own line.
fn kv(text: &str, key: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = text[from..].find(key) {
        let start = from + i;
        from = start + key.len();
        let before = text[..start].chars().last();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            continue;
        }
        let rest = text[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        return quoted(rest).into_iter().next().filter(|_| rest.starts_with('"') || rest.starts_with('\''));
    }
    None
}

fn kv_true(text: &str, key: &str) -> bool {
    text.split([',', '{', '}']).any(|kvp| kvp.split_once('=').is_some_and(|(k, v)| k.trim() == key && v.trim() == "true"))
}

/// `name = …` on a line: the key, unquoted.
fn key_of(line: &str) -> Option<(String, &str)> {
    let (k, v) = line.split_once('=')?;
    let k = k.trim().trim_matches(['"', '\'']);
    (!k.is_empty() && !k.contains(' ')).then(|| (k.to_string(), v.trim()))
}

fn header(line: &str) -> Option<String> {
    let t = line.trim();
    (t.starts_with('[') && t.ends_with(']')).then(|| t.trim_matches(['[', ']']).trim().to_string())
}

fn git_ref(text: &str) -> Option<String> {
    ["tag", "branch", "rev"].iter().find_map(|k| kv(text, k))
}

// Cargo.toml -----------------------------------------------------------------------------------

fn is_cargo_dep_section(s: &str) -> bool {
    ["dependencies", "dev-dependencies", "build-dependencies"].iter().any(|d| s == *d || s.ends_with(&format!(".{d}")))
}

fn cargo(file: &str, text: &str) -> Vec<Found> {
    let mut out = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut section = String::new();
    // `[dependencies.name]`: its name, and whether a path or git line was seen
    let mut table: Option<(String, bool)> = None;
    let mut in_members = false;
    let close_table = |table: &mut Option<(String, bool)>, out: &mut Vec<Found>| {
        if let Some((name, false)) = table.take() {
            out.push(Found::Package { eco: "cargo", name });
        }
    };
    for (i, raw) in lines.iter().enumerate() {
        let line = uncomment(raw).trim();
        if in_members {
            for m in quoted(line) {
                out.push(Found::Path { at: at(file, i + 1, raw), rel: m, note_inside: false });
            }
            if line.contains(']') {
                in_members = false;
            }
            continue;
        }
        if let Some(h) = header(line) {
            close_table(&mut table, &mut out);
            section = h.clone();
            if let Some((sec, name)) = h.rsplit_once('.') {
                if is_cargo_dep_section(sec) {
                    table = Some((name.trim_matches('"').to_string(), false));
                }
            }
            continue;
        }
        if let Some((name, _)) = &mut table {
            let name = name.clone();
            if let Some(p) = kv(line, "path") {
                out.push(Found::Path { at: at(file, i + 1, raw), rel: p, note_inside: true });
                table = Some((name, true));
            } else if let Some(u) = kv(line, "git") {
                let rest: String = lines[i..].iter().take_while(|l| header(l).is_none() || l.trim() == lines[i].trim()).copied().collect::<Vec<_>>().join(",");
                out.push(Found::Git { at: at(file, i + 1, raw), url: u, rev: git_ref(&rest), copy_here: false });
                table = Some((name, true));
            } else if kv_true(line, "workspace") {
                table = Some((name, true));
            }
            continue;
        }
        if section == "workspace" {
            if let Some((k, v)) = key_of(line) {
                if k == "members" {
                    for m in quoted(v) {
                        out.push(Found::Path { at: at(file, i + 1, raw), rel: m, note_inside: false });
                    }
                    in_members = v.contains('[') && !v.contains(']');
                }
            }
            continue;
        }
        if !is_cargo_dep_section(&section) {
            continue;
        }
        let Some((name, v)) = key_of(line) else { continue };
        if v.starts_with('"') || v.starts_with('\'') {
            out.push(Found::Package { eco: "cargo", name });
        } else if let Some(p) = kv(v, "path") {
            out.push(Found::Path { at: at(file, i + 1, raw), rel: p, note_inside: true });
        } else if let Some(u) = kv(v, "git") {
            out.push(Found::Git { at: at(file, i + 1, raw), url: u, rev: git_ref(v), copy_here: false });
        } else if !kv_true(v, "workspace") {
            out.push(Found::Package { eco: "cargo", name });
        }
    }
    close_table(&mut table, &mut out);
    out
}

// package.json ---------------------------------------------------------------------------------

fn is_git_spec(spec: &str) -> bool {
    let s = spec.trim();
    if ["git+", "git://", "git@", "github:", "gitlab:", "bitbucket:"].iter().any(|p| s.starts_with(p)) {
        return true;
    }
    if (s.starts_with("https://") || s.starts_with("http://")) && (s.contains(".git") || s.contains("github.com/")) && !s.ends_with(".tgz") {
        return true;
    }
    // npm's `owner/repo` and `owner/repo#ref`
    let base = s.split('#').next().unwrap_or(s);
    let mut parts = base.split('/');
    matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if !a.is_empty() && !b.is_empty() && !a.starts_with('@') && !a.contains(':')
        && base.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c)))
}

/// The line of `text` holding `"key"` and, if given, `value`, at or after line `from` (1-based).
fn find_line(lines: &[&str], from: usize, key: &str, value: Option<&str>) -> Option<usize> {
    let k = format!("\"{key}\"");
    (from.saturating_sub(1)..lines.len()).find(|&i| lines[i].contains(&k) && value.is_none_or(|v| lines[i].contains(v))).map(|i| i + 1)
}

fn package_json(file: &str, text: &str) -> Vec<Found> {
    let mut out = package_json_unsorted(file, text);
    // In the file's line order, whatever order the JSON reader keeps keys in
    out.sort_by_key(|f| match f {
        Found::Path { at, .. } | Found::Git { at, .. } => at.line,
        Found::Package { .. } => 0,
    });
    out
}

fn package_json_unsorted(file: &str, text: &str) -> Vec<Found> {
    let mut out = Vec::new();
    let Ok(Value::Object(doc)) = serde_json::from_str::<Value>(text) else { return out };
    let lines: Vec<&str> = text.lines().collect();
    let line_of = |n: usize| lines.get(n.saturating_sub(1)).copied().unwrap_or("");
    for section in ["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"] {
        let Some(Value::Object(list)) = doc.get(section) else { continue };
        let sec_line = find_line(&lines, 1, section, None).unwrap_or(1);
        for (name, spec) in list {
            let Some(spec) = spec.as_str() else { continue };
            let n = find_line(&lines, sec_line, name, Some(spec)).or_else(|| find_line(&lines, 1, name, None)).unwrap_or(1);
            let raw = line_of(n);
            if let Some(rel) = spec.strip_prefix("file:").or_else(|| spec.strip_prefix("link:")) {
                out.push(Found::Path { at: at(file, n, raw), rel: rel.trim_start_matches("//").to_string(), note_inside: true });
            } else if spec.starts_with("workspace:") {
                // A package of this repo's own workspace
            } else if is_git_spec(spec) {
                let (url, rev) = match spec.split_once('#') {
                    Some((u, r)) => (u.to_string(), Some(r.trim_start_matches("semver:").to_string()).filter(|r| !r.is_empty())),
                    None => (spec.to_string(), None),
                };
                out.push(Found::Git { at: at(file, n, raw), url, rev, copy_here: false });
            } else {
                out.push(Found::Package { eco: "npm", name: name.clone() });
            }
        }
    }
    let workspaces = match doc.get("workspaces") {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::Object(o)) => o.get("packages").and_then(Value::as_array).cloned().unwrap_or_default(),
        _ => Vec::new(),
    };
    let ws_line = find_line(&lines, 1, "workspaces", None).unwrap_or(1);
    for w in workspaces.iter().filter_map(Value::as_str) {
        let n = find_line(&lines, ws_line, w, None).unwrap_or(ws_line);
        out.push(Found::Path { at: at(file, n, line_of(n)), rel: w.to_string(), note_inside: false });
    }
    out
}

// go.mod ---------------------------------------------------------------------------------------

fn go_mod(file: &str, text: &str) -> Vec<Found> {
    let mut out = Vec::new();
    let mut block = "";
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split("//").next().unwrap_or("").trim();
        if line == ")" {
            block = "";
            continue;
        }
        let (kind, rest) = if !block.is_empty() {
            (block, line)
        } else if let Some(r) = line.strip_prefix("require ") {
            if r.trim() == "(" {
                block = "require";
                continue;
            }
            ("require", r)
        } else if let Some(r) = line.strip_prefix("replace ") {
            if r.trim() == "(" {
                block = "replace";
                continue;
            }
            ("replace", r)
        } else {
            continue;
        };
        match kind {
            "require" => {
                if let Some(m) = rest.split_whitespace().next() {
                    out.push(Found::Package { eco: "go", name: m.to_string() });
                }
            }
            "replace" => {
                let Some((_, to)) = rest.split_once("=>") else { continue };
                let target = to.split_whitespace().next().unwrap_or("");
                if target.starts_with("./") || target.starts_with("../") || target.starts_with('/') {
                    out.push(Found::Path { at: at(file, i + 1, raw), rel: target.to_string(), note_inside: true });
                }
            }
            _ => {}
        }
    }
    out
}

// Python ---------------------------------------------------------------------------------------

/// One PEP 508 requirement or requirements-file line.
fn requirement(file: &str, n: usize, raw: &str, req: &str) -> Option<Found> {
    let r = req.trim();
    let r = r.strip_prefix("-e ").or_else(|| r.strip_prefix("--editable ")).map(str::trim).unwrap_or(r);
    if r.is_empty() || r.starts_with('-') {
        return None;
    }
    let target = match r.split_once(" @ ").or_else(|| r.split_once('@').filter(|(n, u)| !n.contains(':') && u.contains(':'))) {
        Some((_, url)) => url.trim(),
        None => r,
    };
    if target.starts_with("git+") {
        let (url, rev) = git_with_ref(target);
        return Some(Found::Git { at: at(file, n, raw), url, rev, copy_here: false });
    }
    if let Some(p) = target.strip_prefix("file://").or_else(|| target.strip_prefix("file:")) {
        return Some(Found::Path { at: at(file, n, raw), rel: p.split('#').next().unwrap_or(p).to_string(), note_inside: true });
    }
    if target.starts_with("./") || target.starts_with("../") || target.starts_with('/') || target == "." {
        return Some(Found::Path { at: at(file, n, raw), rel: target.split('#').next().unwrap_or(target).to_string(), note_inside: true });
    }
    let name: String = r.chars().take_while(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect();
    (!name.is_empty() && !r.contains("://")).then(|| Found::Package { eco: "pypi", name: name.to_ascii_lowercase().replace('_', "-") })
}

/// `git+https://host/x.git@v0.4#egg=x` → (`git+https://host/x.git`, `v0.4`).
fn git_with_ref(target: &str) -> (String, Option<String>) {
    let no_frag = target.split('#').next().unwrap_or(target);
    let path_start = no_frag.find("://").map(|i| i + 3).unwrap_or(0);
    let path_from = no_frag[path_start..].find('/').map(|i| path_start + i).unwrap_or(no_frag.len());
    match no_frag[path_from..].rfind('@') {
        Some(i) => (no_frag[..path_from + i].to_string(), Some(no_frag[path_from + i + 1..].to_string())),
        None => (no_frag.to_string(), None),
    }
}

fn requirements(file: &str, text: &str) -> Vec<Found> {
    text.lines()
        .enumerate()
        .filter_map(|(i, raw)| {
            let line = raw.split(" #").next().unwrap_or("").trim();
            (!line.starts_with('#')).then_some(())?;
            requirement(file, i + 1, raw, line)
        })
        .collect()
}

fn pyproject(file: &str, text: &str) -> Vec<Found> {
    let mut out = Vec::new();
    let mut section = String::new();
    // Inside a multi-line array of requirement strings (`true`) or of member paths (`false`)
    let mut array: Option<bool> = None;
    for (i, raw) in text.lines().enumerate() {
        let line = uncomment(raw).trim();
        if let Some(reqs) = array {
            for s in quoted(line) {
                if reqs {
                    out.extend(requirement(file, i + 1, raw, &s));
                } else {
                    out.push(Found::Path { at: at(file, i + 1, raw), rel: s, note_inside: false });
                }
            }
            if line.contains(']') {
                array = None;
            }
            continue;
        }
        if let Some(h) = header(line) {
            section = h;
            continue;
        }
        let Some((key, v)) = key_of(line) else { continue };
        let opens = v.starts_with('[') && !v.contains(']');
        let poetry = section.starts_with("tool.poetry.") && section.ends_with("dependencies");
        if (section == "project" && key == "dependencies") || section == "project.optional-dependencies" || section == "dependency-groups" {
            for s in quoted(v) {
                out.extend(requirement(file, i + 1, raw, &s));
            }
            if opens {
                array = Some(true);
            }
        } else if section == "tool.uv.workspace" && key == "members" {
            for s in quoted(v) {
                out.push(Found::Path { at: at(file, i + 1, raw), rel: s, note_inside: false });
            }
            if opens {
                array = Some(false);
            }
        } else if poetry || section == "tool.uv.sources" {
            if let Some(p) = kv(v, "path") {
                out.push(Found::Path { at: at(file, i + 1, raw), rel: p, note_inside: true });
            } else if let Some(u) = kv(v, "git") {
                out.push(Found::Git { at: at(file, i + 1, raw), url: u, rev: git_ref(v), copy_here: false });
            } else if poetry && key != "python" {
                out.push(Found::Package { eco: "pypi", name: key.to_ascii_lowercase().replace('_', "-") });
            }
        }
    }
    out
}

// .gitmodules and compose -----------------------------------------------------------------------

fn gitmodules(file: &str, text: &str) -> Vec<Found> {
    let mut out = Vec::new();
    let mut branch: Option<String> = None;
    let mut pending: Option<(usize, String, String)> = None;
    let flush = |pending: &mut Option<(usize, String, String)>, branch: &mut Option<String>, out: &mut Vec<Found>| {
        if let Some((n, raw, url)) = pending.take() {
            out.push(Found::Git { at: at(file, n, &raw), url, rev: branch.take(), copy_here: true });
        }
        *branch = None;
    };
    for (i, raw) in text.lines().enumerate() {
        let line = uncomment(raw).trim();
        if header(line).is_some() {
            flush(&mut pending, &mut branch, &mut out);
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "url" => pending = Some((i + 1, raw.to_string(), v.trim().to_string())),
                "branch" => branch = Some(v.trim().to_string()),
                _ => {}
            }
        }
    }
    flush(&mut pending, &mut branch, &mut out);
    out
}

fn compose(file: &str, text: &str) -> Vec<Found> {
    let mut out = Vec::new();
    // The indent of an open `build:` block
    let mut build: Option<usize> = None;
    let unquote = |v: &str| v.trim().trim_matches(['"', '\'']).to_string();
    let context = |n: usize, raw: &str, v: String, out: &mut Vec<Found>| {
        if v.is_empty() || v.contains("${") {
            return;
        }
        if v.contains("://") || v.starts_with("git@") {
            let (url, rev) = match v.split_once('#') {
                Some((u, r)) => (u.to_string(), Some(r.to_string())),
                None => (v.clone(), None),
            };
            out.push(Found::Git { at: at(file, n, raw), url, rev, copy_here: false });
        } else {
            out.push(Found::Path { at: at(file, n, raw), rel: v, note_inside: false });
        }
    };
    for (i, raw) in text.lines().enumerate() {
        let line = uncomment(raw);
        if line.trim().is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let t = line.trim().trim_start_matches("- ");
        if build.is_some_and(|b| indent <= b) {
            build = None;
        }
        let Some((k, v)) = t.split_once(':') else { continue };
        match (k.trim(), v.trim()) {
            ("build", "") => build = Some(indent),
            ("build", v) => context(i + 1, raw, unquote(v), &mut out),
            ("context", v) if build.is_some() => context(i + 1, raw, unquote(v), &mut out),
            ("image", v) => {
                let image = unquote(v);
                if !image.is_empty() && !image.contains("${") {
                    let name = image.split('@').next().unwrap_or(&image);
                    let name = name.rsplit_once(':').filter(|(_, tag)| !tag.contains('/')).map(|(n, _)| n).unwrap_or(name);
                    out.push(Found::Package { eco: "docker", name: name.to_string() });
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> Place {
        Place { root: Some(PathBuf::from("/home/me/dev/app")), home: Some(PathBuf::from("/home/me")) }
    }

    type Shown = (String, String, Value, Vec<(String, usize)>);

    fn links(d: &Deps) -> Vec<Shown> {
        d.links.iter().map(|l| (l.kind.clone(), l.name.clone(), l.place.clone(), l.declared_in.iter().map(|d| (d.file.clone(), d.line)).collect())).collect()
    }

    #[test]
    fn manifests_are_picked_by_name_outside_skipped_folders() {
        let files = [
            ("Cargo.toml", 10),
            ("apps/mac/Cargo.toml", 10),
            ("node_modules/x/package.json", 10),
            ("target/debug/Cargo.toml", 10),
            ("web/package.json", 10),
            ("requirements-dev.txt", 10),
            ("requirements/base.txt", 10),
            ("deploy/docker-compose.prod.yml", 10),
            ("compose.yaml", 10),
            ("sub/.gitmodules", 10),
            (".gitmodules", 10),
            ("huge/package.json", MAX_MANIFEST_BYTES + 1),
            ("README.md", 10),
        ];
        assert_eq!(
            pick(files.iter().map(|(p, s)| (*p, *s))),
            [".gitmodules", "Cargo.toml", "compose.yaml", "requirements-dev.txt", "deploy/docker-compose.prod.yml", "requirements/base.txt", "web/package.json", "apps/mac/Cargo.toml"]
        );
    }

    #[test]
    fn cargo_path_git_and_workspace_deps() {
        let text = r#"[package]
name = "app"

[workspace]
members = [
    "crates/core",
    "../shared-crate",
]

[dependencies]
serde = "1"
tokio = { version = "1", features = ["full"] }
engine-core = { path = "../engine-core" }
inner = { path = "crates/core" }
indicators = { git = "https://user:tok@github.com/you/indicators.git", tag = "v0.4" }
common = { workspace = true }

[dependencies.big]
git = "https://github.com/you/big"
branch = "dev"

[dependencies.plain]
version = "2"

[target.'cfg(unix)'.dev-dependencies]
nix = "0.27"
"#;
        let d = read(&[("Cargo.toml".into(), text.into())], &place());
        assert_eq!(d.registries.len(), 1);
        assert_eq!((d.registries[0].ecosystem.as_str(), d.registries[0].count), ("cargo", 4), "serde, tokio, plain, nix");
        assert_eq!(
            links(&d),
            [
                ("local_folder".into(), "shared-crate".into(), json!({"path": "~/dev/shared-crate", "exists": false}), vec![("Cargo.toml".into(), 7)]),
                ("local_folder".into(), "engine-core".into(), json!({"path": "~/dev/engine-core", "exists": false}), vec![("Cargo.toml".into(), 13)]),
                ("git_repo".into(), "indicators".into(), json!({"url": "github.com/you/indicators", "ref": "v0.4", "copy_here": false}), vec![("Cargo.toml".into(), 15)]),
                ("git_repo".into(), "big".into(), json!({"url": "github.com/you/big", "ref": "dev", "copy_here": false}), vec![("Cargo.toml".into(), 19)]),
            ]
        );
        assert_eq!(d.links[2].declared_in[0].text, r#"indicators = { git = "https://github.com/you/indicators.git", tag = "v0.4" }"#, "no password kept");
        assert_eq!(d.inside_links, [InsideLink { from: "Cargo.toml".into(), text: r#"inner = { path = "crates/core" }"#.into(), note: "inside this repo".into(), folder_id: None }]);
        for l in &d.links {
            assert_eq!((l.linked, l.can_add, l.why_not.as_deref()), (false, false, Some(WHY_NOT_YET)));
        }
    }

    #[test]
    fn package_json_file_link_workspace_and_git_deps() {
        let text = r#"{
  "name": "web",
  "workspaces": ["packages/*", "../../design-system"],
  "dependencies": {
    "react": "^18.2.0",
    "ui": "workspace:*",
    "engine": "file:../../engine",
    "linked": "link:../tools",
    "charts": "github:you/charts#v2"
  },
  "devDependencies": {
    "vite": "^5.0.0",
    "lint": "git+https://github.com/you/lint.git",
    "shorthand": "you/short"
  }
}"#;
        let d = read(&[("web/package.json".into(), text.into())], &Place::default());
        assert_eq!((d.registries[0].ecosystem.as_str(), d.registries[0].count), ("npm", 2));
        let got = links(&d);
        let want = [
            ("local_folder".to_string(), "design-system".to_string(), json!({"path": "../design-system", "exists": false}), vec![("web/package.json".to_string(), 3)]),
            ("local_folder".into(), "engine".into(), json!({"path": "../engine", "exists": false}), vec![("web/package.json".into(), 7)]),
            ("git_repo".into(), "charts".into(), json!({"url": "github.com/you/charts", "ref": "v2", "copy_here": false}), vec![("web/package.json".into(), 9)]),
            ("git_repo".into(), "lint".into(), json!({"url": "github.com/you/lint", "ref": null, "copy_here": false}), vec![("web/package.json".into(), 13)]),
            ("git_repo".into(), "short".into(), json!({"url": "github.com/you/short", "ref": null, "copy_here": false}), vec![("web/package.json".into(), 14)]),
        ];
        assert_eq!(got, want);
        // link:../tools from web/ stays in the repo, and so do the packages/* workspaces
        assert_eq!(d.inside_links.len(), 1);
        assert_eq!(d.inside_links[0].text, r#""linked": "link:../tools","#);
    }

    #[test]
    fn go_mod_replace_to_a_folder() {
        let text = "module example.com/app\n\ngo 1.22\n\nrequire (\n\tgithub.com/a/b v1.0.0\n\texample.com/core v0.1.0\n)\n\nrequire github.com/c/d v2.0.0\n\nreplace example.com/core => ../core\nreplace (\n\tgithub.com/a/b => github.com/fork/b v1.0.1\n\texample.com/x v1.0.0 => ./x\n)\n";
        let d = read(&[("go.mod".into(), text.into())], &place());
        assert_eq!((d.registries[0].ecosystem.as_str(), d.registries[0].count), ("go", 3));
        assert_eq!(links(&d), [("local_folder".into(), "core".into(), json!({"path": "~/dev/core", "exists": false}), vec![("go.mod".into(), 12)])]);
        assert_eq!(d.inside_links.len(), 1, "./x stays in the repo");
    }

    #[test]
    fn python_path_and_git_deps() {
        let py = r#"[project]
name = "bot"
dependencies = [
  "httpx>=0.27",
  "engine-core @ file:../engine-core",
  "indicators @ git+https://github.com/you/indicators.git@v0.4",
]

[tool.poetry.dependencies]
python = "^3.11"
pandas = "^2"
engine-core = { path = "../engine-core", develop = true }

[tool.uv.sources]
risk = { git = "https://github.com/you/risk", rev = "abc123" }

[tool.uv.workspace]
members = ["../plugins"]
"#;
        let req = "# deps\nrequests==2.31\n-e ../engine-core\n-e git+https://github.com/you/feeds.git@main#egg=feeds\n-r other.txt\n./local-pkg\n";
        let d = read(&[("pyproject.toml".into(), py.into()), ("requirements.txt".into(), req.into())], &place());
        assert_eq!((d.registries[0].ecosystem.as_str(), d.registries[0].count), ("pypi", 3), "httpx, pandas, requests");
        assert_eq!(d.registries[0].manifests, ["pyproject.toml", "requirements.txt"]);
        let got = links(&d);
        assert_eq!(got[0].1, "engine-core");
        assert_eq!(got[0].3, [("pyproject.toml".to_string(), 5), ("pyproject.toml".to_string(), 12), ("requirements.txt".to_string(), 3)], "one link, every line that declares it");
        assert_eq!(got[1].2, json!({"url": "github.com/you/indicators", "ref": "v0.4", "copy_here": false}));
        assert_eq!(got[1].3, [("pyproject.toml".to_string(), 6)]);
        assert_eq!(got[2].2, json!({"url": "github.com/you/risk", "ref": "abc123", "copy_here": false}));
        assert_eq!((got[3].1.as_str(), got[3].3[0].1), ("plugins", 18));
        assert_eq!(got[4].2, json!({"url": "github.com/you/feeds", "ref": "main", "copy_here": false}));
        assert_eq!(got.len(), 5);
        assert_eq!(d.inside_links.len(), 1, "./local-pkg");
    }

    #[test]
    fn gitmodules_and_compose_contexts_outside_the_repo() {
        let gm = "[submodule \"vendor/lib\"]\n\tpath = vendor/lib\n\turl = https://github.com/you/lib.git\n\tbranch = stable\n[submodule \"x\"]\n\tpath = x\n\turl = git@gitlab.com:team/x.git\n";
        let compose = "services:\n  api:\n    build:\n      context: ../../api-server\n      dockerfile: Dockerfile\n    image: \"ghcr.io/you/api:1.2\"\n  web:\n    build: .\n  db:\n    image: postgres:16\n  cache:\n    image: redis\n  worker:\n    build: ../worker\n";
        let d = read(&[(".gitmodules".into(), gm.into()), ("deploy/docker-compose.yml".into(), compose.into())], &place());
        assert_eq!((d.registries[0].ecosystem.as_str(), d.registries[0].count), ("docker", 3));
        assert_eq!(
            links(&d),
            [
                ("git_repo".into(), "lib".into(), json!({"url": "github.com/you/lib", "ref": "stable", "copy_here": true}), vec![(".gitmodules".into(), 3)]),
                ("git_repo".into(), "x".into(), json!({"url": "gitlab.com/team/x", "ref": null, "copy_here": true}), vec![(".gitmodules".into(), 7)]),
                ("local_folder".into(), "api-server".into(), json!({"path": "~/dev/api-server", "exists": false}), vec![("deploy/docker-compose.yml".into(), 4)]),
            ]
        );
        // `build: .` and `build: ../worker` from deploy/ stay in the repo: no link, no arrow
        assert!(d.inside_links.is_empty());
    }

    #[test]
    fn a_compose_context_above_the_repo_is_a_link_and_one_inside_is_not() {
        let compose = "services:\n  a:\n    build:\n      context: ../../sibling\n  b:\n    build:\n      context: ..\n";
        let d = read(&[("ops/compose.yml".into(), compose.into())], &place());
        assert_eq!(links(&d), [("local_folder".into(), "sibling".into(), json!({"path": "~/dev/sibling", "exists": false}), vec![("ops/compose.yml".into(), 4)])]);
    }

    #[test]
    fn a_linked_folder_that_exists_says_so_and_used_by_names_the_parts_holding_the_manifest() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("app");
        std::fs::create_dir_all(root.join("engine")).unwrap();
        std::fs::create_dir_all(tmp.path().join("engine-core")).unwrap();
        let p = Place { root: Some(root.clone()), home: None };
        let mut d = read(&[("engine/pyproject.toml".into(), "[tool.poetry.dependencies]\nengine-core = { path = \"../../engine-core\" }\n".into())], &p);
        assert_eq!(d.links[0].place["exists"], json!(true));
        assert_eq!(d.links[0].place["path"], json!(tmp.path().join("engine-core").to_string_lossy()));
        let part = |id: &str, paths: &[&str]| Part {
            id: id.into(),
            name: id.into(),
            does: String::new(),
            icon: String::new(),
            place: "inside".into(),
            folder_id: Some("main".into()),
            rank: 0,
            order: 0,
            paths: paths.iter().map(|s| s.to_string()).collect(),
            key_files: vec![],
            flags: vec![],
        };
        fill_used_by(&mut d, &[part("engine", &["engine/"]), part("web", &["web/"])]);
        assert_eq!(d.links[0].used_by, ["engine"]);
        fill_used_by(&mut d, &[part("web", &["web/"])]);
        assert!(d.links[0].used_by.is_empty());
    }

    #[test]
    fn urls_lose_their_passwords_and_schemes() {
        assert_eq!(clean_url("https://x-access-token:s3cret@github.com/you/a.git"), "github.com/you/a");
        assert_eq!(clean_url("git+ssh://git@github.com/you/b.git"), "github.com/you/b");
        assert_eq!(clean_url("git@github.com:you/c.git"), "github.com/you/c");
        assert_eq!(clean_url("https://gitlab.com/g/d?private_token=abc"), "gitlab.com/g/d");
        assert_eq!(clean_url("you/e"), "github.com/you/e");
        assert_eq!(line_text("lib = { git = \"https://u:p@host.io/x\" }"), "lib = { git = \"https://host.io/x\" }");
    }
    fn part_in(id: &str, folder: Option<&str>, paths: &[&str]) -> Part {
        Part {
            id: id.into(),
            name: id.into(),
            does: String::new(),
            icon: String::new(),
            place: "inside".into(),
            folder_id: folder.map(Into::into),
            rank: 0,
            order: 0,
            paths: paths.iter().map(|s| s.to_string()).collect(),
            key_files: vec![],
            flags: vec![],
        }
    }

    #[test]
    fn a_linked_folders_manifests_add_its_links_with_its_folder_id_and_only_its_parts_use_them() {
        let main = vec![(
            "Cargo.toml".to_string(),
            "[dependencies]\nserde = \"1\"\nengine-core = { path = \"../engine-core\" }\nindicators = { git = \"https://github.com/you/indicators.git\", tag = \"v0.4\" }\n".to_string(),
        )];
        let linked = vec![
            (
                "Cargo.toml".to_string(),
                "[dependencies]\nsqlx = \"0.7\"\nserde = \"1\"\npayments-sdk = { git = \"https://u:tok@github.com/you/payments-sdk\", tag = \"v1\" }\nindicators = { git = \"https://github.com/you/indicators.git\", tag = \"v0.4\" }\napp-types = { path = \"../app/crates/types\" }\nshared = { path = \"../shared\" }\ninner = { path = \"crates/inner\" }\n".to_string(),
            ),
            ("web/package.json".to_string(), "{\"dependencies\": {\"react\": \"^18\"}}".to_string()),
        ];
        let home = Some(PathBuf::from("/home/me"));
        let d = read_folders(&[
            Folder { folder_id: None, manifests: &main, place: place() },
            Folder { folder_id: Some("engine-core"), manifests: &linked, place: Place { root: Some(PathBuf::from("/home/me/dev/engine-core")), home } },
        ]);
        // One link per place, whichever folder declares it; each line keeps its folder
        type Line<'a> = (Option<&'a str>, &'a str, usize);
        let shown: Vec<(&str, Vec<Line>)> =
            d.links.iter().map(|l| (l.id.as_str(), l.declared_in.iter().map(|x| (x.folder_id.as_deref(), x.file.as_str(), x.line)).collect())).collect();
        assert_eq!(
            shown,
            [
                ("engine-core", vec![(None, "Cargo.toml", 3)]),
                ("indicators", vec![(None, "Cargo.toml", 4), (Some("engine-core"), "Cargo.toml", 5)]),
                ("payments-sdk", vec![(Some("engine-core"), "Cargo.toml", 4)]),
                ("shared", vec![(Some("engine-core"), "Cargo.toml", 7)]),
            ]
        );
        assert_eq!(d.links[2].place, json!({"url": "github.com/you/payments-sdk", "ref": "v1", "copy_here": false}));
        assert!(!d.links[2].declared_in[0].text.contains("tok@"), "no password kept");
        assert_eq!(d.links[3].place, json!({"path": "~/dev/shared", "exists": false}), "relative to the linked folder, home as ~");
        // Into the repo's own folder, and inside the linked folder: arrows, not links
        assert_eq!(
            d.inside_links.iter().map(|i| (i.folder_id.as_deref(), i.note.as_str())).collect::<Vec<_>>(),
            [(Some("engine-core"), INTO_MAIN), (Some("engine-core"), INSIDE_LINKED)]
        );
        // Packages: counted once across folders; the linked folder's manifests named apart
        let cargo = d.registries.iter().find(|r| r.ecosystem == "cargo").unwrap();
        assert_eq!((cargo.count, cargo.manifests.clone()), (2, vec!["Cargo.toml".to_string()]), "serde and sqlx");
        assert_eq!(cargo.in_linked, [LinkedManifest { folder_id: "engine-core".into(), file: "Cargo.toml".into() }]);
        let npm = d.registries.iter().find(|r| r.ecosystem == "npm").unwrap();
        assert!(npm.manifests.is_empty());
        assert_eq!(npm.in_linked[0].file, "web/package.json");

        // The JSON: folder_id only on a linked folder's lines; the repo's own read as before
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v["links"][0]["declared_in"][0], json!({"file": "Cargo.toml", "line": 3, "text": "engine-core = { path = \"../engine-core\" }"}));
        assert_eq!(v["links"][1]["declared_in"][1]["folder_id"], json!("engine-core"));
        let alone = serde_json::to_value(read(&main, &place())).unwrap();
        assert!(alone["registries"][0].get("in_linked").is_none() && alone["links"][0]["declared_in"][0].get("folder_id").is_none(), "{alone}");

        // used_by: only parts of the folder that declares it
        let mut d = d;
        fill_used_by(
            &mut d,
            &[
                part_in("app", Some("main"), &["Cargo.toml", "src/"]),
                part_in("core", Some("engine-core"), &["Cargo.toml", "src/"]),
                part_in("site", Some("engine-core"), &["web/"]),
                part_in("other", Some("design"), &["Cargo.toml"]),
                part_in("old", None, &["Cargo.toml"]),
            ],
        );
        let used: Vec<(&str, Vec<String>)> = d.links.iter().map(|l| (l.id.as_str(), l.used_by.clone())).collect();
        assert_eq!(
            used,
            [
                ("engine-core", vec!["app".to_string(), "old".to_string()]),
                ("indicators", vec!["app".to_string(), "core".to_string(), "old".to_string()]),
                ("payments-sdk", vec!["core".to_string()]),
                ("shared", vec!["core".to_string()]),
            ]
        );
    }

    #[test]
    fn caps_hold_across_many_linked_folders() {
        // Nine folders, each declaring 10 places of its own and one git repo they all share
        let sets: Vec<(String, Vec<(String, String)>)> = (0..9)
            .map(|f| {
                let text: String = (0..10).map(|i| format!("d{f}-{i} = {{ path = \"../p{f}-{i}\" }}\n")).collect();
                let text = format!("[dependencies]\nshared = {{ git = \"https://github.com/you/shared\" }}\n{text}");
                (format!("f{f}"), vec![("Cargo.toml".to_string(), text)])
            })
            .collect();
        let folders: Vec<Folder> = sets
            .iter()
            .enumerate()
            .map(|(i, (id, m))| Folder {
                folder_id: (i > 0).then_some(id.as_str()),
                manifests: m,
                place: Place { root: Some(PathBuf::from(format!("/home/me/dev/{id}"))), home: Some(PathBuf::from("/home/me")) },
            })
            .collect();
        let d = read_folders(&folders);
        assert_eq!(d.links.len(), MAX_LINKS);
        let shared = d.links.iter().find(|l| l.id == "shared").unwrap();
        assert_eq!(shared.declared_in.len(), 9, "one line per folder that declares it");
        let more: Vec<(String, Vec<(String, String)>)> = (0..12).map(|f| (format!("g{f}"), vec![("Cargo.toml".to_string(), "[dependencies]\nshared = { git = \"https://github.com/you/shared\" }\n".to_string())])).collect();
        let folders: Vec<Folder> = more.iter().map(|(id, m)| Folder { folder_id: Some(id), manifests: m, place: Place::default() }).collect();
        assert_eq!(read_folders(&folders).links[0].declared_in.len(), MAX_DECLARED);

        // The manifest budget: the repo's own go first, then each folder takes what's left
        let mut left = Left::new(1000);
        for _ in 0..MAX_MANIFESTS - 1 {
            left.took(1);
        }
        assert!(left.open());
        left.took(1);
        assert!(!left.open(), "{MAX_MANIFESTS} manifests in all");
        let mut left = Left::new(1000);
        left.took(1000);
        assert!(!left.open(), "and no more bytes than the cap");
    }
}
