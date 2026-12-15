use super::*;
use serde_json::json;

/// A small valid Framework, as files, for the refusal tests to break one rule at a time.
fn good() -> (Value, BTreeMap<String, Vec<u8>>) {
    let method = json!({
        "schema_version": 1,
        "id": "sample",
        "name": "Sample",
        "best_for": "Testing.",
        "roles": [
            { "role_id": "lead", "label": "Lead", "preset_hint": "lead" },
            { "role_id": "dev", "label": "Developer", "preset_hint": ["frontend", "backend"] },
            { "role_id": "qa", "label": "QA", "preset_hint": "qa" }
        ],
        "stages": [
            { "id": "plan", "label": "Plan", "role_id": "lead", "artifact_path": "docs/plan.md", "text_file": "stages/plan.md", "reads": ["templates/plan.md"], "gate": "person" },
            { "id": "build", "label": "Build", "role_id": "dev", "artifact_path": null, "text_file": "stages/build.md", "reads": [], "gate": "auto" },
            { "id": "review", "label": "Review", "role_id": "qa", "artifact_path": null, "text_file": "stages/review.md", "reads": [], "gate": "lead" }
        ],
        "tracks": { "all": ["plan", "build", "review"], "fewer": ["build"] },
        "detect": ["docs/"],
        "files_line": "Writes docs/plan.md.",
        "source": {
            "repo": "https://example.com/sample",
            "version": "v1.0.0",
            "commit": "0123456789abcdef",
            "license": "MIT",
            "attribution": "Sample Co",
            "trademark_note": "",
            "telemetry_off_env": { "DO_NOT_TRACK": "1", "SAMPLE_TELEMETRY": "0" }
        },
        "cost_line": null,
        "available": true
    });
    let mut files = BTreeMap::new();
    files.insert("stages/plan.md".into(), b"Write a short plan.".to_vec());
    files.insert("stages/build.md".into(), b"Build it.".to_vec());
    files.insert("stages/review.md".into(), b"Review it.".to_vec());
    files.insert("templates/plan.md".into(), b"# Plan".to_vec());
    (method, files)
}

fn check(method: &Value, files: &BTreeMap<String, Vec<u8>>) -> Result<Method, Vec<String>> {
    let mut files = files.clone();
    files.insert(METHOD_FILE.into(), serde_json::to_vec_pretty(method).unwrap());
    check_files(&files)
}

/// Breaks the good Framework with `edit` and asserts it is refused with a line containing `says`.
fn refused(edit: impl FnOnce(&mut Value, &mut BTreeMap<String, Vec<u8>>), says: &str) -> Vec<String> {
    let (mut m, mut f) = good();
    edit(&mut m, &mut f);
    let problems = check(&m, &f).expect_err("the Framework should be refused");
    assert!(problems.iter().any(|p| p.contains(says)), "expected a problem saying {says:?}, got {problems:?}");
    problems
}

#[test]
fn the_sample_passes() {
    let (m, f) = good();
    let method = check(&m, &f).unwrap();
    assert_eq!(method.stages[0].text, "Write a short plan.");
    assert_eq!(method.source_line(), "Compatible with Sample v1 · by Sample Co · MIT · kwant is not affiliated");
}

#[test]
fn the_source_line_shows_the_major_release() {
    // BMad's TRADEMARK.md words compatibility per major release ("Compatible with BMad Method v6")
    for (version, shows) in [("v7.1.0", "v7"), ("v7", "v7"), (" V12.0.3 ", "V12"), ("2.0", "2"), ("main", "main"), ("2024-05", "2024-05"), ("", "")] {
        assert_eq!(major_version(version), shows, "{version:?}");
    }
    let (mut m, f) = good();
    m["source"]["version"] = json!("v7.1.0");
    let method = check(&m, &f).unwrap();
    assert_eq!(method.source_line(), "Compatible with Sample v7 · by Sample Co · MIT · kwant is not affiliated");
}

// One test per refusal the brief names (df2 item 3).

#[test]
fn refuses_a_stage_worn_by_an_unknown_role() {
    refused(|m, _| m["stages"][1]["role_id"] = json!("architect"), "stage build: role \"architect\" isn't one of this Framework's roles");
}

#[test]
fn refuses_stage_text_over_6_kb() {
    refused(|_, f| drop(f.insert("stages/build.md".into(), vec![b'a'; MAX_STAGE_TEXT_BYTES + 1])), "a stage's text is at most 6 KB");
    // Exactly 6 KB is fine
    let (m, mut f) = good();
    f.insert("stages/build.md".into(), vec![b'a'; MAX_STAGE_TEXT_BYTES]);
    check(&m, &f).unwrap();
}

#[test]
fn refuses_a_track_naming_an_unknown_stage() {
    refused(|m, _| m["tracks"]["all"] = json!(["plan", "ship"]), "track all names \"ship\", which isn't a stage");
    refused(|m, _| m["tracks"]["fewer"] = json!(["deploy"]), "track fewer names \"deploy\", which isn't a stage");
}

#[test]
fn refuses_a_gate_that_isnt_one_of_the_three() {
    refused(|m, _| m["stages"][0]["gate"] = json!("manager"), "gate \"manager\" must be \"auto\", \"lead\" or \"person\"");
}

#[test]
fn refuses_a_source_without_license_or_attribution() {
    refused(|m, _| m["source"]["license"] = json!(""), "source has no license");
    refused(|m, _| m["source"]["attribution"] = json!("  "), "source has no attribution");
    // Leaving the field out is refused too (it is required)
    refused(|m, _| drop(m["source"].as_object_mut().unwrap().remove("license")), "missing field `license`");
}

#[test]
fn refuses_a_bmad_name_without_a_source() {
    refused(
        |m, _| {
            m["name"] = json!("BMad-style planning");
            m["source"] = Value::Null;
        },
        "starts with BMad, but source is null",
    );
    refused(
        |m, _| {
            m["name"] = json!("bmad method");
            m["source"] = Value::Null;
        },
        "starts with BMad",
    );
    // With a source saying where it comes from, the name is allowed
    let (mut m, f) = good();
    m["name"] = json!("BMad Method");
    let method = check(&m, &f).unwrap();
    assert_eq!(method.source_line(), "Compatible with BMad Method v1 · by Sample Co · MIT · kwant is not affiliated");
}

