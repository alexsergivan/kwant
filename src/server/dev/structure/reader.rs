//! structure-check-more-languages: the structure check's second reader, for the languages Archify
//! can't read inside kwant's sandbox (its Rust, Go and C/C++ start `cargo`, `go` and `clang`).
//! It parses the push's changed files, before and after, with Microsoft's ready-made tree-sitter
//! parsers ([`PACKAGE`], MIT, WebAssembly) and kwant's own measuring script ([`MEASURE`]), which
//! counts like Archify. Brief:
//! `/home/maus/shared/ship-software-safely/autonomy/structure-check-more-languages/brief.md`.
//!
//! - **What it finds:** a function whose branching or nesting got worse on the lines the push
//!   changed, and a file that grew past [`BIG_FILE`] lines. It reads no imports, so it knows
//!   nothing about loops or hubs, and the row never says it does ([`super::row_words`]).
//! - **What it reads:** only the changed files of a [`Grammar`], both versions, up to
//!   [`MAX_FILES`] files and [`MAX_BYTES`]. Tests and generated files are left out ([`left_out`],
//!   [`generated`]); the script leaves out Rust's inline test modules.
//! - **What the parser can't read** isn't measured and never guessed: the row counts the files. So
//!   does a changed file over [`super::MAX_FILE`] ([`sized`]).
//! - **The parsers** are fetched on first use and checked like Archify ([`super::install`]): the
//!   package against [`TGZ_SHA256`], the [`KEPT`] files against [`KEPT_SHA256`] before every run.
//! - **How it runs:** [`super::run`], the same sandbox and preload as Archify. The script sees
//!   numbered files and a language for each, never a path of the repo.

use super::super::design::Changed;
use super::super::facts::FileDiff;
use super::super::git::Repo;
use super::{Diag, Entry, Rule, Source, BAD_SHA, FETCH_TIMEOUT, MAX_FILE, MAX_SUBSET, NO_SPAWN, ONLY_TESTS};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The npm package and version kwant runs.
pub const PACKAGE: &str = "@vscode/tree-sitter-wasm 0.3.1";
/// Its file on the registry.
const TGZ: &str = "@vscode/tree-sitter-wasm/-/tree-sitter-wasm-0.3.1.tgz";
const REGISTRY: &str = "https://registry.npmjs.org";
/// sha256 of [`TGZ`], as pinned in `tree_sitter/README.md`.
pub const TGZ_SHA256: &str = "985684b2cfbe5e8f90499a9f36e37519887c7d4e2697d0457d0f1e923ce5184c";
/// The files kwant unpacks: the parser, one grammar per [`Grammar`] and the license.
pub const KEPT: [&str; 9] = [
    "package/LICENSE",
    "package/wasm/tree-sitter.js",
    "package/wasm/tree-sitter.wasm",
    "package/wasm/tree-sitter-rust.wasm",
    "package/wasm/tree-sitter-go.wasm",
    "package/wasm/tree-sitter-c-sharp.wasm",
    "package/wasm/tree-sitter-cpp.wasm",
    "package/wasm/tree-sitter-php.wasm",
    "package/wasm/tree-sitter-ruby.wasm",
];
/// sha256 over the unpacked files ([`super::subset_digest`]), and their size.
pub const KEPT_SHA256: &str = "01627fc4b8409e648dc74d4941e0f2bb94012c7966334dbcd88656bddf0b5e12";
pub const KEPT_BYTES: u64 = 15_369_032;
/// kwant's measuring script, written next to the job for each run.
pub const MEASURE: &str = include_str!("../tree_sitter/measure.mjs");

