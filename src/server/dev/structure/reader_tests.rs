//! Tests for the second reader (structure-check-more-languages): the languages, what is left out,
//! the package's pins, the script's counting, and pushes in every language through real node and
//! the pinned parsers, which every test shares from one cache folder. The helpers are
//! [`super::tests`]'s.

use super::reader::{self, Grammar};
use super::tests::{commit_all, diff, fake_archify, install_with_tries, lines, node_22, push, s, serve, sh, write, WAITS};
use super::*;
use std::sync::atomic::Ordering;

/// The pinned parsers, like [`super::tests::archify`]: fetched once into a cache folder every test
/// process shares; no network skips the test (fails in CI, after new tries).
async fn parsers() -> Option<PathBuf> {
    let cache = std::env::temp_dir().join("kwnt-test-tree-sitter");
    let waits: &[Duration] = if crate::test_skip::strict() { &WAITS } else { &[] };
    match install_with_tries(&cache, &reader::pinned(), waits, "tree-sitter", reader::unpack).await {
        Ok(d) => Some(d),
        Err((why, _)) if why == BAD_SHA => panic!("the pinned tree-sitter download didn't match TGZ_SHA256 or KEPT_SHA256"),
        Err((_, tries)) => {
            let what = format!("network access to registry.npmjs.org (the pinned tree-sitter download, tries: {tries})");
            crate::test_skip::skip_or_fail(&what, "run the tests with network access");
            None
        }
    }
}

/// A throwaway repo: `before` committed, then `after` on top. Gives the repo's reader, its folder
/// and both commits.
async fn two_commits(root: &Path, before: &[(&str, &str)], after: &[(&str, &str)]) -> (Repo, PathBuf, String, String) {
    let w = root.join("work");
    std::fs::create_dir_all(&w).unwrap();
    sh(&w, &["init", "-q"]);
    write(&w, "README.md", "fixture\n");
    for (p, t) in before {
        write(&w, p, t);
    }
    let a = commit_all(&w, "Before");
    for (p, t) in after {
        write(&w, p, t);
    }
    let b = commit_all(&w, "After");
    let repo = Repo::local(&w, &root.join("data")).await.unwrap();
    (repo, w, a, b)
}

/// A source nothing answers: a test that needs no Archify must never fetch it.
fn offline() -> Source {
    Source { fetch_timeout: Duration::from_secs(10), ..Source::at("http://127.0.0.1:1") }
}

/// The whole check on a push of `before` to `after`, with the parsers already in place.
async fn checked(before: &[(&str, &str)], after: &[(&str, &str)]) -> Option<Outcome> {
    node_22().await?;
    let tools = parsers().await?.parent().unwrap().to_path_buf();
    let tmp = tempfile::tempdir().unwrap();
    let (repo, w, a, b) = two_commits(tmp.path(), before, after).await;
    Some(match prepare(&repo, &a, &b, &push(&w, &a, &b)).await {
        Ok(work) => finish(work, &tools, &offline(), &reader::pinned()).await,
        Err(tile) => Outcome::not_run(tile),
    })
}

fn words(o: &Outcome) -> (&'static str, String) {
    row_words(&o.tile_json(), u64::from(o.tile.count)).expect("words")
}

/// The script's functions for one text: `(name, branches, nesting)` in the file's order, and the
/// ranges it couldn't read.
async fn counted(g: Grammar, before: Option<&str>, text: &str) -> Option<Value> {
    let (node, flag) = node_22().await?;
    let package = parsers().await?;
    let tmp = tempfile::tempdir().unwrap();
    let (job, out, script) = (tmp.path().join("job"), tmp.path().join("out"), tmp.path().join("measure.mjs"));
    for d in [&job, &out] {
        std::fs::create_dir(d).unwrap();
    }
    std::fs::write(&script, reader::MEASURE).unwrap();
    std::fs::write(job.join("0.after"), text).unwrap();
    if let Some(b) = before {
        std::fs::write(job.join("0.before"), b).unwrap();
    }
    std::fs::write(job.join("job.json"), json!([{"lang": g.key(), "before": before.is_some(), "after": true}]).to_string()).unwrap();
    let args = [package.as_os_str(), job.as_os_str(), out.as_os_str()];
    run(&node, flag, &script, None, &[&package, &job, &script], &out, &args, Duration::from_secs(60)).await.unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(out.join("measured.json")).unwrap()).unwrap();
    Some(v[0]["after"].clone())
}

fn numbers(after: &Value) -> Vec<(String, u64, u64)> {
    after["fns"].as_array().unwrap().iter().map(|f| (f[0].as_str().unwrap().to_string(), f[3].as_u64().unwrap(), f[4].as_u64().unwrap())).collect()
}

fn n(v: &[(&str, u64, u64)]) -> Vec<(String, u64, u64)> {
    v.iter().map(|(a, b, c)| (a.to_string(), *b, *c)).collect()
}

// ---------------------------------------------------------------------------------------------
// Which files

#[test]
fn the_new_languages_go_by_extension_and_each_has_its_parser() {
    for (p, g) in [("a.rs", Grammar::Rust), ("a.go", Grammar::Go), ("A.cs", Grammar::CSharp), ("a.c", Grammar::Cpp), ("a.H", Grammar::Cpp), ("a.cc", Grammar::Cpp), ("a.hpp", Grammar::Cpp), ("a.php", Grammar::Php), ("a.rb", Grammar::Ruby)] {
        assert_eq!(Grammar::of(p), Some(g), "{p}");
        assert_eq!(Lang::of(p), None, "{p} has one reader");
    }
    for p in ["a.ts", "a.py", "A.java", "a.kt", "a.swift", "Makefile", "rs"] {
        assert_eq!(Grammar::of(p), None, "{p}");
    }
    for g in Grammar::ALL {
        assert!(reader::KEPT.contains(&format!("package/wasm/tree-sitter-{}.wasm", g.key()).as_str()), "{g:?}");
        assert!(OTHER_LANGS.contains(g.name()), "{g:?}");
    }
    for l in [Lang::Ts, Lang::Py, Lang::Java] {
        assert!(OTHER_LANGS.contains(l.name()), "{l:?}");
    }
}

#[test]
fn tests_and_generated_files_of_the_new_languages_are_left_out() {
    for p in [
        "src/a/tests.rs", "src/a_test.rs", "src/a_tests.rs", "tests/a.rs", "src/x.pb.rs", "target/x.rs", "pkg/a_test.go", "pkg/api.pb.go", "pkg/api.pb.gw.go", "pkg/zz_generated.deepcopy.go",
        "pkg/testdata/a.go", "vendor/x/a.go", "Shop/OrderTests.cs", "Shop/OrderTest.cs", "Shop.Tests/Order.cs", "Shop/Form1.Designer.cs", "Shop/X.g.cs", "Shop/X.g.i.cs", "src/a_test.cc", "src/a_unittest.cc",
        "src/test_a.c", "src/moc_window.cpp", "src/a.pb.h", "third_party/z/a.c", "src/OrderTest.php", "app/order_spec.rb", "app/order_test.rb", "spec/order.rb", "db/schema.rb",
    ] {
        assert!(reader::left_out(Grammar::of(p).unwrap(), p), "{p}");
    }
    for p in ["src/a.rs", "src/latest.rs", "src/contest.rs", "pkg/attest.go", "Shop/Latest.cs", "Shop/Contest.cs", "src/testing.c", "src/Latest.php", "app/inspec.rb", "app/schema.rb", "src/bin/a.rs"] {
        assert!(!reader::left_out(Grammar::of(p).unwrap(), p), "{p}");
    }
}

#[test]
fn a_file_that_says_a_tool_wrote_it_is_generated() {
    for t in ["// Code generated by protoc-gen-go. DO NOT EDIT.\npackage a\n", "//---\n// <auto-generated>\n//  tool\n", "<?php\n/**\n * @generated by x\n */\n", "/* automatically generated by rust-bindgen 0.69 */\n"] {
        assert!(reader::generated(t.as_bytes()), "{t}");
    }
    let late = format!("{}// @generated\n", "fn a() {}\n".repeat(40));
    for t in ["package a\n", "let s = \"@generated\";\n", "// The code generated here is edited by hand\n", late.as_str(), ""] {
        assert!(!reader::generated(t.as_bytes()), "{t}");
    }
}