#[test]
fn refuses_a_telemetry_switch_that_isnt_off() {
    refused(|m, _| m["source"]["telemetry_off_env"]["DO_NOT_TRACK"] = json!("0"), "DO_NOT_TRACK is \"0\", which doesn't turn it off");
    refused(|m, _| m["source"]["telemetry_off_env"]["SAMPLE_TELEMETRY"] = json!("1"), "SAMPLE_TELEMETRY is \"1\", which doesn't turn it off");
    refused(|m, _| m["source"]["telemetry_off_env"]["SUPERPOWERS_DISABLE_TELEMETRY"] = json!("false"), "doesn't turn it off");
    refused(|m, _| m["source"]["telemetry_off_env"]["DISABLE_TELEMETRY"] = json!(1), "doesn't turn it off");
    refused(|m, _| m["source"]["telemetry_off_env"]["lower_case"] = json!("0"), "isn't an environment variable name");
    // Every switch the design names is accepted at its off value
    let (mut m, f) = good();
    m["source"]["telemetry_off_env"] = json!({ "DO_NOT_TRACK": "1", "OPENSPEC_TELEMETRY": "0", "SUPERPOWERS_DISABLE_TELEMETRY": "true", "DISABLE_TELEMETRY": "1" });
    check(&m, &f).unwrap();
}

// The rest of the format.

#[test]
fn refuses_other_broken_frameworks() {
    refused(|m, _| m["schema_version"] = json!(2), "this kwant reads schema_version 1");
    refused(|m, _| drop(m.as_object_mut().unwrap().remove("schema_version")), "schema_version is missing");
    refused(|m, _| m["extra"] = json!(true), "unknown field `extra`");
    refused(|m, _| m["id"] = json!("Not A Slug"), "must be a slug");
    refused(|m, _| m["roles"][2]["role_id"] = json!("dev"), "two roles have the id dev");
    refused(|m, _| m["roles"][2]["preset_hint"] = json!("wizard"), "preset_hint \"wizard\" is not \"lead\" or a known preset");
    refused(|m, _| m["stages"][2]["id"] = json!("build"), "two stages have the id build");
    refused(|m, _| m["stages"][0]["text_file"] = json!("stages/missing.md"), "isn't in the Framework folder");
    refused(|m, _| m["stages"][0]["text_file"] = json!("../secrets.md"), "must be a relative path");
    refused(|m, _| m["stages"][0]["artifact_path"] = json!("/etc/passwd"), "artifact_path \"/etc/passwd\" must be a relative path");
    refused(|m, _| m["stages"][0]["artifact_path"] = json!("docs/../../x"), "must be a relative path");
    refused(|m, _| m["stages"][0]["reads"] = json!(["templates/none.md"]), "reads \"templates/none.md\"");
    refused(|m, _| m["tracks"]["fewer"] = json!([]), "track fewer is empty");
    refused(|m, _| m["tracks"]["all"] = json!(["plan", "plan"]), "track all names plan twice");
    refused(
        |m, _| {
            m["tracks"]["all"] = json!(["plan", "review"]);
            m["tracks"]["fewer"] = json!(["build"]);
        },
        "track fewer names build, which track all doesn't",
    );
    refused(|m, _| m["source"]["commit"] = json!(""), "an available Framework is pinned");
    refused(|m, _| m["source"]["repo"] = json!("http://example.com"), "must be an https:// link");
    refused(|m, _| m["detect"] = json!(["/abs"]), "detect \"/abs\" must be a relative path");
    refused(|m, _| m["cost_line"] = json!(""), "cost_line is empty");
    refused(|m, _| m["best_for"] = json!(""), "best_for is empty");
    refused(|_, f| drop(f.insert("stages/build.md".into(), vec![0xff, 0xfe])), "stages/build.md is not UTF-8 text");
    refused(|_, f| drop(f.insert("stages/build.md".into(), b"key: sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_vec())), "looks like a key");
    refused(
        |m, _| {
            m["available"] = json!(true);
            m["stages"] = json!([]);
            m["tracks"] = json!({ "all": [], "fewer": null });
        },
        "an available Framework needs roles, stages and a track all",
    );
}

#[test]
fn a_framework_not_available_yet_is_name_only() {
    let (mut m, f) = good();
    m["available"] = json!(false);
    m["roles"] = json!([]);
    m["stages"] = json!([]);
    m["tracks"] = json!({ "all": [], "fewer": null });
    m["source"]["version"] = json!("");
    m["source"]["commit"] = json!("");
    let method = check(&m, &f).unwrap();
    assert!(!method.available);
    assert_eq!(method.source_line(), "Compatible with Sample · by Sample Co · MIT · kwant is not affiliated");
}

// The built-ins.

#[test]
fn builtins_pass_and_kwant_default_comes_first() {
    let all = builtin();
    let ids: Vec<&str> = all.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["kwant", "bmad", "openspec", "spec-kit", "superpowers"]);
    let kwant = get(DEFAULT_ID).unwrap();
    assert!(kwant.available);
    assert!(kwant.source.is_none());
    assert_eq!(kwant.source_line(), "Made by kwant");
    assert_eq!(kwant.tracks.all, ["plan", "build"]);
    assert_eq!(kwant.tracks.fewer, None);
    assert!(kwant.stages.iter().all(|s| s.artifact_path.is_none()));
    let roles: Vec<&str> = kwant.roles.iter().map(|r| r.role_id.as_str()).collect();
    assert_eq!(roles, ["lead", "dev", "qa"]);
    assert!(get("bmad").unwrap().available, "bmad comes right after kwant default and is available");
    assert!(get("openspec").unwrap().available, "openspec comes after bmad and is available");
    assert!(get("spec-kit").unwrap().available, "spec-kit is available");
    assert!(get("superpowers").unwrap().available, "superpowers is available");
    // The built-ins not available yet: none, now every built-in is available. A name-only
    // placeholder added later is checked by the loop.
    let later: Vec<&str> = all.iter().filter(|m| !m.available).map(|m| m.id.as_str()).collect();
    assert!(later.is_empty(), "{later:?}");
    for m in all.iter().filter(|m| !m.available) {
        let later = m.id.as_str();
        assert!(m.stages.is_empty() && m.roles.is_empty(), "{later} is name-only");
        assert!(m.source_line().ends_with("kwant is not affiliated"), "{later}");
        assert!(m.source.as_ref().unwrap().telemetry_off_env.contains_key("DO_NOT_TRACK"), "{later}");
    }
    // No outside name on kwant's own
    assert!(all.iter().filter(|m| m.source.is_none()).all(|m| !m.name.to_ascii_lowercase().contains("bmad")));
}

#[test]
fn kwant_default_copies_the_coding_pack_wording() {
    // The Plan stage is today's coding pack: a short plan in the chat, then build. If the coding
    // pack's wording changes, this test points at the stage text to change with it.
    let kwant = get(DEFAULT_ID).unwrap();
    let plan = &kwant.stages.iter().find(|s| s.id == "plan").unwrap().text;
    let build = &kwant.stages.iter().find(|s| s.id == "build").unwrap().text;
    assert!(!plan.trim().is_empty() && plan.len() <= MAX_STAGE_TEXT_BYTES);
    assert!(!build.trim().is_empty() && build.len() <= MAX_STAGE_TEXT_BYTES);
}

#[test]
fn the_kwant_card_has_the_design_copy() {
    let card = get(DEFAULT_ID).unwrap().card();
    let v = serde_json::to_value(&card).unwrap();
    assert_eq!(
        v,
        json!({
            "id": "kwant",
            "name": "kwant default",
            "available": true,
            "best_for": "Quick changes and small teams. A short plan, then build.",
            "steps": [
                { "id": "plan", "label": "Plan", "role_id": "lead", "asks_person": true },
                { "id": "build", "label": "Build", "role_id": "dev", "asks_person": false }
            ],
            "short_steps": null,
            "roles": [
                { "role_id": "lead", "label": "Lead" },
                { "role_id": "dev", "label": "Developer" },
                { "role_id": "qa", "label": "QA" }
            ],
            "files_line": "Writes no extra files. The plan stays in the chat.",
            "source_line": "Made by kwant",
            "cost_line": "the baseline"
        })
    );
}

#[test]
fn kwnt_pack_check_passes_on_the_shipped_frameworks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("packs/methods");
    for id in ["kwant", "bmad", "openspec", "spec-kit", "superpowers"] {
        let (lines, ok) = packs::check_report(&root.join(id));
        assert!(ok, "{id}: {lines:?}");
        assert!(lines[0].starts_with(&format!("ok: Framework {id} ")), "{lines:?}");
    }
    let (lines, _) = packs::check_report(&root.join("kwant"));
    assert_eq!(lines, ["ok: Framework kwant (kwant default): 3 roles, 2 stages, one path"]);
    let (lines, ok) = packs::check_report(&root.join("bmad"));
    assert!(ok, "{lines:?}");
    assert_eq!(lines, ["ok: Framework bmad (BMad Method): 7 roles, 8 stages, two paths"]);
    let (lines, ok) = packs::check_report(&root.join("openspec"));
    assert!(ok, "{lines:?}");
    assert_eq!(lines, ["ok: Framework openspec (OpenSpec): 3 roles, 5 stages, two paths"]);
    let (lines, ok) = packs::check_report(&root.join("spec-kit"));
    assert!(ok, "{lines:?}");
    assert_eq!(lines, ["ok: Framework spec-kit (Spec Kit): 4 roles, 9 stages, two paths"]);
    let (lines, ok) = packs::check_report(&root.join("superpowers"));
    assert!(ok, "{lines:?}");
    assert_eq!(lines, ["ok: Framework superpowers (Superpowers): 3 roles, 5 stages, one path"]);
}

// df5: the BMad Method adapter, pinned to v7.2.1 (bmad-repin-0721; v7.1.0 before).

#[test]
fn bmad_is_pinned_and_says_where_it_comes_from() {
    let bmad = get("bmad").unwrap();
    assert!(bmad.available);
    assert_eq!(bmad.name, "BMad Method");
    let source = bmad.source.as_ref().unwrap();
    assert_eq!(source.repo, "https://github.com/bmad-code-org/BMAD-METHOD");
    assert_eq!(source.version, "v7.2.1");
    assert_eq!(source.commit, "5b9138e610fb5f9d16e302b4be3f5f031f440864");
    assert_eq!((source.license.as_str(), source.attribution.as_str()), ("MIT", "BMad Code, LLC"));
    assert!(source.trademark_note.contains("not endorsed by or affiliated with"));
    assert_eq!(source.telemetry_off_env, BTreeMap::from([("DO_NOT_TRACK".to_string(), json!("1"))]));
    assert_eq!(bmad.source_line(), "Compatible with BMad Method v7 · by BMad Code, LLC · MIT · kwant is not affiliated");
    assert_eq!(bmad.detect, ["_bmad/"]);
    // Never "official", and BMad's own track names stay out of the card's copy
    let card = serde_json::to_string(&bmad.card()).unwrap().to_ascii_lowercase();
    for word in ["official", "fast lane", "full depth"] {
        assert!(!card.contains(word), "{word}: {card}");
    }
    // The LICENSE is BMad's MIT notice, verbatim
    let license = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("packs/methods/bmad/LICENSE")).unwrap();
    assert!(license.starts_with("MIT License\n\nCopyright (c) 2025 BMad Code, LLC\n"), "{license}");
    assert!(license.contains("TRADEMARK NOTICE:"));
}