/// Most changed files, and most bytes of both their versions together, in one push. All of
/// kwant's own Rust (602 files, 41.6 MB for both versions) took 55 seconds on its busy 4-core
/// server, and Ruby, the slowest to parse, about 8 seconds per MB there. The biggest of kwant's
/// last 400 Rust changes touched 30 files. This stays inside [`super::TIMEOUT`].
pub const MAX_FILES: usize = 300;
pub const MAX_BYTES: u64 = 8 << 20;
/// The biggest answer kwant reads (all of kwant's own Rust gives 1.2 MB).
const MAX_ANSWER: u64 = 16 << 20;
/// Archify's thresholds, `>=`: lines of a file, then (branches, nesting) for a note and a warning.
pub const BIG_FILE: u64 = 1500;
const NOTED: (u64, u64) = (15, 5);
const TANGLED: (u64, u64) = (25, 6);

/// A language this reader reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grammar {
    Rust,
    Go,
    CSharp,
    Cpp,
    Php,
    Ruby,
}

impl Grammar {
    pub const ALL: [Grammar; 6] = [Grammar::Rust, Grammar::Go, Grammar::CSharp, Grammar::Cpp, Grammar::Php, Grammar::Ruby];

    /// The name in the package's file (`tree-sitter-<key>.wasm`) and in the script's job.
    pub fn key(self) -> &'static str {
        match self {
            Grammar::Rust => "rust",
            Grammar::Go => "go",
            Grammar::CSharp => "c-sharp",
            Grammar::Cpp => "cpp",
            Grammar::Php => "php",
            Grammar::Ruby => "ruby",
        }
    }

    /// The name on the card.
    pub fn name(self) -> &'static str {
        match self {
            Grammar::Rust => "Rust",
            Grammar::Go => "Go",
            Grammar::CSharp => "C#",
            Grammar::Cpp => "C/C++",
            Grammar::Php => "PHP",
            Grammar::Ruby => "Ruby",
        }
    }

    fn exts(self) -> &'static [&'static str] {
        match self {
            Grammar::Rust => &["rs"],
            Grammar::Go => &["go"],
            Grammar::CSharp => &["cs"],
            Grammar::Cpp => &["c", "h", "cc", "cpp", "cxx", "hh", "hpp", "hxx"],
            Grammar::Php => &["php"],
            Grammar::Ruby => &["rb"],
        }
    }

    pub fn of(path: &str) -> Option<Grammar> {
        let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
        Grammar::ALL.into_iter().find(|g| g.exts().contains(&ext.as_str()))
    }
}

/// Whether a file of `g` is a test or generated, by its path (on top of [`super::skipped`]).
pub fn left_out(g: Grammar, path: &str) -> bool {
    if super::skipped(path) {
        return true;
    }
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    // `Tests/`, .NET's `Shop.Tests/`, Go's `testdata/`, and other people's code in C and C++
    let dir = |d: &str| {
        let d = d.to_ascii_lowercase();
        matches!(d.as_str(), "tests" | "test" | "testdata" | "third_party") || d.ends_with(".tests") || d.ends_with(".test")
    };
    if dirs.split('/').any(dir) {
        return true;
    }
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let low = stem.to_ascii_lowercase();
    let ends = |all: &[&str]| all.iter().any(|x| low.ends_with(x));
    // protoc's and other generators' double endings: `x.pb.go`, `x.g.cs`, `x.generated.rs`
    if ends(&[".pb", ".pb.gw", ".g", ".g.i", ".gen", ".generated", ".designer", "_generated"]) {
        return true;
    }
    match g {
        Grammar::Rust => matches!(low.as_str(), "tests" | "test") || ends(&["_test", "_tests"]),
        Grammar::Go => ends(&["_test"]) || low.starts_with("zz_generated"),
        // `OrderTests.cs`, not `Latest.cs`: the word starts with a capital
        Grammar::CSharp | Grammar::Php => stem.ends_with("Test") || stem.ends_with("Tests"),
        Grammar::Cpp => ends(&["_test", "_tests", "_unittest"]) || low.starts_with("test_") || low.starts_with("moc_"),
        Grammar::Ruby => ends(&["_spec", "_test"]) || low.starts_with("test_") || path.ends_with("db/schema.rb"),
    }
}

