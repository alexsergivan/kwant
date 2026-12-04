//! df4: the `method_doc` kwant tool. It lists or reads the files of one built-in Framework (method
//! pack, `packs/methods/<id>/…`): the README, every stage's text, templates and checklists. A
//! stage's own text reaches the prompt through `frameworks::stage_block`, cut at 6 KB; this tool
//! is how a bot reads the rest without it being pushed into every prompt.
//!
//! - Read-only, and only the files built into kwnt (`teams::methods::BUILTIN_METHODS`): it never
//!   opens a path on disk, so `..` or an absolute path can't reach anything. It still refuses
//!   them by name, so a bot learns why.
//! - Offered to a turn in a team chat whose team runs a known Framework other than kwant default
//!   ([`offers`]). The dispatch checks the same rule.

use super::continuity::SelfScope;
use super::AppState;
use crate::db::Database;
use crate::teams::methods::{self, BUILTIN_METHODS, DEFAULT_ID};
use serde_json::{json, Value};

pub const TOOL: &str = "method_doc";
/// Bytes of one file the tool returns at most; a longer one is cut at a line boundary.
pub const READ_BYTES: usize = 64 * 1024;

pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": "Your team's Framework (method pack) files, read-only: its README, every step's full text, \
            templates and checklists. With only method_id: the list of its files and sizes. With method_id and path \
            (as the list gives it, e.g. stages/plan.md): that file's text. The current step's text is already in your \
            prompt; read here for the rest or for another step.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "method_id": {"type": "string", "description": "The Framework's id, e.g. kwant"},
                "path": {"type": "string", "description": "A file in it, relative, e.g. README.md or stages/plan.md"},
            },
            "required": ["method_id"],
        },
    })
}

/// The rule: a team whose stored Framework is a built-in one other than kwant default. kwant
/// default's steps are short and need no extra reading; an unknown stored id has no files.
pub fn offers(team_framework_id: Option<&str>) -> bool {
    team_framework_id.is_some_and(|id| id != DEFAULT_ID && methods::get(id).is_some())
}

/// [`offers`] for the team chat `team_id` (no team: not offered).
pub async fn offered_for(db: &Database, team_id: Option<&str>) -> bool {
    let Some(team) = team_id else { return false };
    let stored = db.team_framework(team).await.ok().flatten();
    offers(stored.as_ref().map(|f| f.framework_id.as_str()))
}

/// [`offered_for`] the turn's own team.
pub async fn offered(state: &AppState, scope: &SelfScope) -> bool {
    offered_for(&state.db, scope.origin.as_ref().and_then(|o| o.team_id.as_deref())).await
}

/// [`TOOL`]: the same refusal as an unknown tool when the turn isn't offered it.
pub async fn tool_call(state: &AppState, scope: &SelfScope, args: &Value) -> (String, bool) {
    if !offered(state, scope).await {
        return ("method_doc is for a team that runs a Framework other than kwant default; this chat's team doesn't.".into(), true);
    }
    run(args)
}

fn known_ids() -> String {
    BUILTIN_METHODS.iter().map(|(id, _)| *id).collect::<Vec<_>>().join(", ")
}

fn size_words(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} bytes")
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    }
}

/// Why `path` can't name a file in a method pack; `None` when its shape is fine.
fn refuse_path(path: &str) -> Option<&'static str> {
    if path.starts_with('/') || path.starts_with('\\') || path.contains(':') {
        return Some("path must be relative to the Framework's folder, e.g. stages/plan.md");
    }
    if path.contains('\\') || path.contains('\0') {
        return Some("path uses / between folders and has no special characters");
    }
    if path.split('/').any(|s| s == ".." || s == ".") {
        return Some("path can't use .. or . : it reads only files inside this Framework");
    }
    None
}