#[test]
fn bmad_steps_follow_the_pinned_order_and_ask_the_person_where_bmad_does() {
    let bmad = get("bmad").unwrap();
    assert_eq!(bmad.tracks.all, ["brief", "prd", "ux", "architecture", "stories", "story-plan", "build", "review"]);
    assert_eq!(bmad.tracks.fewer.as_deref(), Some(&["story-plan".to_string(), "build".into(), "review".into()][..]));
    let gates: Vec<(&str, &str, &str)> = bmad.stages.iter().map(|s| (s.id.as_str(), s.role_id.as_str(), s.gate.as_str())).collect();
    assert_eq!(
        gates,
        [
            ("brief", "analyst", "person"),
            ("prd", "pm", "person"),
            ("ux", "ux", "person"),
            ("architecture", "architect", "person"),
            ("stories", "po", "person"),
            ("story-plan", "dev", "person"),
            ("build", "dev", "auto"),
            ("review", "reviewer", "person"),
        ]
    );
    let roles: Vec<(&str, &str)> = bmad.roles.iter().map(|r| (r.role_id.as_str(), r.label.as_str())).collect();
    assert_eq!(
        roles,
        [
            ("analyst", "Analyst (Mary)"),
            ("pm", "Product manager (John)"),
            ("ux", "UX designer (Sally)"),
            ("architect", "Architect (Winston)"),
            ("po", "Product owner (Sofia)"),
            ("dev", "Builder (Amelia)"),
            ("reviewer", "Code reviewer"),
        ]
    );
    for s in &bmad.stages {
        // No literal artifact path: BMad's paths carry a per-change slug the step engine can't fill yet
        assert!(s.artifact_path.is_none(), "{}", s.id);
        assert!(!s.text.trim().is_empty() && s.text.len() <= MAX_STAGE_TEXT_BYTES, "{}", s.id);
        // Each text names where it comes from, at the pinned commit, and ends the step with Done:
        assert!(s.text.trim_end().ends_with("at commit 5b9138e610fb5f9d16e302b4be3f5f031f440864."), "{}", s.id);
        assert!(s.text.contains("Adapted from BMad Method v7.2.1 (MIT, BMad Code, LLC)"), "{}", s.id);
        assert!(s.text.contains("End your reply with `Done:"), "{}", s.id);
    }
    // Every document step names where it writes in _bmad-output/
    for id in ["brief", "prd", "ux", "architecture", "stories", "story-plan"] {
        let text = &bmad.stages.iter().find(|s| s.id == id).unwrap().text;
        assert!(text.contains("`_bmad-output/"), "{id}");
    }
}

// #1878: the tickets the BMad steps write carry BMad's own frontmatter, so BMad's tickets.py reads the tree.
// scripts/bmad_tree_check.sh runs BMad's tickets.py on a real output; this guards the texts and the fixture offline.