/// Whether a file says at its top that a tool wrote it (Go's `Code generated … DO NOT EDIT.`,
/// .NET's `<auto-generated>`, `@generated`, bindgen).
pub fn generated(text: &[u8]) -> bool {
    let top = String::from_utf8_lossy(&text[..text.len().min(2048)]).into_owned();
    top.lines().take(20).any(|l| {
        let l = l.trim_start();
        // Only in a comment: code may well talk about generated files
        (l.starts_with("//") || l.starts_with('#') || l.starts_with("/*") || l.starts_with('*'))
            && ((l.contains("Code generated") && l.contains("DO NOT EDIT")) || l.contains("<auto-generated") || l.contains("@generated") || l.contains("automatically generated by rust-bindgen"))
    })
}

/// The changed files this reader takes: `(files, whether there were any of its languages at all)`.
pub fn mine(files: &[FileDiff]) -> (Vec<(Grammar, &FileDiff)>, bool) {
    let all: Vec<(Grammar, &FileDiff)> = files.iter().filter(|f| f.status != "removed").filter_map(|f| Some((Grammar::of(&f.path)?, f))).collect();
    let any = !all.is_empty();
    (all.into_iter().filter(|(g, f)| !left_out(*g, &f.path) && super::safe_path(&f.path)).collect(), any)
}

/// The reason for a language whose changed files are all over [`super::MAX_FILE`].
pub const ONLY_BIG: &str = "the changed files are over 1 MB, more than the structure check reads";

/// A changed file and its two versions in the push's trees, the old one when there is one.
pub(super) struct Sized<'a> {
    lang: Grammar,
    file: &'a FileDiff,
    now: Entry,
    was: Option<Entry>,
}

impl Sized<'_> {
    pub(super) fn lang(&self) -> Grammar {
        self.lang
    }
}

/// `files` with their versions in the push's trees, and how many of each language are left out
/// because a version is over [`super::MAX_FILE`]: those are said on the row, never dropped. A
/// symlink or submodule has no entry and is neither.
pub(super) fn sized<'a>(files: &[(Grammar, &'a FileDiff)], base: &[Entry], head: &[Entry]) -> (Vec<Sized<'a>>, BTreeMap<Grammar, usize>) {
    let by_path = |tree: &[Entry]| -> BTreeMap<String, Entry> { tree.iter().map(|e| (e.path.clone(), e.clone())).collect() };
    let (base, head) = (by_path(base), by_path(head));
    let (mut kept, mut big) = (Vec::new(), BTreeMap::new());
    for (lang, file) in files {
        let Some(now) = head.get(&file.path).cloned() else { continue };
        let was = base.get(file.previous_path.as_ref().unwrap_or(&file.path)).cloned();
        if now.size > MAX_FILE || was.as_ref().is_some_and(|e| e.size > MAX_FILE) {
            *big.entry(*lang).or_default() += 1;
        } else {
            kept.push(Sized { lang: *lang, file, now, was });
        }
    }
    (kept, big)
}

/// The job written and node picked: what [`check`] runs, without the repo.
pub struct Prepared {
    pub(super) tmp: super::super::prepush::TempDir,
    pub(super) node: PathBuf,
    pub(super) flag: &'static str,
    /// The files in the job's order.
    pub(super) files: Vec<String>,
    pub(super) langs: BTreeSet<Grammar>,
    pub(super) changed: Changed,
    /// Changed files of `langs` that are over [`super::MAX_FILE`].
    pub(super) big: usize,
    pub(super) timeout: Duration,
}