// ---------------------------------------------------------------------------------------------
// The package

/// The pinned bytes: the real download hashes to TGZ_SHA256 and unpacks to exactly the KEPT files,
/// KEPT_BYTES bytes and KEPT_SHA256.
#[tokio::test]
async fn the_pinned_tree_sitter_download_matches_its_pins() {
    let Some(dir) = parsers().await else { return };
    assert_eq!(subset_digest(&dir).as_deref(), Some(reader::KEPT_SHA256));
    let bytes: u64 = reader::KEPT.iter().map(|k| std::fs::metadata(dir.join(k)).unwrap().len()).sum();
    assert_eq!(bytes, reader::KEPT_BYTES);
    let count = |d: &Path| std::fs::read_dir(d).unwrap().count();
    assert_eq!((count(&dir), count(&dir.join("package")), count(&dir.join("package/wasm"))), (1, 2, 8), "nothing else is unpacked");
}

#[test]
fn the_parsers_pins_and_credit_are_in_the_readme_and_the_docs() {
    let readme = include_str!("../tree_sitter/README.md");
    for pin in [reader::PACKAGE, reader::TGZ_SHA256, reader::KEPT_SHA256, &reader::KEPT_BYTES.to_string(), "KWANT_DEV_TREE_SITTER_URL"] {
        assert!(readme.contains(pin), "README lacks {pin}");
    }
    let credit = "Rust, Go, C#, C/C++, PHP and Ruby are read with tree-sitter's parsers as Microsoft packages them (@vscode/tree-sitter-wasm, MIT); kwant is not affiliated with either.";
    assert!(readme.contains(credit));
    let docs = include_str!("../../../../docs/dev-mode.md");
    assert!(docs.contains(credit));
    for g in Grammar::ALL {
        assert!(docs.contains(g.name()), "{g:?}");
    }
    assert_eq!(reader::at("https://x.example").url, "https://x.example/@vscode/tree-sitter-wasm/-/tree-sitter-wasm-0.3.1.tgz");
    assert_eq!(reader::at("https://x.example").zip_sha256, reader::TGZ_SHA256);
}

/// A gzipped tar of `files`, plus a symlink entry when given.
fn tgz_of(files: &[(&str, &str)], symlink: Option<(&str, &str)>) -> Vec<u8> {
    let mut t = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    for (name, text) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(text.len() as u64);
        h.set_mode(0o644);
        t.append_data(&mut h, name, text.as_bytes()).unwrap();
    }
    if let Some((name, target)) = symlink {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        t.append_link(&mut h, name, target).unwrap();
    }
    t.into_inner().unwrap().finish().unwrap()
}

/// Every kept file, the parser's entry point being `js`.
fn fake_package(js: &str) -> Vec<(&'static str, String)> {
    reader::KEPT.iter().map(|k| (*k, if k.ends_with(".js") { js.to_string() } else { "x".to_string() })).collect()
}