/// The `key: value` lines of a file's leading `---` block, values unquoted.
fn frontmatter_of(text: &str) -> BTreeMap<String, String> {
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("---"), "no frontmatter: {text}");
    lines
        .take_while(|l| *l != "---")
        .filter_map(|l| l.split_once(": "))
        .map(|(k, v)| (k.to_string(), v.trim_matches('"').to_string()))
        .collect()
}

/// The ids in a `["REQ-01", "REQ-02"]` or `[1]` list.
fn id_list(value: &str) -> Vec<String> {
    value.trim_matches(['[', ']']).split(',').map(|s| s.trim().trim_matches('"').to_string()).filter(|s| !s.is_empty()).collect()
}

#[test]
fn bmad_ticket_steps_write_the_frontmatter_bmad_reads() {
    let bmad = get("bmad").unwrap();
    let text = |id: &str| bmad.stages.iter().find(|s| s.id == id).unwrap().text.as_str();
    // Without these BMad's `tickets.py status` refuses the tree ("type None is not one of program, initiative, epic")
    // and `trace` reports requirements uncovered and plans missing their ids. Since v7.2.1 requirements are EARS
    // `REQ-NN` lines that `spec_lint.py` checks, and `trace` also wants a story's INV ids and `context` in its plan.
    for (id, needles) in [
        ("prd", &["`- **REQ-01 — <handle>:** <EARS clause>`", "`IF <condition>, THEN the <system> shall <response>.`", "**INV-1 — <handle>:**", "One `shall` per line", "25 words at most"][..]),
        (
            "stories",
            &[
                "type: epic", "invariants: []", "sources: [", "refined: true", "`## Invariants`", "`## Requirements`",
                "Parked: <REQ id>", "id: 1", "type: story", "parent: epic-<slug>", "covers: [\"REQ-01\"", "context: [",
                "`description`", "`verify`", "`covers`", "`invariants`", "`risk`", "`## Verification`", "`Verify:`",
            ][..],
        ),
        ("story-plan", &["ticket: 1", "context: [", "every path in the story's `context`", "**Traces:** REQ-01, REQ-02, INV-1", "ID column", "`REQ-01: WHEN <trigger>, the system shall <result>`"][..]),
        ("architecture", &["REQ and INV ids"][..]),
        ("review", &["`## Code Review`", "unresolved trace id"][..]),
        ("build", &["the `_bmad-output/` files this change wrote", "`**Traces:**`"][..]),
    ] {
        for needle in needles {
            assert!(text(id).contains(needle), "{id} lost {needle:?}");
        }
    }
    // v7.1.0's FR ids are gone, and every step that writes into the epic folder keeps spec_lint's vague words out
    for s in &bmad.stages {
        assert!(!s.text.contains("FR-0") && !s.text.contains("FR id"), "{} still writes FR ids", s.id);
    }
    for id in ["prd", "ux", "architecture", "stories"] {
        assert!(text(id).contains("seamless") && text(id).contains("intuitive"), "{id} lost the vague-word ban");
    }
    assert!(!text("review").contains("Review triage log"));
}

#[test]
fn the_bmad_fixture_tree_follows_the_step_texts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bmad-ticket-tree/_bmad-output/epic-csv-export");
    let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));

    let epic = read("epic-csv-export.md");
    let fm = frontmatter_of(&epic);
    for key in ["type", "title", "invariants", "sources", "after", "refined", "risk"] {
        assert!(fm.contains_key(key), "epic lacks {key}");
    }
    assert_eq!(fm["type"], "epic");
    for source in id_list(&fm["sources"]) {
        assert!(root.join("../..").join(&source).is_file(), "epic source {source} is missing");
    }
    let section = |text: &str, heading: &str| -> Vec<String> {
        let body = text.split(&format!("\n## {heading}\n")).nth(1).unwrap_or_else(|| panic!("no ## {heading}"));
        body.split("\n## ").next().unwrap().lines().filter(|l| l.starts_with("- ")).map(str::to_string).collect()
    };
    let requirement_lines = section(&epic, "Requirements");
    let declared: Vec<&str> = requirement_lines.iter().filter_map(|l| l.strip_prefix("- **")?.split(' ').next()).collect();
    assert_eq!(declared, ["REQ-01", "REQ-02", "REQ-03"]);
    // Each line is one EARS clause, as v7.2.1's spec_lint.py wants it
    let invariant_lines = section(&epic, "Invariants");
    for line in requirement_lines.iter().chain(&invariant_lines) {
        assert_eq!(line.matches(" shall ").count(), 1, "{line}");
    }
    let invariants: Vec<&str> = invariant_lines.iter().filter_map(|l| l.strip_prefix("- **")?.split(' ').next()).collect();
    assert_eq!(invariants, ["INV-1"]);
    assert_eq!(id_list(&fm["invariants"]), invariants);
    // The requirements document holds the same lines the epic lifts verbatim
    let prd = read("prd-epic-csv-export/prd-epic-csv-export.md");
    assert_eq!(section(&prd, "Requirements"), requirement_lines);
    assert_eq!(section(&prd, "Invariants"), invariant_lines);
    let parked: Vec<&str> = epic.lines().filter_map(|l| l.strip_prefix("- Parked: ")?.split(' ').next()).collect();

    let entries: toml::Value = toml::from_str(&read("tickets/tickets.toml")).unwrap();
    let entries = entries["entry"].as_array().unwrap();
    let mut covered = HashSet::new();
    let mut stories = 0;
    for entry in entries {
        for key in ["id", "type", "title", "description", "verify", "covers", "invariants", "after", "risk"] {
            assert!(entry.get(key).is_some(), "entry lacks {key}: {entry}");
        }
        let id = entry["id"].as_integer().unwrap().to_string();
        let covers: Vec<String> = entry["covers"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
        covered.extend(covers.clone());
        // Exactly one story file per entry, with the entry's id, covers and after
        let mut matched = 0;
        for file in std::fs::read_dir(root.join("tickets")).unwrap() {
            let name = file.unwrap().file_name().into_string().unwrap();
            if !name.starts_with("story-") || name.ends_with("-plan.md") {
                continue;
            }
            let fm = frontmatter_of(&read(&format!("tickets/{name}")));
            if fm.get("id") != Some(&id) {
                continue;
            }
            matched += 1;
            let story = read(&format!("tickets/{name}"));
            assert_eq!(fm["type"], "story", "{name}");
            let entry_invariants: Vec<String> = entry["invariants"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
            assert_eq!(id_list(&fm["invariants"]), entry_invariants, "{name}");
            for path in id_list(&fm["context"]) {
                assert!(root.join("../..").join(&path).is_file(), "{name} context {path} is missing");
            }
            // The story's requirements are the epic's lines for its covers, verbatim
            let want: Vec<String> = requirement_lines.iter().filter(|l| covers.iter().any(|c| l.starts_with(&format!("- **{c} ")))).cloned().collect();
            assert_eq!(section(&story, "Requirements"), want, "{name}");
            for heading in ["Description", "Invariants & Boundaries", "Verification", "References"] {
                assert!(story.contains(&format!("\n## {heading}\n")), "{name} lacks ## {heading}");
            }
            assert!(story.contains("\nVerify: "), "{name}");
            assert_eq!(fm["parent"], "epic-csv-export", "{name}");
            assert_eq!(id_list(&fm["covers"]), covers, "{name}");
            let after: Vec<String> = entry["after"].as_array().unwrap().iter().map(|a| a.to_string()).collect();
            assert_eq!(id_list(&fm["after"]), after, "{name}");
            for key in ["title", "hitl", "risk", "refined"] {
                assert!(fm.contains_key(key), "{name} lacks {key}");
            }
        }
        assert_eq!(matched, 1, "entry {id}");
        stories += 1;
    }
    assert_eq!(stories, 2);
    for id in &declared {
        assert!(covered.contains(*id) || parked.contains(id), "{id} is neither covered nor parked");
    }

    let plan = read("tickets/story-download-orders-csv-plan.md");
    let fm = frontmatter_of(&plan);
    assert_eq!((fm["ticket"].as_str(), fm["status"].as_str()), ("1", "draft"));
    let plan_context = id_list(&fm["context"]);
    for path in &plan_context {
        assert!(root.join("../..").join(path).is_file(), "plan context {path} is missing");
    }
    // v7.2.1's trace: the plan carries the story's context paths, and its covers and invariants ids
    let story = frontmatter_of(&read("tickets/story-download-orders-csv.md"));
    for path in id_list(&story["context"]) {
        assert!(plan_context.contains(&path), "plan context lacks {path}");
    }
    let frozen = plan.split("<frozen-after-approval>").nth(1).unwrap().split("</frozen-after-approval>").next().unwrap();
    assert!(frozen.contains("**Traces:** REQ-01, INV-1\n"), "{frozen}");
    assert!(frozen.contains("| ID |") && frozen.contains("| INV-1 |"), "{frozen}");
    assert!(plan.contains("\n## Code Review\n"));
}

// df8a: the OpenSpec adapter, pinned to v2.2.0.

#[test]
fn openspec_is_pinned_and_says_where_it_comes_from() {
    let openspec = get("openspec").unwrap();
    assert!(openspec.available);
    assert_eq!(openspec.name, "OpenSpec");
    assert_eq!(openspec.best_for, "Existing code: one change at a time, proposed before it is built.");
    let source = openspec.source.as_ref().unwrap();
    assert_eq!(source.repo, "https://github.com/Fission-AI/OpenSpec");
    assert_eq!(source.version, "v2.2.0");
    assert_eq!(source.commit, "f1cd852f4edce22b8df9548a4df889172ca8ff25");
    assert_eq!((source.license.as_str(), source.attribution.as_str()), ("MIT", "Fission AI"));
    assert!(source.trademark_note.contains("not endorsed by or affiliated with"));
    assert_eq!(
        source.telemetry_off_env,
        BTreeMap::from([("DO_NOT_TRACK".to_string(), json!("1")), ("OPENSPEC_TELEMETRY".to_string(), json!("0"))])
    );
    assert_eq!(openspec.source_line(), "Compatible with OpenSpec v2 · by Fission AI · MIT · kwant is not affiliated");
    assert_eq!(openspec.detect, ["openspec/"]);
    assert_eq!(openspec.files_line, "Writes its files in openspec/ in your repo.");
    let card = serde_json::to_string(&openspec.card()).unwrap().to_ascii_lowercase();
    assert!(!card.contains("official"), "{card}");
    // The LICENSE is Fission AI's MIT notice, verbatim
    let license = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("packs/methods/openspec/LICENSE")).unwrap();
    assert!(license.starts_with("MIT License\n\nCopyright (c) 2025 FISSION AI INC\n"), "{license}");
}