/// Writes both versions of the push's files into a private folder as `<n>.before` and `<n>.after`,
/// with the script's `job.json`. `Err` is the reason; [`ONLY_TESTS`] when nothing is left to read.
pub(super) async fn prepare(repo: &Repo, kept: Vec<Sized<'_>>, big: &BTreeMap<Grammar, usize>, node: (PathBuf, &'static str), deadline: tokio::time::Instant) -> Result<Prepared, String> {
    let left = || deadline.saturating_duration_since(tokio::time::Instant::now()).max(Duration::from_secs(1));
    let unread = || "kwant couldn't read the code for the structure check".to_string();
    if kept.len() > MAX_FILES {
        return Err(format!("the push changes {} files, more than the {MAX_FILES} the structure check reads", kept.len()));
    }
    let bytes: u64 = kept.iter().map(|k| k.now.size + k.was.as_ref().map_or(0, |e| e.size)).sum();
    if bytes > MAX_BYTES {
        return Err(format!("the push changes {} MB of code, more than the {} MB the structure check reads", bytes.div_ceil(1 << 20), MAX_BYTES >> 20));
    }
    let tmp = super::super::prepush::TempDir::new().ok_or("kwant couldn't make a folder for the structure check")?;
    let (mut paths, mut job, mut langs, mut changed) = (Vec::new(), Vec::new(), BTreeSet::new(), Changed::new());
    for Sized { lang: g, file: f, now, was } in kept {
        let after = repo.blob(&now.blob, MAX_FILE as usize, left()).await.map_err(|_| unread())?;
        if generated(&after) {
            continue;
        }
        let n = paths.len();
        std::fs::write(tmp.path().join(format!("{n}.after")), after).map_err(|_| unread())?;
        if let Some(was) = &was {
            let before = repo.blob(&was.blob, MAX_FILE as usize, left()).await.map_err(|_| unread())?;
            std::fs::write(tmp.path().join(format!("{n}.before")), before).map_err(|_| unread())?;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(super::export_slow());
        }
        // Without a patch (a new file, or one too big to show) every line counts: a function that
        // stayed the same is in both versions with the same numbers anyway
        changed.insert(f.path.clone(), f.patch.as_deref().map(super::super::design::changed_lines));
        job.push(json!({"lang": g.key(), "before": was.is_some(), "after": true}));
        paths.push(f.path.clone());
        langs.insert(g);
    }
    if paths.is_empty() {
        return Err(ONLY_TESTS.into());
    }
    std::fs::write(tmp.path().join("job.json"), Value::Array(job).to_string()).map_err(|_| unread())?;
    let big = big.iter().filter(|(g, _)| langs.contains(g)).map(|(_, n)| n).sum();
    Ok(Prepared { tmp, node: node.0, flag: node.1, files: paths, langs, changed, big, timeout: super::TIMEOUT })
}

/// The pinned package, from `KWANT_DEV_TREE_SITTER_URL` when set (an http(s) npm mirror; the
/// pinned checksums still apply), else npm's registry.
pub fn pinned() -> Source {
    at(super::super::tree_sitter_base().unwrap_or(REGISTRY))
}

pub fn at(base: &str) -> Source {
    Source { url: format!("{base}/{TGZ}"), zip_sha256: TGZ_SHA256.into(), subset_sha256: KEPT_SHA256.into(), fetch_timeout: FETCH_TIMEOUT }
}

/// The installed parsers' folder, fetched first if needed: [`super::ensure`] for this package.
pub async fn ensure(tools_dir: &Path, src: &Source) -> Result<PathBuf, String> {
    super::install(tools_dir, src, "tree-sitter", unpack).await
}

/// Unpacks the [`KEPT`] files of the package `tgz` into `to` (made here). Exactly those names, and
/// regular files only.
pub fn unpack(tgz: &[u8], to: &Path) -> Result<(), String> {
    use std::io::Read;
    let bad = || "the structure checker couldn't be unpacked".to_string();
    std::fs::create_dir_all(to.join("package").join("wasm")).map_err(|_| bad())?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(tgz).take(MAX_SUBSET));
    for entry in archive.entries().map_err(|_| bad())? {
        let mut entry = entry.map_err(|_| bad())?;
        let name = entry.path().ok().and_then(|p| p.to_str().map(String::from));
        let Some(name) = KEPT.iter().find(|k| name.as_deref() == Some(**k)) else { continue };
        if entry.header().entry_type() != tar::EntryType::Regular {
            return Err(bad());
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|_| bad())?;
        std::fs::write(to.join(name), &bytes).map_err(|_| bad())?;
    }
    if KEPT.iter().all(|k| to.join(k).is_file()) {
        Ok(())
    } else {
        Err(BAD_SHA.into())
    }
}