fn pack(files: &[(&'static str, String)], more: &[(&str, &str)], symlink: Option<(&str, &str)>) -> Vec<u8> {
    let all: Vec<(&str, &str)> = files.iter().map(|(a, b)| (*a, b.as_str())).chain(more.iter().copied()).collect();
    tgz_of(&all, symlink)
}

#[test]
fn unpack_keeps_exactly_the_files_kwant_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let files = fake_package("js");
    reader::unpack(&pack(&files, &[("package/package.json", "{}"), ("package/wasm/tree-sitter-bash.wasm", "x")], None), &tmp.path().join("ok")).unwrap();
    assert_eq!(std::fs::read_to_string(tmp.path().join("ok/package/wasm/tree-sitter.js")).unwrap(), "js");
    assert!(!tmp.path().join("ok/package/package.json").exists() && !tmp.path().join("ok/package/wasm/tree-sitter-bash.wasm").exists());
    // One missing, a symlink in the place of one, or no archive at all
    assert!(reader::unpack(&pack(&files[1..], &[], None), &tmp.path().join("missing")).is_err());
    assert!(reader::unpack(&pack(&files[1..], &[], Some(("package/LICENSE", "/etc/passwd"))), &tmp.path().join("link")).is_err());
    assert!(reader::unpack(b"not an archive", &tmp.path().join("junk")).is_err());
}

#[tokio::test]
async fn the_parsers_download_fails_as_not_run_and_is_tried_once_per_push() {
    let tools = tempfile::tempdir().unwrap();
    let (base, hits) = serve(500, b"no".to_vec());
    let src = Source { fetch_timeout: Duration::from_secs(10), ..reader::at(&base) };
    for tries in 1..=2 {
        assert_eq!(reader::ensure(tools.path(), &src).await, Err(NO_FETCH.to_string()));
        assert_eq!(hits.load(Ordering::SeqCst), tries, "one attempt per push, never a loop");
    }
    // Not the pinned bytes: refused before it is unpacked
    let (base, _) = serve(200, pack(&fake_package("evil"), &[], None));
    let src = Source { fetch_timeout: Duration::from_secs(10), ..reader::at(&base) };
    assert_eq!(reader::ensure(tools.path(), &src).await, Err(BAD_SHA.to_string()));
    assert_eq!(std::fs::read_dir(tools.path()).unwrap().count(), 0, "nothing is unpacked");
    // A good one is fetched once, and again when it changed on disk
    let tgz = pack(&fake_package("js"), &[], None);
    let check = tempfile::tempdir().unwrap();
    reader::unpack(&tgz, check.path()).unwrap();
    let (base, hits) = serve(200, tgz.clone());
    let src = Source { zip_sha256: super::super::scan::gitleaks::sha256_hex(&tgz), subset_sha256: subset_digest(check.path()).unwrap(), fetch_timeout: Duration::from_secs(10), ..reader::at(&base) };
    let dir = reader::ensure(tools.path(), &src).await.unwrap();
    assert_eq!(reader::ensure(tools.path(), &src).await.unwrap(), dir);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    std::fs::write(dir.join("package/wasm/tree-sitter.js"), "evil").unwrap();
    assert_eq!(reader::ensure(tools.path(), &src).await.unwrap(), dir);
    assert_eq!((hits.load(Ordering::SeqCst), std::fs::read_to_string(dir.join("package/wasm/tree-sitter.js")).unwrap().as_str()), (2, "js"));
}

// ---------------------------------------------------------------------------------------------
// Counting, against numbers worked out by hand

#[tokio::test]
async fn rust_counts_by_hand() {
    let text = "#[tokio::test]\nasync fn t() { if a {} }\n#[cfg(not(test))]\nfn kept() { if a && b {} else if c {} else { match x { 1 => 1, _ if q => 2, _ => 3 } } }\n\
        #[cfg(all(test, unix))]\nfn t2() { if a {} }\n#[cfg(test)]\nmod checks { fn u() { if a {} } }\nmod tests { fn u() { if a {} } }\n\
        #[inline]\nfn k2(a: &&str) { let f = || 1; for x in y { while z { loop { } } } fn inner() { if a {} } }\n\
        impl fmt::Display for Foo<'_, Vec<u8>> { fn fmt(&self) { if let Some(a) = b && c {} let Some(z) = w else { return }; x?; } }\n\
        static F: Lazy<X> = Lazy::new(|| if a { 1 } else { 2 });\n";
    let Some(got) = counted(Grammar::Rust, None, text).await else { return };
    assert_eq!(numbers(&got), n(&[("kept", 6, 2), ("k2", 4, 3), ("k2.<locals>.inner", 2, 1), ("Foo.fmt", 3, 1), ("<anonymous>", 2, 1)]));
    assert_eq!(got["bad"], json!([]));
    // A whole file that is only there for tests
    let Some(got) = counted(Grammar::Rust, None, "#![cfg(test)]\nfn a() { if b {} }\n").await else { return };
    assert_eq!((numbers(&got), &got["lines"]), (vec![], &json!(2)));
}

#[tokio::test]
async fn go_counts_by_hand() {
    let text = "package a\nfunc (s *Server[T]) Go(x int) {\n\tswitch x {\n\tcase 1, 2:\n\tdefault:\n\t}\n\tswitch y := z.(type) {\n\tcase int:\n\t}\n\tselect {\n\tcase <-c:\n\tdefault:\n\t}\n\tif a && b {\n\t} else if c {\n\t\tfor {\n\t\t}\n\t}\n}\nvar h = func() { if a {} }\n";
    let Some(got) = counted(Grammar::Go, None, text).await else { return };
    assert_eq!(numbers(&got), n(&[("Server.Go", 8, 2), ("h", 2, 1)]));
}

#[tokio::test]
async fn c_sharp_counts_by_hand() {
    let text = "class C { int P { get { return a ?? b; } } int Q => a ? 1 : 2; C() {}\n void M() { if (a) {} else if (b && c) {}\n switch (x) { case 1: case 2: break; default: break; } var y = x switch { 1 => 2, _ => 3 }; z ??= 1;\n try {} catch (E e) { lock (a) {} } void L() {} F(() => { if (x) {} }); }\n abstract void Z(); }\n";
    let Some(got) = counted(Grammar::CSharp, None, text).await else { return };
    assert_eq!(numbers(&got), n(&[("C.P.get", 2, 0), ("C.Q", 2, 0), ("C.C", 1, 0), ("C.M", 10, 2), ("C.M.<locals>.L", 1, 0)]));
}

#[tokio::test]
async fn c_and_cpp_count_by_hand() {
    let text = "namespace n { class C { C() = default; void in() { if (a) {} } }; }\ntemplate<class T> int n::C<T>::m(T&& x) { if (a && b) {} else if (c or d) {} else { if (e) {} }\n switch (x) { case 1: case 2: break; default: break; } for (auto& y : z) {}\n\
        #if defined(A) && B\n while (1) {}\n#endif\n auto l = [&]{ return a ? 1 : 2; }; try {} catch (...) {} }\nstatic int *p(void) { return 0; }\nBEGIN_NS\nnamespace x { int inner() { if (a) {} } }\n";
    let Some(got) = counted(Grammar::Cpp, None, text).await else { return };
    assert_eq!(numbers(&got), n(&[("C.in", 2, 1), ("n.C.m", 12, 2), ("p", 1, 0), ("inner", 2, 1)]));
}

#[tokio::test]
async fn php_counts_by_hand() {
    let text = "<?php\nclass A { abstract function z(); public function m() { if ($a and $b) {} elseif ($c) {} else if ($d ?? 1) {} else {}\n switch ($x) { case 1: break; default: } $y = match($x) { 1,2 => 3, default => 4 }; $q ??= 1; $f = fn($x) => $x ?: 2; } }\nfunction f() { try {} catch (E $e) {} foreach ($a as $b) {} }\nRoute::get('/x', function () { if ($a && $b) {} });\n";
    let Some(got) = counted(Grammar::Php, None, text).await else { return };
    assert_eq!(numbers(&got), n(&[("A.m", 10, 1), ("f", 3, 1), ("<anonymous>", 3, 1)]));
}

#[tokio::test]
async fn ruby_counts_by_hand() {
    let text = "class A::B\n  def self.x?(a); return 1 if a and b; end\n  def y\n    if a && b\n    elsif c\n    else\n      z unless q\n    end\n    case x when 1, 2 then 1 else 3 end\n    a ? b : c\n    begin; rescue E; ensure; end\n    while a do end\n    a ||= 1\n  end\nend\n";
    let Some(got) = counted(Grammar::Ruby, None, text).await else { return };
    assert_eq!(numbers(&got), n(&[("A.B.x?", 3, 0), ("A.B.y", 10, 1)]));
}

/// A function with an error in it isn't measured, and one that was unreadable before isn't called worse.
#[tokio::test]
async fn what_the_parser_cant_read_is_never_guessed() {
    let ifs = "if (a) {} ".repeat(20);
    let broken = format!("#define X(a) if (a) {{\nint odd(void) {{ X(1) }} else if (y) {{ }} {ifs} }}\nint fine(void) {{ return a ? 1 : 2; }}\n");
    let Some(got) = counted(Grammar::Cpp, None, &broken).await else { return };
    assert!(!numbers(&got).iter().any(|f| f.0 == "odd" || f.0 == "if"), "{got}");
    assert!(!got["bad"].as_array().unwrap().is_empty(), "{got}");
    // `f` had an error before and is long now: nobody knows whether it got worse. `g` is new
    let before = "void f(void) { if (a { } }\n";
    let after = format!("void f(void) {{ {ifs} }}\nvoid g(void) {{ {ifs} }}\n");
    let got = counted(Grammar::Cpp, Some(before), &after).await.unwrap();
    let unsure: Vec<(&str, bool)> = got["fns"].as_array().unwrap().iter().map(|f| (f[0].as_str().unwrap(), f[5].as_bool().unwrap())).collect();
    assert_eq!(unsure, [("f", true), ("g", false)]);
}

/// Whether each function named `name` is one whose old version nobody knows, in the file's order.
async fn unsure(g: Grammar, before: &str, after: &str, name: &str) -> Option<Vec<bool>> {
    let got = counted(g, Some(before), after).await?;
    Some(got["fns"].as_array().unwrap().iter().filter(|f| f[0].as_str().unwrap().rsplit('.').next() == Some(name)).map(|f| f[5].as_bool().unwrap()).collect())
}

/// One overload read and the other not: which of them the new one is, nobody knows. A name the
/// unreadable part only calls says nothing about the function itself.
#[tokio::test]
async fn an_overload_that_couldnt_be_read_before_isnt_called_new() {
    let ifs = "  if (a) { b(); }\n".repeat(20);
    let sharp = |head: &str| format!("class C {{\n void M(int a) {{ b(); }}\n void M(string a) {{\n{head}{ifs} }}\n }}\n}}\n");
    let cut = "#if A\n if (a) {\n#else\n if (b) {\n#endif\n";
    let Some(got) = unsure(Grammar::CSharp, &sharp(cut), &sharp(" if (c) {\n"), "M").await else { return };
    assert_eq!(got, [true, true]);
    // The readable one went at the same time: still one `M`, and still not known
    let gone = sharp(" if (c) {\n").replace(" void M(int a) { b(); }\n", "");
    assert_eq!(unsure(Grammar::CSharp, &sharp(cut), &format!("{gone}class D {{ void M(int a) {{\n{cut} }} }} }}\n"), "M").await.unwrap(), [true]);
    // The readable one went and nothing is broken any more: the one that stays is the old unread one
    assert_eq!(unsure(Grammar::CSharp, &sharp(cut), &gone, "M").await.unwrap(), [true]);
    let cpp = |head: &str| format!("void m(int a) {{ b(); }}\nvoid m(char a) {{ {head}\n{ifs} }}\n");
    assert_eq!(unsure(Grammar::Cpp, &cpp("if (a {"), &cpp(""), "m").await.unwrap(), [true, true]);
    // Both were read: a third one is new, and so is a worse one that a broken function only calls
    let two = "void m(int a) { b(); }\nvoid m(char a) { b(); }\n";
    assert_eq!(unsure(Grammar::Cpp, two, &format!("{two}void m(long a) {{ {ifs} }}\n"), "m").await.unwrap(), [false; 3]);
    let calls = |body: &str| format!("void m(int a) {{ {body} }}\nvoid odd(void) {{ if (a {{ m(1); }} }}\n");
    assert_eq!(unsure(Grammar::Cpp, &calls("b();"), &calls(&ifs), "m").await.unwrap(), [false]);
}

/// Names with signs in them (`~S`, `operator=`, `save!`, `r#type`) beside code that couldn't be read:
/// they are looked up in the old text, and none of them may stop the script, touched or not.
#[tokio::test]
async fn names_with_signs_dont_stop_the_check() {
    let cpp = "S::~S() { f(); }\nstruct S { S& operator=(const S& o) { return *this; }\n int operator()(int a) { return a; }\n int operator[](int a) { return a; } };\n\
        bool operator==(A a, A b) { return a.x == b.x; }\nA operator-(A a) { return a; }\n";
    let cpp_odd = "int odd(int a) { if (a { b(); }\n";
    // Each language: functions that can be read, a broken one, and the names of the first ones
    let all: [(Grammar, &str, &str, &[&str]); 4] = [
        (Grammar::Cpp, cpp, cpp_odd, &["~S", "operator=", "operator()", "operator[]", "operator==", "operator-"]),
        (
            Grammar::CSharp,
            "class C {\n public static bool operator ==(C a, C b) { return true; }\n ~C() { F(); }\n}\n",
            "class D { void Odd() {\n#if A\n if (a) {\n#else\n if (b) {\n#endif\n } } }\n",
            &["operator==", "~C"],
        ),
        (
            Grammar::Ruby,
            "class A\n  def save!\n    a\n  end\n  def ok?\n    a\n  end\n  def ==(o)\n    b\n  end\n  def name=(v)\n    c\n  end\n  def [](i)\n    i\n  end\nend\n",
            "def odd(\n if\nend\n",
            &["save!", "ok?", "==", "name=", "[]"],
        ),
        (Grammar::Rust, "fn r#type() { a(); }\n", "fn odd() { let = ; }\n", &["r#type"]),
    ];
    for (g, fine, odd, names) in all {
        let text = format!("{fine}{odd}");
        // Untouched, and new beside the broken one: nothing here is in doubt
        for before in [text.as_str(), odd] {
            let Some(got) = counted(g, Some(before), &text).await else { return };
            assert!(!got["bad"].as_array().unwrap().is_empty(), "{got}");
            let seen: Vec<(&str, bool)> = got["fns"].as_array().unwrap().iter().map(|f| (f[0].as_str().unwrap().rsplit('.').next().unwrap(), f[5].as_bool().unwrap())).collect();
            assert_eq!(seen, names.iter().map(|n| (*n, false)).collect::<Vec<_>>(), "{g:?}");
        }
    }
    // Such a name is found in the old text too
    assert_eq!(unsure(Grammar::Cpp, "S::~S() { if (a { f(); }\n", "S::~S() { f(); }\n", "~S").await.unwrap(), [true]);
    assert_eq!(unsure(Grammar::Ruby, "def save!(\n if\nend\n", "def save!\n  a\nend\n", "save!").await.unwrap(), [true]);
    // On the card: a C++ file like that doesn't cost a Rust one its finding
    let (was, now) = (format!("{cpp}{cpp_odd}"), format!("{cpp}{cpp_odd}// x\n"));
    let o = checked(&[("db/s.cc", &was), ("src/shop.rs", &three(Grammar::Rust, 3, 1))], &[("db/s.cc", &now), ("src/shop.rs", &three(Grammar::Rust, 16, 2))]).await.unwrap();
    assert_eq!((o.tile.state, o.tile.count, o.tile.reason.as_deref()), (State::Hit, 1, None), "{o:?}");
    assert_eq!(o.found[0].names, ["calm"], "{o:?}");
}

/// An `#if` in a class line costs the class its name, so its old functions seem to be new ones.
#[tokio::test]
async fn a_class_line_that_couldnt_be_read_doesnt_make_old_functions_new() {
    let ifs = "   if (a) { b(); }\n".repeat(20);
    let class = |head: &str, mark: u32, more: &str| format!("namespace N {{\n public partial class Writer{head} {{\n  void Old(int a) {{\n{ifs}   int c = {mark};\n  }}\n{more} }}\n}}\n");
    let cut = "\n#if NET6\n : IAsyncDisposable\n#endif\n";
    let fresh = format!("  void Fresh(int a) {{\n{ifs}  }}\n");
    let (plain, broken) = (class("", 1, ""), class(cut, 2, &fresh));
    let Some(got) = unsure(Grammar::CSharp, &plain, &broken, "Old").await else { return };
    assert_eq!(got, [true]);
    // One that really is new still counts, and the other way round nothing old is new either
    assert_eq!(unsure(Grammar::CSharp, &plain, &broken, "Fresh").await.unwrap(), [false]);
    assert_eq!(unsure(Grammar::CSharp, &class(cut, 1, ""), &class("", 2, &fresh), "Old").await.unwrap(), [true]);
    // On the card: only the new one, and the row says that a part wasn't checked
    let o = checked(&[("A/Writer.cs", &plain)], &[("A/Writer.cs", &broken)]).await.unwrap();
    assert_eq!((o.tile.state, o.tile.count, o.covered.unread), (State::Hit, 1, 1), "{o:?}");
    assert!(o.found[0].names[0].ends_with("Fresh"), "{o:?}");
    assert_eq!(words(&o), ("hit", "1 new structure problem to look at. Some changed code in 1 file couldn't be checked".into()));
}

#[test]
fn the_scripts_answer_becomes_findings_or_a_file_that_couldnt_be_read() {
    let files = s(&["src/a.rs", "src/b.rs"]);
    let changed: Changed = [("src/a.rs".to_string(), lines(&[5, 50])), ("src/b.rs".to_string(), lines(&[900]))].into_iter().collect();
    let one = |lines: u64, bad: Value, fns: Value| json!({"lines": lines, "bad": bad, "fns": fns});
    let text = json!([
        {"before": one(1499, json!([]), json!([["f", 1, 9, 15, 0, false]])),
         "after": one(1500, json!([[60, 70]]), json!([["f", 1, 9, 25, 0, false], ["small", 40, 60, 14, 4, false], ["empty?", 45, 55, 3, 5, false], ["bad`name", 50, 50, 3, 6, false]]))},
        {"before": null, "after": one(9, json!([[1, 2]]), json!([["g", 890, 910, 99, 9, true]]))}
    ])
    .to_string();
    let (base, head, unread) = reader::parse(&text, &files, &changed).unwrap();
    assert_eq!((base.len(), base[0].grade, base[0].limits), (1, 1, (15, 5)));
    let got: Vec<_> = head.iter().map(|d| (d.rule, d.grade, d.function.as_deref(), d.limits)).collect();
    assert_eq!(got, [(Rule::Concentration, 2, None, (1500, 0)), (Rule::Complexity, 2, Some("f"), (25, 6)), (Rule::Complexity, 1, Some("empty?"), (15, 5)), (Rule::Complexity, 2, None, (25, 6))]);
    // a.rs's unread lines aren't the push's; b.rs's function on a changed line is
    assert_eq!(unread, 1);
    for bad in ["", "garbage", "{}", "[]", "[{}, {}]", "[{\"after\": null, \"before\": null}, 3]"] {
        assert_eq!(reader::parse(bad, &files, &changed), None, "{bad}");
    }
}

// ---------------------------------------------------------------------------------------------
// Pushes

/// One file of `g` with three functions: `calm` with `calm` branches, `rough` and `still` always
/// over the threshold, `rough` with a line the second version changes. 17 is over it, 4 isn't.
fn three(g: Grammar, calm: usize, mark: u32) -> String {
    let (open, close, one, func): (&str, &str, &str, fn(&str) -> String) = match g {
        Grammar::Rust => ("", "", "    if a > 1 { b(); }\n", |f| format!("fn {f}(a: u32) {{\n")),
        Grammar::Go => ("package a\n\n", "", "\tif a > 1 {\n\t\tb()\n\t}\n", |f| format!("func {f}(a int) {{\n")),
        Grammar::CSharp => ("class Shop {\n", "}\n", "    if (a > 1) { B(); }\n", |f| format!("  void {f}(int a) {{\n")),
        Grammar::Cpp => ("#include <stdio.h>\n", "", "    if (a > 1) { b(); }\n", |f| format!("static void {f}(int a) {{\n")),
        Grammar::Php => ("<?php\n", "", "    if ($a > 1) { b(); }\n", |f| format!("function {f}($a) {{\n")),
        Grammar::Ruby => ("class Shop\n", "end\n", "    if a > 1\n      b\n    end\n", |f| format!("  def {f}(a)\n")),
    };
    let end = if g == Grammar::Ruby { "  end\n\n" } else { "}\n\n" };
    let mark = match g {
        Grammar::Php => format!("    $c = {mark};\n"),
        Grammar::Ruby => format!("    c = {mark}\n"),
        Grammar::Go => format!("\tc = {mark}\n"),
        Grammar::Rust => format!("    let c = {mark};\n"),
        _ => format!("    int c = {mark};\n"),
    };
    let still = mark.replace(char::is_numeric, "7");
    format!("{open}{}{}{end}{}{mark}{}{end}{}{still}{}{end}{close}", func("calm"), one.repeat(calm), func("rough"), one.repeat(16), func("still"), one.repeat(16))
}

/// A function that got worse shows once; one that was already that bad shows nothing, touched or not.
async fn one_language(g: Grammar, file: &str) {
    let Some(o) = checked(&[(file, &three(g, 3, 1))], &[(file, &three(g, 16, 2))]).await else { return };
    assert_eq!((o.tile.state, o.tile.count, o.tile.reason.as_deref()), (State::Hit, 1, None), "{o:?}");
    let f = &o.found[0];
    assert!(f.names.len() == 1 && (f.names[0] == "calm" || f.names[0] == "Shop.calm"), "{f:?}");
    assert_eq!((f.finding.title.as_str(), f.finding.file.as_str(), f.finding.severity.as_str(), f.finding.source.as_str()), (RULES[4].1, file, "low", "structure"));
    assert!(f.finding.line.is_some_and(|l| (1..=3).contains(&l)), "{f:?}");
    let detail = format!("{} scores 17 for branches and 1 for nesting; the check flags 15 or more branches or nesting of 5 or more. {} (tree-sitter complexity/function)", f.names[0], RULES[4].2);
    assert_eq!(f.finding.detail, detail);
    assert_eq!(o.covered, Covered { functions: vec![g.name()], ..Covered::default() });
    assert_eq!(words(&o), ("hit", "1 new structure problem to look at".into()));
    // Already that bad before, and one of them on a changed line: nothing, and no word about loops being fine
    let o = checked(&[(file, &three(g, 16, 1))], &[(file, &three(g, 16, 2))]).await.unwrap();
    assert_eq!((o.tile.state, o.tile.count, o.tile.reason.as_deref()), (State::Pass, 0, None), "{o:?}");
    assert_eq!(words(&o), ("pass", format!("No new tangled functions or oversized files in {}. Cycles and hubs aren't checked there.", g.name())));
}

#[tokio::test]
async fn a_rust_function_that_got_worse_shows_once() {
    one_language(Grammar::Rust, "src/shop.rs").await;
}

#[tokio::test]
async fn a_go_function_that_got_worse_shows_once() {
    one_language(Grammar::Go, "shop/shop.go").await;
}

#[tokio::test]
async fn a_c_sharp_function_that_got_worse_shows_once() {
    one_language(Grammar::CSharp, "Shop/Shop.cs").await;
}

#[tokio::test]
async fn a_c_function_that_got_worse_shows_once() {
    one_language(Grammar::Cpp, "src/shop.c").await;
}

#[tokio::test]
async fn a_php_function_that_got_worse_shows_once() {
    one_language(Grammar::Php, "src/Shop.php").await;
}

#[tokio::test]
async fn a_ruby_function_that_got_worse_shows_once() {
    one_language(Grammar::Ruby, "app/shop.rb").await;
}

/// A file that grows past 1500 lines shows once; a renamed one that already was, and an old tangled
/// function in it, show nothing.
#[tokio::test]
async fn a_rust_file_that_grew_too_big_shows_once_and_a_rename_shows_nothing() {
    let long = |n: usize| format!("{}{}", three(Grammar::Rust, 16, 1), "// line\n".repeat(n - three(Grammar::Rust, 16, 1).lines().count()));
    let Some(o) = checked(&[("src/a.rs", &long(1499))], &[("src/a.rs", &long(1500))]).await else { return };
    assert_eq!((o.tile.state, o.tile.count), (State::Hit, 1), "{o:?}");
    assert_eq!((o.found[0].finding.title.as_str(), o.found[0].finding.line), (RULES[3].1, None));
    assert!(o.found[0].finding.detail.starts_with("1500 lines; the check flags files of 1500 lines or more. "), "{}", o.found[0].finding.detail);
    let tools = parsers().await.unwrap().parent().unwrap().to_path_buf();
    let tmp = tempfile::tempdir().unwrap();
    let (repo, w, a, _) = two_commits(tmp.path(), &[("src/a.rs", &long(1600))], &[("x.md", "x")]).await;
    sh(&w, &["mv", "src/a.rs", "src/b.rs"]);
    write(&w, "src/b.rs", &long(1600).replace("let c = 1;", "let c = 2;"));
    let b = commit_all(&w, "Move it");
    let files = push(&w, &a, &b);
    assert!(files.iter().any(|f| f.path == "src/b.rs" && f.previous_path.as_deref() == Some("src/a.rs")), "{files:?}");
    let o = finish(prepare(&repo, &a, &b, &files).await.unwrap_or_else(|t| panic!("{t:?}")), &tools, &offline(), &reader::pinned()).await;
    assert_eq!((o.tile.state, o.tile.count), (State::Pass, 0), "{o:?}");
}

/// Only tests, or only generated code: said as such. Beside a language that was read, not a word.
#[tokio::test]
async fn only_tests_or_generated_code_is_not_checked() {
    let gen = format!("// Code generated by x. DO NOT EDIT.\n{}", three(Grammar::Go, 16, 2));
    let Some(o) = checked(&[], &[("a/x.go", &gen), ("src/tests.rs", &three(Grammar::Rust, 16, 1))]).await else { return };
    assert_eq!((o.tile.state, o.tile.reason.as_deref()), (State::NotRun, Some(ONLY_TESTS)), "{o:?}");
    assert_eq!(row_words(&o.tile_json(), 0), None);
    let o = checked(&[], &[("a/x.go", &gen), ("src/a.rs", &three(Grammar::Rust, 3, 1))]).await.unwrap();
    assert_eq!(o.covered.functions, ["Rust"], "{o:?}");
    // `calm` is fine; `rough` and `still` are new here
    assert_eq!((o.tile.state, o.tile.count), (State::Hit, 2), "{o:?}");
}

/// A changed file over 1 MB isn't read, and the row says so: counted beside others of its language,
/// a language of its own with the reason when there are none.
#[tokio::test]
async fn a_file_too_big_to_read_is_said_never_dropped() {
    let line = "// 0123456789\n";
    let big = |n: usize| format!("{}{}", three(Grammar::Rust, n, 1), line.repeat(76_000));
    let (before, after) = (big(3), big(16));
    let small = ("src/shop.rs", "fn f() {}\n");
    let Some(o) = checked(&[("src/big.rs", &before)], &[("src/big.rs", &after), small]).await else { return };
    assert_eq!((o.tile.state, o.covered.unread), (State::Pass, 1), "{o:?}");
    assert_eq!(words(&o).1, "No new tangled functions or oversized files in Rust. Cycles and hubs aren't checked there. Some changed code in 1 file couldn't be checked.");
    // Too big only before counts too: there is nothing to compare with
    let o = checked(&[("src/big.rs", &before)], &[("src/big.rs", "fn g() {}\n"), small]).await.unwrap();
    assert_eq!((o.tile.state, o.covered.unread), (State::Pass, 1), "{o:?}");
    // The only Rust file, beside Go
    let o = checked(&[("src/big.rs", &before)], &[("src/big.rs", &after), ("a/a.go", "package a\n")]).await.unwrap();
    assert_eq!((o.tile.state, o.covered.unread, &o.covered.functions[..]), (State::NotRun, 0, &["Go"][..]), "{o:?}");
    assert_eq!(words(&o).1, format!("Rust not checked: {}. No new tangled functions or oversized files in Go. Optional, never blocks a push.", reader::ONLY_BIG));
    // Alone, and beside generated code: not "only tests or generated code"
    let gen = format!("// Code generated by x. DO NOT EDIT.\n{}", three(Grammar::Rust, 16, 2));
    for more in [vec![], vec![("src/gen.rs", gen.as_str())]] {
        let after: Vec<(&str, &str)> = [("src/big.rs", after.as_str())].into_iter().chain(more).collect();
        let o = checked(&[("src/big.rs", &before)], &after).await.unwrap();
        assert_eq!(o, Outcome::not_run(Tile::not_run(reader::ONLY_BIG)));
    }
}

/// A push in Rust and TypeScript: both are checked, on one row, whichever has more files.
#[tokio::test]
async fn a_push_in_rust_and_typescript_shows_both() {
    let Some((node, flag)) = node_22().await else { return };
    let Some(package) = parsers().await else { return };
    let Some(archify) = super::tests::archify().await else { return };
    let tmp = tempfile::tempdir().unwrap();
    let (a_ts, b_ts) = ("import { b } from './b';\nexport const a = (): number => b();\n", "import { a } from './a';\nexport function b(): number {\n  return 1;\n}\nexport const later = () => a();\n");
    let more = ["src/b.rs", "src/c.rs", "src/d.rs"].map(|p| (p, "fn one() {}\n"));
    let mut after = vec![("web/src/a.ts", a_ts), ("web/src/b.ts", b_ts)];
    let worse = three(Grammar::Rust, 16, 2);
    after.push(("src/shop.rs", &worse));
    after.extend(more);
    let before = three(Grammar::Rust, 3, 1);
    let (repo, w, a, b) = two_commits(tmp.path(), &[("web/package.json", "{}\n"), ("src/shop.rs", &before)], &after).await;
    let work = prepare(&repo, &a, &b, &push(&w, &a, &b)).await.unwrap_or_else(|t| panic!("{t:?}"));
    assert_eq!((work.archify.len(), work.reader.len()), (1, 1));
    // Both readers from their shared folders, put side by side as `finish` finds them
    let tools = tempfile::tempdir().unwrap();
    for from in [&package, &archify] {
        copy(from, &tools.path().join(from.file_name().unwrap()));
    }
    let o = finish(work, tools.path(), &Source::pinned(), &reader::pinned()).await;
    assert_eq!((o.tile.state, o.tile.count, o.tile.reason.as_deref()), (State::Hit, 2, None), "{o:?}");
    let got: Vec<(&str, &str, &str)> = o.found.iter().map(|f| (f.finding.id.as_str(), f.finding.title.as_str(), f.finding.file.as_str())).collect();
    assert_eq!(got, [("st1", RULES[0].1, "web/src/a.ts"), ("st2", RULES[4].1, "src/shop.rs")]);
    assert!(o.found[0].finding.detail.ends_with("(Archify coupling/import-cycle)") && o.found[1].finding.detail.ends_with("(tree-sitter complexity/function)"));
    assert_eq!(o.covered, Covered { loops: vec!["JS/TS"], functions: vec!["Rust"], ..Covered::default() });
    // Archify can't run here: Rust still counts, and the row says what is missing
    let work = prepare_with(&repo, &a, &b, &push(&w, &a, &b), std::slice::from_ref(&node)).await.unwrap_or_else(|t| panic!("{t:?}"));
    let only = tempfile::tempdir().unwrap();
    copy(&package, &only.path().join(package.file_name().unwrap()));
    let o = finish(work, only.path(), &offline(), &reader::pinned()).await;
    assert_eq!((o.tile.state, o.tile.count, o.tile.reason.as_deref()), (State::Hit, 1, Some(NO_FETCH)), "{flag} {o:?}");
    assert_eq!(words(&o), ("hit", format!("1 new structure problem to look at. JS/TS not checked: {NO_FETCH}")));
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let to = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Putting the parts together, and the row's words

fn part(langs: &[&'static str], loops: bool, result: Result<usize, &str>) -> Part {
    let one = || {
        let d = Diag { rule: Rule::Concentration, grade: 2, files: s(&["a.rs"]), modules: vec![], chain: 0, function: None, line: 0, end_line: 0, numbers: (1500, 0), limits: (1500, 0) };
        findings_by(&[d], &Changed::new(), "tree-sitter").remove(0)
    };
    Part { langs: langs.to_vec(), loops, result: result.map(|n| ((0..n).map(|_| one()).collect(), 0)).map_err(String::from) }
}

#[test]
fn the_row_says_what_was_checked_and_what_wasnt() {
    let slow = "the structure check took longer than 90 seconds";
    let optional = "Optional, never blocks a push.";
    let cases: Vec<(Vec<Part>, State, (&str, String))> = vec![
        (vec![part(&["JS/TS"], true, Ok(0))], State::Pass, ("pass", "No new cycles, hubs or tangled functions".into())),
        (vec![part(&["Rust", "Go"], false, Ok(0))], State::Pass, ("pass", "No new tangled functions or oversized files in Rust and Go. Cycles and hubs aren't checked there.".into())),
        (vec![part(&["Rust"], false, Ok(0)), part(&["JS/TS"], true, Ok(0))], State::Pass, ("pass", "No new cycles, hubs or tangled functions. In Rust, only functions and file size are checked.".into())),
        (vec![part(&["Rust"], false, Ok(0)), part(&["JS/TS"], true, Err(slow))], State::NotRun, ("error", format!("JS/TS not checked: {slow}. No new tangled functions or oversized files in Rust. {optional}"))),
        (vec![part(&["Rust"], false, Err(NO_FETCH)), part(&["JS/TS"], true, Ok(0))], State::NotRun, ("error", format!("Rust not checked: {NO_FETCH}. No new cycles, hubs or tangled functions in JS/TS. {optional}"))),
        (vec![part(&["Rust"], false, Ok(2)), part(&["JS/TS"], true, Err(slow)), part(&["Python"], true, Err(slow))], State::Hit, ("hit", format!("2 new structure problems to look at. JS/TS and Python not checked: {slow}"))),
        (vec![part(&["Rust"], false, Err(ONLY_TESTS)), part(&["JS/TS"], true, Ok(0))], State::Pass, ("pass", "No new cycles, hubs or tangled functions".into())),
    ];
    for (parts, state, want) in cases {
        let o = gather(parts);
        assert_eq!(o.tile.state, state, "{o:?}");
        assert_eq!(words(&o), want);
    }
    // A Rust-only push never reads as if loops had been looked for
    let o = gather(vec![part(&["Rust"], false, Ok(0))]);
    assert!(!words(&o).1.contains("No new cycles"));
    // Files the parser couldn't read are said, without failing the row
    let mut p = part(&["C/C++"], false, Ok(0));
    p.result = Ok((vec![], 2));
    assert_eq!(words(&gather(vec![p])), ("pass", "No new tangled functions or oversized files in C/C++. Cycles and hubs aren't checked there. Some changed code in 2 files couldn't be checked.".into()));
    // Two languages that couldn't be checked, for two reasons, stay in their order
    let o = gather(vec![part(&["Rust"], false, Err(NO_FETCH)), part(&["Go"], false, Ok(0)), part(&["Python"], true, Err(NO_TIME))]);
    assert_eq!(words(&o).1, format!("Rust not checked: {NO_FETCH}. Python not checked: the structure check ran out of time on the other languages. No new tangled functions or oversized files in Go. {optional}"));
    // Nothing ran: the reason alone, once, and no words here (the row says "Didn't run")
    let o = gather(vec![part(&["Rust"], false, Err(NO_FETCH)), part(&["JS/TS"], true, Err(NO_FETCH))]);
    assert_eq!((o.tile.clone(), row_words(&o.tile_json(), 0)), (Tile::not_run(NO_FETCH), None));
    let o = gather(vec![part(&["Rust"], false, Err(slow)), part(&["JS/TS"], true, Err(NO_FETCH))]);
    assert_eq!(o.tile.reason, Some(format!("{slow}; {NO_FETCH}")));
    // Cards from before: no languages on them, the words they always had
    assert_eq!(row_words(&json!({"state": "pass", "count": 0}), 0), Some(("pass", "No new cycles, hubs or tangled functions".into())));
    assert_eq!(row_words(&json!({"state": "hit", "count": 2}), 2), Some(("hit", "2 new structure problems to look at".into())));
    assert_eq!(row_words(&Value::Null, 0), None);
}

#[test]
fn findings_of_both_readers_are_one_list_with_loops_first_and_one_cap() {
    let cycle = Diag { rule: Rule::ImportCycle, grade: 3, files: s(&["a.ts", "b.ts"]), modules: vec![], chain: 2, function: None, line: 0, end_line: 0, numbers: (0, 0), limits: (0, 0) };
    let ts = Part { langs: vec!["JS/TS"], loops: true, result: Ok((findings_by(&[cycle], &Changed::new(), "Archify"), 0)) };
    let o = gather(vec![part(&["Rust"], false, Ok(30)), ts]);
    assert_eq!((o.tile.count, o.found.len()), (31, MAX_FINDINGS));
    assert_eq!((o.found[0].finding.id.as_str(), o.found[0].finding.title.as_str(), o.found[1].finding.id.as_str()), ("st1", RULES[0].1, "st2"));
}

// ---------------------------------------------------------------------------------------------
// The ways it can't run, and its sandbox

/// A job of one Rust file for a package whose parser is `js`.
fn job(node: PathBuf, flag: &'static str, timeout: Duration) -> reader::Prepared {
    let tmp = super::super::prepush::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("0.after"), "fn a() {}\n").unwrap();
    std::fs::write(tmp.path().join("job.json"), "[{\"lang\":\"rust\",\"before\":false,\"after\":true}]").unwrap();
    reader::Prepared { tmp, node, flag, files: s(&["src/a.rs"]), langs: [Grammar::Rust].into_iter().collect(), changed: [("src/a.rs".to_string(), None)].into_iter().collect(), big: 0, timeout }
}

fn package_with(root: &Path, js: &str) -> PathBuf {
    let dir = root.join("package-root");
    reader::unpack(&pack(&fake_package(js), &[], None), &dir).unwrap();
    dir
}

#[tokio::test]
async fn a_parser_that_hangs_fails_or_answers_garbage_is_not_run() {
    let Some((node, flag)) = node_22().await else { return };
    let answer = |text: &str| format!("require('fs').writeFileSync(process.argv[4] + '/measured.json', {text}); process.exit(0);");
    let cases = [
        ("for (;;) {}".to_string(), 2, "the structure check took longer than 2 seconds"),
        ("process.exit(3);".to_string(), 30, "the structure check stopped with an error"),
        ("process.exit(0);".to_string(), 30, "the structure check didn't answer"),
        (answer("'not json {'"), 30, "the structure check's answer couldn't be read"),
        (answer("'[]'"), 30, "the structure check's answer couldn't be read"),
        (answer("'x'.repeat(17 << 20)"), 30, "the structure check's answer was too big to read"),
    ];
    for (js, secs, why) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let got = reader::check(&job(node.clone(), flag, Duration::from_secs(secs)), &package_with(tmp.path(), &js)).await;
        assert_eq!(got, Err(why.to_string()), "{js}");
    }
}

/// The parsers run in the same sandbox as Archify: no programs, workers, add-ons or network, no
/// environment, and nothing readable or writable but the job.
#[tokio::test]
async fn the_parsers_run_in_the_same_sandbox() {
    let Some((node, flag)) = node_22().await else { return };
    let (base, hits) = serve(200, Vec::new());
    let port = base.rsplit(':').next().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let secret = tmp.path().join("secret.txt");
    std::fs::write(&secret, "s").unwrap();
    let js = format!(
        "const fs = require('fs'), cp = require('child_process'), net = require('net'), dns = require('dns');\n\
         const code = (f) => {{ try {{ f(); return 'ran'; }} catch (e) {{ return e.code || 'threw'; }} }};\n\
         const r = {{ env: Object.keys(process.env) }};\n\
         r.spawn = code(() => cp.spawn('/bin/sh', ['-c', 'true']));\n\
         r.exec = code(() => cp.execSync('true'));\n\
         r.worker = code(() => new (require('worker_threads').Worker)('1', {{ eval: true }}));\n\
         r.read = code(() => fs.readFileSync({secret}));\n\
         r.write = code(() => fs.writeFileSync(process.argv[3] + '/written', 'x'));\n\
         r.package = code(() => fs.writeFileSync(process.argv[2] + '/written', 'x'));\n\
         r.net = code(() => net.connect({port}, '127.0.0.1'));\n\
         r.dns = code(() => dns.lookup('localhost', () => {{}}));\n\
         const addon = code(() => process.dlopen({{ exports: {{}} }}, '/nonexistent.node'));\n\
         r.addon = addon === 'ERR_DLOPEN_DISABLED' ? 'ERR_ACCESS_DENIED' : addon;\n\
         fs.writeFileSync(process.argv[4] + '/r.json', JSON.stringify(r));\n\
         process.exit(0);\n",
        secret = json!(secret.to_str().unwrap())
    );
    let p = job(node, flag, Duration::from_secs(30));
    let _ = reader::check(&p, &package_with(tmp.path(), &js)).await;
    let r: Value = serde_json::from_str(&std::fs::read_to_string(p.tmp.path().join("out/r.json")).unwrap()).unwrap();
    assert_eq!(r["env"], json!([]), "{r}");
    for k in ["spawn", "exec", "worker", "read", "write", "package", "net", "dns", "addon"] {
        assert_eq!(r[k], "ERR_ACCESS_DENIED", "{k}: {r}");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 0, "nothing reached the server");
}

/// A Mac's temp folder is behind a link (`/var` to `/private/var`), and so may the data folder be.
#[cfg(unix)]
#[tokio::test]
async fn folders_behind_a_link_are_read_too() {
    let Some((node, flag)) = node_22().await else { return };
    let tmp = tempfile::tempdir().unwrap();
    let js = "const fs = require('fs'); fs.readFileSync(process.argv[2] + '/package/LICENSE'); fs.readFileSync(process.argv[3] + '/job.json');\n\
              fs.writeFileSync(process.argv[4] + '/measured.json', '[{\"before\":null,\"after\":{\"lines\":1,\"bad\":[],\"fns\":[]}}]'); process.exit(0);\n";
    let package = package_with(tmp.path(), js);
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&package, &link).unwrap();
    assert_eq!(reader::check(&job(node.clone(), flag, Duration::from_secs(30)), &link).await, Ok((vec![], 0)));
    // Archify's run too: the tree and its output folder given by the linked path
    let archify = fake_archify(tmp.path(), "import fs from 'node:fs';\nfs.readFileSync(process.argv[2] + '/a.ts');\nfs.writeFileSync(process.argv[process.argv.indexOf('--out') + 1] + '/findings.json', '{}');\n");
    let shim = tmp.path().join("no-spawn.mjs");
    std::fs::write(&shim, NO_SPAWN).unwrap();
    write(tmp.path(), "real/tree/a.ts", "x");
    let linked = tmp.path().join("linked");
    std::os::unix::fs::symlink(tmp.path().join("real"), &linked).unwrap();
    let got = run_tree(&node, flag, &archify, &shim, &linked.join("tree"), &linked.join("out"), Lang::Ts, Duration::from_secs(30)).await;
    assert_eq!(got, Ok("{}".to_string()));
}