#[test]
fn openspec_steps_follow_the_pinned_order_and_ask_the_person_where_openspec_does() {
    let openspec = get("openspec").unwrap();
    assert_eq!(openspec.tracks.all, ["explore", "propose", "apply", "verify", "archive"]);
    assert_eq!(openspec.tracks.fewer.as_deref(), Some(&["propose".to_string(), "apply".into(), "archive".into()][..]));
    let gates: Vec<(&str, &str, &str)> = openspec.stages.iter().map(|s| (s.id.as_str(), s.role_id.as_str(), s.gate.as_str())).collect();
    assert_eq!(
        gates,
        [
            ("explore", "lead", "person"),
            ("propose", "lead", "person"),
            ("apply", "dev", "auto"),
            ("verify", "qa", "person"),
            ("archive", "lead", "person"),
        ]
    );
    let roles: Vec<(&str, &str)> = openspec.roles.iter().map(|r| (r.role_id.as_str(), r.label.as_str())).collect();
    assert_eq!(roles, [("lead", "Lead"), ("dev", "Developer"), ("qa", "QA")]);
    for s in &openspec.stages {
        // No literal artifact path: the change folder carries a per-change name the step engine can't fill yet
        assert!(s.artifact_path.is_none(), "{}", s.id);
        assert!(!s.text.trim().is_empty() && s.text.len() <= MAX_STAGE_TEXT_BYTES, "{}", s.id);
        assert!(s.text.trim_end().ends_with("at commit f1cd852f4edce22b8df9548a4df889172ca8ff25."), "{}", s.id);
        assert!(s.text.contains("Adapted from OpenSpec v2.2.0 (MIT, Fission AI)"), "{}", s.id);
        assert!(s.text.contains("End your reply with `Done:"), "{}", s.id);
        // Vendored text only: never the OpenSpec command or npx
        assert!(s.text.contains("Don't run the `openspec` command or `npx`"), "{}", s.id);
        // One change name, picked once and reused
        assert!(s.text.contains("change name"), "{}", s.id);
    }
    let text = |id: &str| openspec.stages.iter().find(|s| s.id == id).unwrap().text.clone();
    assert!(text("propose").contains("`openspec/changes/<name>/`"));
    assert!(text("propose").contains("ask me to apply it"));
    assert!(text("archive").contains("RENAMED") && text("archive").contains("`openspec/specs/<capability>/spec.md`"));
    assert!(text("archive").contains("`openspec/changes/archive/YYYY-MM-DD-<name>/`"));
}

// df8b: the Spec Kit adapter, pinned to v1.4.7.

const SPEC_KIT_COMMIT: &str = "d368e78c2a790f0312b09ec599edde34404a1b1d";