/// List (no `path`) or read one file. Pure: only the built-in files.
pub fn run(args: &Value) -> (String, bool) {
    let id = args["method_id"].as_str().unwrap_or("").trim();
    let Some((_, files)) = BUILTIN_METHODS.iter().find(|(m, _)| *m == id) else {
        let shown = if id.is_empty() { "No method_id given".to_string() } else { format!("There's no Framework called {id:?}") };
        return (format!("{shown}. Known ones: {}.", known_ids()), true);
    };
    let path = args["path"].as_str().unwrap_or("").trim();
    if path.is_empty() {
        let lines: Vec<String> = files.iter().map(|(p, b)| format!("- {p} ({})", size_words(b.len()))).collect();
        return (format!("Files of {id}:\n{}", lines.join("\n")), false);
    }
    if let Some(why) = refuse_path(path) {
        return (format!("Can't read {path:?}: {why}."), true);
    }
    let wanted = path;
    let Some((_, bytes)) = files.iter().find(|(p, _)| *p == wanted) else {
        let names: Vec<&str> = files.iter().map(|(p, _)| *p).collect();
        return (format!("{id} has no file {path:?}. Its files: {}.", names.join(", ")), true);
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return (format!("{path} isn't text."), true);
    };
    if text.len() <= READ_BYTES {
        return (format!("--- {id}/{wanted} ---\n{text}"), false);
    }
    let mut end = READ_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    if let Some(nl) = text[..end].rfind('\n') {
        end = nl;
    }
    (
        format!("--- {id}/{wanted} (first {} of {}) ---\n{}\n(cut here)", size_words(end), size_words(text.len()), &text[..end]),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::spaces::SpaceId;

    #[test]
    fn lists_a_methods_files() {
        let (out, err) = run(&json!({"method_id": "kwant"}));
        assert!(!err, "{out}");
        assert!(out.starts_with("Files of kwant:\n"));
        for f in ["- method.json (", "- README.md (", "- stages/plan.md (", "- stages/build.md ("] {
            assert!(out.contains(f), "{f} missing in {out}");
        }
    }

    #[test]
    fn lists_and_reads_the_bmad_files() {
        let (out, err) = run(&json!({"method_id": "bmad"}));
        assert!(!err, "{out}");
        for f in ["- method.json (", "- README.md (", "- LICENSE (", "- stages/brief.md (", "- stages/review.md ("] {
            assert!(out.contains(f), "{f} missing in {out}");
        }
        let (out, err) = run(&json!({"method_id": "bmad", "path": "stages/brief.md"}));
        assert!(!err, "{out}");
        assert!(out.starts_with("--- bmad/stages/brief.md ---\nYou are Mary, the Business Analyst."), "{out}");
    }

    #[test]
    fn lists_and_reads_the_openspec_files() {
        let (out, err) = run(&json!({"method_id": "openspec"}));
        assert!(!err, "{out}");
        for f in ["- method.json (", "- README.md (", "- LICENSE (", "- stages/explore.md (", "- stages/propose.md (", "- stages/archive.md ("] {
            assert!(out.contains(f), "{f} missing in {out}");
        }
        let (out, err) = run(&json!({"method_id": "openspec", "path": "stages/propose.md"}));
        assert!(!err, "{out}");
        assert!(out.starts_with("--- openspec/stages/propose.md ---\nYou are the Lead. Propose one change"), "{out}");
    }

    #[test]
    fn lists_and_reads_the_spec_kit_files() {
        let (out, err) = run(&json!({"method_id": "spec-kit"}));
        assert!(!err, "{out}");
        for f in ["- method.json (", "- README.md (", "- LICENSE (", "- stages/constitution.md (", "- stages/converge.md ("] {
            assert!(out.contains(f), "{f} missing in {out}");
        }
        let (out, err) = run(&json!({"method_id": "spec-kit", "path": "stages/specify.md"}));
        assert!(!err, "{out}");
        assert!(out.starts_with("--- spec-kit/stages/specify.md ---\nYou write the feature's spec"), "{out}");
    }

    #[test]
    fn lists_and_reads_the_superpowers_files() {
        let (out, err) = run(&json!({"method_id": "superpowers"}));
        assert!(!err, "{out}");
        for f in ["- method.json (", "- README.md (", "- LICENSE (", "- stages/brainstorm.md (", "- stages/finish.md ("] {
            assert!(out.contains(f), "{f} missing in {out}");
        }
        let (out, err) = run(&json!({"method_id": "superpowers", "path": "stages/build.md"}));
        assert!(!err, "{out}");
        assert!(out.starts_with("--- superpowers/stages/build.md ---\nYou build the approved plan one task at a time"), "{out}");
    }

    #[test]
    fn reads_one_file_whole() {
        let (out, err) = run(&json!({"method_id": "kwant", "path": "stages/plan.md"}));
        assert!(!err, "{out}");
        let text = &methods::get("kwant").unwrap().stages.iter().find(|s| s.id == "plan").unwrap().text;
        assert_eq!(out, format!("--- kwant/stages/plan.md ---\n{text}"));
    }

    #[test]
    fn refuses_traversal_and_absolute_paths() {
        for path in [
            "../index.json",
            "../../src/main.rs",
            "stages/../../openspec/method.json",
            "stages/./plan.md",
            "./README.md",
            "/etc/passwd",
            "\\windows\\win.ini",
            "C:/x",
            "stages\\plan.md",
            "a\0b",
        ] {
            let (out, err) = run(&json!({"method_id": "kwant", "path": path}));
            assert!(err, "{path:?} was read: {out}");
            assert!(out.starts_with("Can't read"), "{path:?}: {out}");
        }
        // A file of another Framework isn't reachable through this one
        // (every built-in has a README.md now, so ask for a step only Superpowers has)
        let (out, err) = run(&json!({"method_id": "openspec", "path": "stages/brainstorm.md"}));
        assert!(err && out.contains("openspec has no file \"stages/brainstorm.md\". Its files: "), "{out}");
    }

    #[test]
    fn refuses_unknown_ids_and_names_the_known_ones() {
        let (out, err) = run(&json!({"method_id": "taskmaster"}));
        assert!(err);
        assert_eq!(out, "There's no Framework called \"taskmaster\". Known ones: kwant, bmad, openspec, spec-kit, superpowers.");
        let (out, err) = run(&json!({"method_id": "../kwant", "path": "README.md"}));
        assert!(err && out.starts_with("There's no Framework called"), "{out}");
        let (out, err) = run(&json!({}));
        assert!(err && out.starts_with("No method_id given. Known ones: kwant"), "{out}");
        let (out, err) = run(&json!({"method_id": "kwant", "path": "stages/review.md"}));
        assert!(err && out.contains("kwant has no file \"stages/review.md\""), "{out}");
    }

    #[test]
    fn the_rule_offers_it_only_for_a_known_framework_other_than_kwant() {
        assert!(!offers(None));
        assert!(!offers(Some("kwant")));
        assert!(!offers(Some("taskmaster")), "an unknown stored id has no files");
        assert!(offers(Some("bmad")));
        assert!(offers(Some("spec-kit")));
        assert!(offers(Some("openspec")));
        assert!(offers(Some("superpowers")));
    }

    #[tokio::test]
    async fn a_team_chat_gets_it_once_its_team_runs_another_framework() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let space = SpaceId::default_space();
        let lead = db
            .create_kwant(
                &space,
                &crate::db::models::NewKwant {
                    name: "Core lead".into(),
                    title: String::new(),
                    persona_prompt: String::new(),
                    soul: String::new(),
                    avatar_sprite: String::new(),
                    driver_type: "api".into(),
                    preferred_model: "auto".into(),
                },
            )
            .await
            .unwrap();
        let team = db
            .create_team(
                &space,
                &crate::db::models::NewTeam {
                    name: "Core".into(),
                    description: None,
                    icon: None,
                    lead_kwant_id: lead.id.clone(),
                    member_kwants: vec![lead.id],
                    workspace_path: None,
                    repo_url: None,
                },
            )
            .await
            .unwrap();
        assert!(!offered_for(&db, None).await, "a chat outside a team");
        assert!(!offered_for(&db, Some(team.id.as_str())).await, "a new team runs kwant default");
        db.set_team_framework(&team.id, Some("openspec"), None).await.unwrap();
        assert!(offered_for(&db, Some(team.id.as_str())).await);
        db.set_team_framework(&team.id, Some("kwant"), None).await.unwrap();
        assert!(!offered_for(&db, Some(team.id.as_str())).await);
        assert!(!offered_for(&db, Some("missing")).await);
    }
}