/// Over the reader's own caps the reason has the count; no node, or a failed download, says so.
#[tokio::test]
async fn a_push_too_big_without_node_or_without_the_parsers_is_not_run() {
    let tmp = tempfile::tempdir().unwrap();
    let many: Vec<(String, &str)> = (0..=reader::MAX_FILES).map(|i| (format!("src/f{i}.rs"), "fn a() {}\n")).collect();
    let after: Vec<(&str, &str)> = many.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    let (repo, w, a, b) = two_commits(tmp.path(), &[], &after).await;
    let files: Vec<FileDiff> = many.iter().map(|(p, _)| diff(p, "added", None)).collect();
    let none = prepare_with(&repo, &a, &b, &files, &[]).await.err().unwrap();
    assert_eq!(none.reason.as_deref(), Some(super::super::design::NO_NODE));
    let Some((node, _)) = node_22().await else { return };
    let nodes = std::slice::from_ref(&node);
    let tools = tempfile::tempdir().unwrap();
    let off = Source { fetch_timeout: Duration::from_secs(10), ..reader::at("http://127.0.0.1:1") };
    let o = finish(prepare_with(&repo, &a, &b, &files, nodes).await.unwrap_or_else(|t| panic!("{t:?}")), tools.path(), &offline(), &off).await;
    assert_eq!(o.tile, Tile::not_run("the push changes 301 files, more than the 300 the structure check reads"));
    let o = finish(prepare_with(&repo, &a, &b, &files[..2], nodes).await.unwrap_or_else(|t| panic!("{t:?}")), tools.path(), &offline(), &off).await;
    assert_eq!(o, Outcome::not_run(Tile::not_run(NO_FETCH)));
    // 9 files of 1 MB each
    let big = "// 0123456789\n".repeat(74_000);
    for i in 0..9 {
        write(&w, &format!("src/f{i}.rs"), &format!("{big}// {i}\n"));
    }
    let c = commit_all(&w, "Big");
    let o = finish(prepare_with(&repo, &b, &c, &files[..9], nodes).await.unwrap_or_else(|t| panic!("{t:?}")), tools.path(), &offline(), &off).await;
    assert_eq!(o.tile, Tile::not_run("the push changes 9 MB of code, more than the 8 MB the structure check reads"));
}