#[test]
fn spec_kit_is_pinned_and_says_where_it_comes_from() {
    let sk = get("spec-kit").unwrap();
    assert!(sk.available);
    assert_eq!(sk.name, "Spec Kit");
    assert_eq!(sk.best_for, "New features where the spec is the contract.");
    let source = sk.source.as_ref().unwrap();
    assert_eq!(source.repo, "https://github.com/github/spec-kit");
    assert_eq!(source.version, "v1.4.7");
    assert_eq!(source.commit, SPEC_KIT_COMMIT);
    assert_eq!((source.license.as_str(), source.attribution.as_str()), ("MIT", "GitHub"));
    assert!(source.trademark_note.contains("not endorsed by or affiliated with GitHub"));
    assert_eq!(source.telemetry_off_env, BTreeMap::from([("DO_NOT_TRACK".to_string(), json!("1"))]));
    assert_eq!(sk.source_line(), "Compatible with Spec Kit v1 · by GitHub · MIT · kwant is not affiliated");
    assert_eq!(sk.detect, [".specify/"]);
    assert_eq!(sk.files_line, "Writes its files in specs/ and .specify/ in your repo.");
    // Never "official"
    let card = serde_json::to_string(&sk.card()).unwrap().to_ascii_lowercase();
    assert!(!card.contains("official"), "{card}");
    // The LICENSE is Spec Kit's MIT notice, verbatim
    let license = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("packs/methods/spec-kit/LICENSE")).unwrap();
    assert!(license.starts_with("MIT License\n\nCopyright GitHub, Inc.\n"), "{license}");
}

#[test]
fn spec_kit_steps_follow_the_pinned_paths_and_ask_the_person_where_spec_kit_does() {
    let sk = get("spec-kit").unwrap();
    // docs/quickstart.md: the Full path, and the Shorter path for smaller features
    assert_eq!(sk.tracks.all, ["constitution", "specify", "clarify", "plan", "checklist", "tasks", "analyze", "implement", "converge"]);
    assert_eq!(
        sk.tracks.fewer.as_deref(),
        Some(&["specify".to_string(), "plan".into(), "tasks".into(), "implement".into(), "converge".into()][..])
    );
    let gates: Vec<(&str, &str, &str)> = sk.stages.iter().map(|s| (s.id.as_str(), s.role_id.as_str(), s.gate.as_str())).collect();
    assert_eq!(
        gates,
        [
            ("constitution", "lead", "person"),
            ("specify", "spec", "person"),
            ("clarify", "spec", "person"),
            ("plan", "lead", "person"),
            ("checklist", "reviewer", "person"),
            ("tasks", "lead", "auto"),
            ("analyze", "reviewer", "person"),
            ("implement", "dev", "auto"),
            ("converge", "reviewer", "auto"),
        ]
    );
    let roles: Vec<(&str, &str)> = sk.roles.iter().map(|r| (r.role_id.as_str(), r.label.as_str())).collect();
    assert_eq!(roles, [("lead", "Lead"), ("spec", "Spec writer"), ("dev", "Builder"), ("reviewer", "Reviewer")]);
    let credit = format!("at commit {SPEC_KIT_COMMIT}.");
    for s in &sk.stages {
        // No literal artifact path: the feature folder carries its number and name
        assert!(s.artifact_path.is_none(), "{}", s.id);
        assert!(!s.text.trim().is_empty() && s.text.len() <= MAX_STAGE_TEXT_BYTES, "{}", s.id);
        assert!(s.text.trim_end().ends_with(&credit), "{}", s.id);
        assert!(s.text.contains("Adapted from Spec Kit v1.4.7 (MIT, GitHub): templates/commands/"), "{}", s.id);
        assert!(s.text.contains("End your reply with `Done:"), "{}", s.id);
        // Vendored text only: no Spec Kit CLI, installer or script at run time
        for word in ["specify init", "uvx", "pip install", ".specify/scripts", "create-new-feature.sh`"] {
            assert!(!s.text.contains(word), "{}: {word}", s.id);
        }
    }
    // Every step after Specify finds the feature the way the pinned scripts do
    for s in sk.stages.iter().filter(|s| !["constitution", "specify"].contains(&s.id.as_str())) {
        assert!(s.text.contains("Read `.specify/feature.json`: its `feature_directory` is the feature's folder."), "{}", s.id);
    }
}