/// What the push adds, and how many of its files couldn't be read where the push changed them: by
/// the parser, or because they are too big.
pub(super) async fn check(p: &Prepared, package: &Path) -> Result<(Vec<Diag>, usize), String> {
    let cant_write = || "kwant couldn't write the structure check's files".to_string();
    let (shim, script, out) = (p.tmp.path().join("no-spawn.mjs"), p.tmp.path().join("measure.mjs"), p.tmp.path().join("out"));
    std::fs::write(&shim, NO_SPAWN).map_err(|_| cant_write())?;
    std::fs::write(&script, MEASURE).map_err(|_| cant_write())?;
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir(&out).map_err(|_| cant_write())?;
    let (from, job, to) = (super::real(package), super::real(p.tmp.path()), super::real(&out));
    let args = [from.as_os_str(), job.as_os_str(), to.as_os_str()];
    super::run(&p.node, p.flag, &script, Some(&shim), &[package, p.tmp.path()], &out, &args, p.timeout).await?;
    let text = super::read_answer(&out.join("measured.json"), MAX_ANSWER)?;
    let (base, head, unread) = parse(&text, &p.files, &p.changed).ok_or("the structure check's answer couldn't be read")?;
    Ok((super::only_new(&base, &head, &p.changed, &BTreeMap::new()), unread + p.big))
}

/// A function's name on the card: like Archify's, plus Ruby's `empty?` and `save!`.
fn shown(name: &str) -> Option<String> {
    super::name_ok(name.strip_suffix(['?', '!']).unwrap_or(name)).then(|| name.to_string())
}

/// The script's `measured.json` for `files` (its shape is in `measure.mjs`): what is over a
/// threshold before and after, both under the file's new path, and how many files have a part the
/// push changed that the parser couldn't read. `None` when it isn't that.
pub(super) fn parse(json_text: &str, files: &[String], changed: &Changed) -> Option<(Vec<Diag>, Vec<Diag>, usize)> {
    let v: Value = serde_json::from_str(json_text.trim()).ok()?;
    let list = v.as_array().filter(|l| l.len() == files.len())?;
    let (mut base, mut head, mut unread) = (Vec::new(), Vec::new(), 0);
    for (file, both) in files.iter().zip(list) {
        let mut missed = false;
        for (side, out) in [("before", &mut base), ("after", &mut head)] {
            let one = both.get(side)?;
            if one.is_null() && side == "before" {
                continue;
            }
            let after = side == "after";
            for range in one["bad"].as_array()? {
                missed |= after && super::touched(changed, file, range[0].as_u64()?, range[1].as_u64()?);
            }
            let lines = one["lines"].as_u64()?;
            let blank = Diag { rule: Rule::Concentration, grade: 2, files: vec![file.clone()], modules: vec![], chain: 0, function: None, line: 0, end_line: 0, numbers: (lines, 0), limits: (BIG_FILE, 0) };
            if lines >= BIG_FILE {
                out.push(blank.clone());
            }
            for f in one["fns"].as_array()? {
                let (name, line, end_line) = (f[0].as_str()?, f[1].as_u64()?, f[2].as_u64()?);
                let numbers = (f[3].as_u64()?, f[4].as_u64()?);
                let over = |t: (u64, u64)| numbers.0 >= t.0 || numbers.1 >= t.1;
                let (grade, limits) = match (over(TANGLED), over(NOTED)) {
                    (true, _) => (2, TANGLED),
                    (_, true) => (1, NOTED),
                    _ => continue,
                };
                if f[5].as_bool()? {
                    // The old version couldn't be read, so nobody knows whether it was better
                    missed |= super::touched(changed, file, line, end_line);
                    continue;
                }
                out.push(Diag { rule: Rule::Complexity, grade, function: shown(name), line, end_line, numbers, limits, ..blank.clone() });
            }
        }
        unread += usize::from(missed);
    }
    Some((base, head, unread))
}