/// Archify's languages share one budget: a language after it ran out is named, not waited for.
#[tokio::test]
async fn archifys_languages_share_one_time_budget() {
    let Some((node, flag)) = node_22().await else { return };
    let tmp = tempfile::tempdir().unwrap();
    let archify = fake_archify(tmp.path(), "setInterval(() => {}, 1000);\n");
    let p = super::tests::prepared(node, flag, Duration::from_secs(60));
    let now = tokio::time::Instant::now();
    assert_eq!(analyse(&p, &archify, now).await, Err(NO_TIME.to_string()));
    let started = std::time::Instant::now();
    let why = analyse(&p, &archify, tokio::time::Instant::now() + Duration::from_secs(4)).await.unwrap_err();
    assert!(why.starts_with("the structure check took longer than ") && started.elapsed() < Duration::from_secs(30), "{why}");
    assert_eq!(ARCHIFY_BUDGET, 2 * TIMEOUT, "one language keeps the time it always had");
}

/// A server that takes connections and never answers.
fn silent() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut open = Vec::new();
        for conn in listener.incoming() {
            open.push(conn);
        }
    });
    base
}

/// `dir` put into `tools` as the installed `name`, and the source that finds it there.
fn installed(tools: &Path, name: &str, dir: &Path, src: Source) -> Source {
    let digest = subset_digest(dir).unwrap();
    copy(dir, &tools.join(format!("{name}-{}", &digest[..12])));
    Source { subset_sha256: digest, ..src }
}