#[test]
fn spec_kit_specify_numbers_the_folder_and_writes_feature_json_like_the_pinned_scripts() {
    let sk = get("spec-kit").unwrap();
    let text = &sk.stages.iter().find(|s| s.id == "specify").unwrap().text;
    // scripts/bash/create-new-feature.sh: the next free three-digit number under specs/
    assert!(text.contains("add one and write it with at least three digits: `001` when there are none"), "{text}");
    assert!(text.contains("`feature_numbering`") && text.contains("`YYYYMMDD-HHMMSS`"), "the timestamp option");
    assert!(text.contains("`specs/<prefix>-<name>/`, for example `specs/003-user-auth/`"));
    // scripts/bash/common.sh _persist_feature_json
    assert!(text.contains(r#"`.specify/feature.json` with exactly `{"feature_directory": "specs/<prefix>-<name>"}`"#), "{text}");
    assert!(text.contains("Don't make or switch a git branch"), "branches come only from the opt-in git extension");
    let constitution = &sk.stages.iter().find(|s| s.id == "constitution").unwrap().text;
    assert!(constitution.contains("`.specify/memory/constitution.md`"));
}

// The Superpowers adapter, pinned to v7.0.2.

const SUPERPOWERS_COMMIT: &str = "22f0b463e7a5e579904dd6211a520321035526f7";

#[test]
fn superpowers_is_pinned_and_says_where_it_comes_from() {
    let sp = get("superpowers").unwrap();
    assert!(sp.available);
    assert_eq!(sp.name, "Superpowers");
    assert_eq!(sp.best_for, "Disciplined build loops: tests first, a review between tasks.");
    let source = sp.source.as_ref().unwrap();
    assert_eq!(source.repo, "https://github.com/obra/superpowers");
    assert_eq!(source.version, "v7.0.2");
    assert_eq!(source.commit, SUPERPOWERS_COMMIT);
    assert_eq!((source.license.as_str(), source.attribution.as_str()), ("MIT", "Jesse Vincent"));
    assert!(source.trademark_note.contains("not endorsed by or affiliated with Jesse Vincent or Prime Radiant"));
    // README "Telemetry": the visual companion's logo; these switches turn it off
    assert_eq!(
        source.telemetry_off_env,
        BTreeMap::from([
            ("DISABLE_TELEMETRY".to_string(), json!("1")),
            ("DO_NOT_TRACK".to_string(), json!("1")),
            ("SUPERPOWERS_DISABLE_TELEMETRY".to_string(), json!("true")),
        ])
    );
    assert_eq!(sp.source_line(), "Compatible with Superpowers v7 · by Jesse Vincent · MIT · kwant is not affiliated");
    // brainstorming and writing-plans commit their files here; .superpowers/ is ignored scratch
    assert_eq!(sp.detect, ["docs/superpowers/"]);
    assert_eq!(sp.files_line, "Writes its designs and plans in docs/superpowers/ in your repo.");
    // Never "official"
    let card = serde_json::to_string(&sp.card()).unwrap().to_ascii_lowercase();
    assert!(!card.contains("official"), "{card}");
    // The LICENSE is Superpowers' MIT notice, verbatim
    let license = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("packs/methods/superpowers/LICENSE")).unwrap();
    assert!(license.starts_with("MIT License\n\nCopyright (c) 2025 Jesse Vincent\n"), "{license}");
}

#[test]
fn superpowers_steps_follow_the_pinned_chain_and_ask_the_person_where_superpowers_does() {
    let sp = get("superpowers").unwrap();
    // README "The Basic Workflow"; worktrees, TDD and verification are rules inside the steps
    assert_eq!(sp.tracks.all, ["brainstorm", "plan", "build", "review", "finish"]);
    assert_eq!(sp.tracks.fewer, None);
    let gates: Vec<(&str, &str, &str)> = sp.stages.iter().map(|s| (s.id.as_str(), s.role_id.as_str(), s.gate.as_str())).collect();
    assert_eq!(
        gates,
        [
            ("brainstorm", "lead", "person"),
            ("plan", "lead", "person"),
            ("build", "dev", "auto"),
            ("review", "reviewer", "auto"),
            ("finish", "dev", "person"),
        ]
    );
    let roles: Vec<(&str, &str)> = sp.roles.iter().map(|r| (r.role_id.as_str(), r.label.as_str())).collect();
    assert_eq!(roles, [("lead", "Lead"), ("dev", "Builder"), ("reviewer", "Reviewer")]);
    let credit = format!("at commit {SUPERPOWERS_COMMIT}.");
    for s in &sp.stages {
        // No literal artifact path: designs and plans carry a date and a name
        assert!(s.artifact_path.is_none(), "{}", s.id);
        assert!(!s.text.trim().is_empty() && s.text.len() <= MAX_STAGE_TEXT_BYTES, "{}", s.id);
        assert!(s.text.trim_end().ends_with(&credit), "{}", s.id);
        assert!(s.text.contains("Adapted from Superpowers v7.0.2 (MIT, Jesse Vincent): skills/"), "{}", s.id);
        assert!(s.text.contains("End your reply with `Done:"), "{}", s.id);
        // Vendored text only: no scripts, companion server, npx or plugin install at run time
        assert!(s.text.contains("Don't run Superpowers' scripts, its visual companion server or `npx`"), "{}", s.id);
        // Harness-only parts are plain steps: the text above the credit line names no subagent or Skill tool
        let body = s.text.trim_end().rsplit_once("\n\n").unwrap().0;
        for word in ["npm install", "/plugin install", "start-server.sh", "subagent", "Skill tool"] {
            assert!(!body.contains(word), "{}: {word}", s.id);
        }
    }
    let text = |id: &str| sp.stages.iter().find(|s| s.id == id).unwrap().text.clone();
    assert!(text("brainstorm").contains("`docs/superpowers/specs/YYYY-MM-DD-<topic>-design.md`"));
    assert!(text("brainstorm").contains("Nothing gets built until they approve it"));
    assert!(text("plan").contains("`docs/superpowers/plans/YYYY-MM-DD-<feature-name>.md`"));
    assert!(text("build").contains("No production code without a failing test first."));
    assert!(text("build").contains("and start each one fresh"));
    // A step that waits for the person's yes doesn't claim it in the reply that asks for it
    for id in ["brainstorm", "plan"] {
        assert!(text(id).contains("Until they say yes, end with that question and no Done line."), "{id}");
        assert!(text(id).contains("approved` once they have."), "{id}");
    }
    // The README (served to bots by method_doc) doesn't claim kwant sets telemetry switches at run time
    let readme = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("packs/methods/superpowers/README.md")).unwrap();
    assert!(!readme.contains("Every run still sets") && !readme.contains("DO_NOT_TRACK"), "{readme}");
    assert!(text("build").contains("No claim without fresh evidence"));
    assert!(text("review").contains("read-only"));
    assert!(text("finish").contains("Never merge"));
}

#[test]
fn kwnt_pack_check_reports_a_broken_framework_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (mut m, f) = good();
    m["stages"][0]["gate"] = json!("boss");
    for (path, bytes) in &f {
        let p = dir.path().join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    std::fs::write(dir.path().join(METHOD_FILE), serde_json::to_vec(&m).unwrap()).unwrap();
    let (lines, ok) = packs::check_report(dir.path());
    assert!(!ok);
    assert!(lines[0].starts_with("problem: stage plan: gate \"boss\""), "{lines:?}");
    assert_eq!(lines.last().unwrap(), "1 problem; the Framework can't be used until they are fixed");
}

// df7b: repo_files, the Framework's own files a repo can get as a PR.

fn with_repo_files(m: &mut Value, f: &mut BTreeMap<String, Vec<u8>>) {
    m["repo_files"] = json!(["docs/config.toml", "docs/custom/.gitignore"]);
    f.insert("repo/docs/config.toml".into(), b"[core]\n".to_vec());
    f.insert("repo/docs/custom/.gitignore".into(), b"*.user.toml\n".to_vec());
}

#[test]
fn repo_files_under_a_marker_and_present_pass() {
    let (mut m, mut f) = good();
    with_repo_files(&mut m, &mut f);
    let method = check(&m, &f).unwrap();
    assert_eq!(method.repo_files, ["docs/config.toml", "docs/custom/.gitignore"]);
    // None is the default.
    let (m, f) = good();
    assert!(check(&m, &f).unwrap().repo_files.is_empty());
}

#[test]
fn refuses_a_repo_file_outside_the_markers() {
    refused(
        |m, f| {
            with_repo_files(m, f);
            m["repo_files"] = json!(["docs/config.toml", "src/main.rs"]);
            f.insert("repo/src/main.rs".into(), b"fn main() {}".to_vec());
            f.remove("repo/docs/custom/.gitignore");
        },
        "repo_files src/main.rs isn't under one of the Framework's detect markers (docs/)",
    );
    // A marker is a folder, not a name prefix: docsx/ isn't under docs/.
    refused(
        |m, f| {
            with_repo_files(m, f);
            m["repo_files"] = json!(["docsx/a.md"]);
            f.retain(|k, _| !k.starts_with("repo/"));
            f.insert("repo/docsx/a.md".into(), b"x".to_vec());
        },
        "repo_files docsx/a.md isn't under one of the Framework's detect markers",
    );
    assert!(under_marker("_bmad/config.toml", "_bmad/") && under_marker("_bmad", "_bmad/") && !under_marker("_bmadx/a", "_bmad/"));
    assert!(!under_marker("a", "") && !under_marker("a", "/"));
}

#[test]
fn refuses_a_repo_file_missing_under_repo() {
    refused(
        |m, f| {
            with_repo_files(m, f);
            f.remove("repo/docs/config.toml");
        },
        "repo_files docs/config.toml is missing: add it as repo/docs/config.toml",
    );
}