/// A push of one Rust and one TS file, everything written.
fn both(node: &Path, flag: &'static str) -> Work {
    let slow = Duration::from_secs(60);
    Work { archify: vec![(Lang::Ts, Ok(super::tests::prepared(node.into(), flag, slow)))], reader: vec![(vec!["Rust"], Ok(job(node.into(), flag, slow)))] }
}

/// Past the card's own limit the push is held, so a download that hangs may cost each push only
/// its own limit, however many pushes wait for it.
#[tokio::test]
async fn pushes_at_once_dont_wait_for_each_others_hung_downloads() {
    let Some((node, flag)) = node_22().await else { return };
    let limit = Duration::from_secs(4);
    let base = silent();
    let (archify, parsers) = (Source { fetch_timeout: limit, ..Source::at(&base) }, Source { fetch_timeout: limit, ..reader::at(&base) });
    let tools = tempfile::tempdir().unwrap();
    let push = || async {
        let started = std::time::Instant::now();
        (finish(both(&node, flag), tools.path(), &archify, &parsers).await, started.elapsed())
    };
    let (a, b, c) = tokio::join!(push(), push(), push());
    for (o, took) in [a, b, c] {
        assert_eq!(o, Outcome::not_run(Tile::not_run(NO_FETCH)));
        // One limit for each reader's download; in line behind each other the last took six
        assert!(took < limit * 4, "{took:?}");
    }
    // And a reader that is already there doesn't wait for the other one's download
    let fake = fake_archify(tools.path(), "import fs from 'node:fs';\nfs.writeFileSync(process.argv[process.argv.indexOf('--out') + 1] + '/findings.json', '{\"diagnostics\":[]}');\n");
    let there = installed(tools.path(), "archify", &fake, archify.clone());
    let hung = Source { fetch_timeout: Duration::from_secs(60), ..parsers.clone() };
    let waiting = reader::ensure(tools.path(), &hung);
    let ts = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        finish(Work { reader: vec![], ..both(&node, flag) }, tools.path(), &there, &hung).await
    };
    tokio::select! {
        o = ts => assert_eq!((o.tile.state, o.tile.reason.as_deref()), (State::Pass, None), "{o:?}"),
        got = waiting => panic!("the hung download ended first: {got:?}"),
    }
}

/// Downloads and runs share one limit: what didn't fit in it says so, whichever step it was.
#[tokio::test]
async fn the_whole_check_ends_within_its_budget() {
    let Some((node, flag)) = node_22().await else { return };
    let tools = tempfile::tempdir().unwrap();
    let base = silent();
    let (archify, parsers) = (Source::at(&base), reader::at(&base));
    let started = std::time::Instant::now();
    let o = finish_within(both(&node, flag), tools.path(), &archify, &parsers, Duration::from_secs(3)).await;
    assert_eq!(o, Outcome::not_run(Tile::not_run(NO_FETCH)));
    assert!(started.elapsed() < Duration::from_secs(30), "{:?}", started.elapsed());
    // Both readers there, and both hang
    let tmp = tempfile::tempdir().unwrap();
    let archify = installed(tools.path(), "archify", &fake_archify(tmp.path(), "setInterval(() => {}, 1000);\n"), archify);
    let parsers = installed(tools.path(), "tree-sitter", &package_with(tmp.path(), "for (;;) {}"), parsers);
    let started = std::time::Instant::now();
    let o = finish_within(both(&node, flag), tools.path(), &archify, &parsers, Duration::from_secs(5)).await;
    let why = o.tile.reason.unwrap();
    assert!(why.starts_with("the structure check took longer than ") && why.ends_with(&format!("; {NO_TIME}")), "{why}");
    assert!(started.elapsed() < Duration::from_secs(40), "{:?}", started.elapsed());
    // Nothing else to blame: the row doesn't speak of other languages
    let o = finish_within(Work { reader: vec![], ..both(&node, flag) }, tools.path(), &archify, &parsers, Duration::from_millis(900)).await;
    assert!(o.tile.reason.as_deref().is_some_and(|w| w.starts_with("the structure check took longer than ")), "{o:?}");
    assert_eq!(FINISH_BUDGET, FETCH_TIMEOUT + ARCHIFY_BUDGET, "what one download and Archify could always take");
}