#[test]
fn refuses_repo_files_that_arent_plain_or_are_listed_twice_or_left_out() {
    for bad in ["../docs/x", "docs/../x", "/docs/x", "docs\\x", "C:docs/x", "docs/", "", "docs/./x"] {
        refused(
            |m, f| {
                with_repo_files(m, f);
                m["repo_files"] = json!([bad]);
                f.retain(|k, _| !k.starts_with("repo/"));
            },
            "must be a relative file path in the repo, without ..",
        );
    }
    refused(
        |m, f| {
            with_repo_files(m, f);
            m["repo_files"] = json!(["docs/config.toml", "docs/config.toml", "docs/custom/.gitignore"]);
        },
        "repo_files names docs/config.toml twice",
    );
    refused(
        |m, f| {
            with_repo_files(m, f);
            f.insert("repo/docs/extra.md".into(), b"x".to_vec());
        },
        "repo/docs/extra.md isn't listed in repo_files",
    );
    refused(
        |m, f| {
            with_repo_files(m, f);
            f.insert("repo/docs/config.toml".into(), vec![0xff, 0xfe]);
        },
        "repo/docs/config.toml is not UTF-8 text",
    );
}

#[test]
fn refuses_repo_files_over_32_kb() {
    refused(
        |m, f| {
            with_repo_files(m, f);
            f.insert("repo/docs/config.toml".into(), vec![b'#'; MAX_REPO_FILES_BYTES]);
        },
        "together they must fit 32 KB",
    );
}

#[test]
fn bmad_ships_its_repo_files_and_only_bmad_does() {
    let bmad = get("bmad").unwrap();
    assert_eq!(bmad.repo_files, ["_bmad/config.toml", "_bmad/custom/.gitignore", "_bmad/render/.gitignore"]);
    let (_, files) = BUILTIN_METHODS.iter().find(|(id, _)| *id == "bmad").unwrap();
    let bytes = |p: &str| files.iter().find(|(f, _)| *f == format!("repo/{p}")).map(|(_, b)| *b).unwrap();
    assert_eq!(bytes("_bmad/custom/.gitignore"), b"*.user.toml\n");
    assert_eq!(bytes("_bmad/render/.gitignore"), b"*\n!.gitignore\n");
    assert_eq!(
        std::str::from_utf8(bytes("_bmad/config.toml")).unwrap(),
        "[core]\noutput_folder = \"{project-root}/_bmad-output\"\n\n[modules.core-tools]\ndesign_system = \"\"\n\n[modules.method]\nrepo_topology = \"monorepo\"\n"
    );
    let total: usize = bmad.repo_files.iter().map(|p| bytes(p).len()).sum();
    assert_eq!(total, 165);
    for id in ["kwant", "openspec", "spec-kit", "superpowers"] {
        assert!(get(id).unwrap().repo_files.is_empty(), "{id}");
    }
}

#[test]
fn kwnt_pack_check_reads_hidden_repo_files_but_no_other_hidden_file() {
    let dir = tempfile::tempdir().unwrap();
    let (mut m, mut f) = good();
    with_repo_files(&mut m, &mut f);
    for (path, bytes) in &f {
        let p = dir.path().join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    std::fs::write(dir.path().join(METHOD_FILE), serde_json::to_vec(&m).unwrap()).unwrap();
    // A hidden file outside repo/ stays skipped, as before.
    std::fs::write(dir.path().join(".DS_Store"), [0u8, 1, 2]).unwrap();
    let (lines, ok) = packs::check_report(dir.path());
    assert!(ok, "{lines:?}");
    // A hidden file under repo/ that isn't listed is refused, like any other.
    std::fs::write(dir.path().join("repo/docs/.env"), b"X=1").unwrap();
    let (lines, ok) = packs::check_report(dir.path());
    assert!(!ok && lines[0] == "problem: repo/docs/.env isn't listed in repo_files; list it or take it out", "{lines:?}");
    std::fs::remove_file(dir.path().join("repo/docs/.env")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc/passwd", dir.path().join("repo/docs/.link")).unwrap();
        let (lines, ok) = packs::check_report(dir.path());
        assert!(!ok && lines[0] == "problem: repo/docs/.link is a link; a Framework holds only plain files", "{lines:?}");
    }
}

#[test]
fn refuse_id_and_stop_mode_say_why_plainly() {
    assert_eq!(refuse_id("kwant"), None);
    assert_eq!(refuse_id("bmad"), None);
    assert_eq!(refuse_id("taskmaster").unwrap(), "There's no Framework called \"taskmaster\". Pick one of: kwant (kwant default), bmad (BMad Method), openspec (OpenSpec), spec-kit (Spec Kit), superpowers (Superpowers).");
    assert_eq!(refuse_id("openspec"), None);
    assert_eq!(refuse_id("spec-kit"), None);
    assert_eq!(refuse_id("superpowers"), None);
    for mode in STOP_MODES {
        assert_eq!(refuse_stop_mode(mode), None);
    }
    assert!(refuse_stop_mode("sometimes").unwrap().contains("must be \"every\", \"before_build\" or \"never\""));
}

// Hats (design item 1).

fn members(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn hats_match_titles_and_the_lead_covers_missing_roles() {
    let kwant = get(DEFAULT_ID).unwrap();
    let fe = presets::get("frontend").unwrap().title.clone();
    let be = presets::get("backend").unwrap().title.clone();
    let qa = presets::get("qa").unwrap().title.clone();

    // A full team: lead, two developers, a QA
    let m = members(&[("lead", "Tech Lead"), ("fe", &fe), ("be", &be.to_lowercase()), ("qa", &qa)]);
    let (hats, missing) = hats(kwant, "lead", &m);
    assert!(missing.is_empty(), "{missing:?}");
    let got: Vec<(&str, Vec<&str>)> = hats.iter().map(|h| (h.bot_id.as_str(), h.role_ids.iter().map(String::as_str).collect())).collect();
    assert_eq!(got, [("lead", vec!["lead"]), ("fe", vec!["dev"]), ("be", vec!["dev"]), ("qa", vec!["qa"])]);

    // No QA on the team: the lead wears it and it is listed as missing
    let m = members(&[("lead", "Tech Lead"), ("fe", &fe), ("writer", "Technical Writer")]);
    let (hats, missing) = super::hats(kwant, "lead", &m);
    assert_eq!(missing, [MissingRole { role_id: "qa".into(), label: "QA".into(), covered_by_bot_id: "lead".into() }]);
    assert_eq!(hats[0], Hat { bot_id: "lead".into(), role_ids: vec!["lead".into(), "qa".into()] });
    assert_eq!(hats[2], Hat { bot_id: "writer".into(), role_ids: vec![] });

    // A lone lead wears every hat
    let (hats, missing) = super::hats(kwant, "solo", &members(&[("solo", "Engineer")]));
    assert_eq!(hats, [Hat { bot_id: "solo".into(), role_ids: vec!["lead".into(), "dev".into(), "qa".into()] }]);
    assert_eq!(missing.iter().map(|r| r.role_id.as_str()).collect::<Vec<_>>(), ["dev", "qa"]);
}
