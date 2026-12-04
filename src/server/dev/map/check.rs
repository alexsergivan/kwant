//! What a bot may write on a map (brief item 2). Every refusal is one plain line that says what
//! to fix, and the bot gets it back from `project_map_save`.

use super::{Edge, Part, BOT_READ, EDGE_KINDS, FLAG_KINDS, FLAG_SOURCES, MAIN_FOLDER, PLACES};
use std::collections::{HashMap, HashSet};

/// `where: "inside"` parts one folder may hold.
pub const MAX_INSIDE_PER_FOLDER: usize = 12;
/// Parts on one map, inside and outside.
pub const MAX_PARTS: usize = 40;
pub const MAX_EDGES: usize = 80;
pub const MAX_PATHS: usize = 20;
pub const MAX_KEY_FILES: usize = 8;
pub const MAX_FLAGS: usize = 5;
const MAX_ID: usize = 40;
const MAX_NAME: usize = 60;
const MAX_TEXT: usize = 200;
const MAX_PATH: usize = 300;
pub const MAX_SUMMARY: usize = 1000;
/// Files the bot may list as read (`drawn.from`).
pub const MAX_FROM: usize = 40;

/// A map's parts and arrows, refused with one plain line, against the project's `folders` (ids).
/// Used on what a bot sends and on stored maps alike.
pub fn check(parts: &[Part], edges: &[Edge], folders: &[&str]) -> Result<(), String> {
    if parts.len() > MAX_PARTS {
        return Err(format!("The map has {} parts; draw at most {MAX_PARTS}.", parts.len()));
    }
    if edges.len() > MAX_EDGES {
        return Err(format!("The map has {} arrows; keep it to {MAX_EDGES} or fewer.", edges.len()));
    }
    let mut ids = HashSet::new();
    for p in parts {
        if !ok_id(&p.id) {
            return Err(format!("Part id \"{}\" must be 1-{MAX_ID} lowercase letters, digits, - or _.", short(&p.id)));
        }
        if !ids.insert(p.id.as_str()) {
            return Err(format!("Two parts share the id \"{}\"; give each part its own id.", p.id));
        }
        let name = p.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(format!("Part \"{}\" needs a name of 1-{MAX_NAME} characters.", p.id));
        }
        if p.does.chars().count() > MAX_TEXT || p.icon.chars().count() > MAX_ID {
            return Err(format!("Part \"{}\" has a \"does\" or icon that is too long; keep \"does\" under {MAX_TEXT} characters.", p.id));
        }
        if !PLACES.contains(&p.place.as_str()) {
            return Err(format!("Part \"{}\" must be where \"inside\" or \"outside\".", p.id));
        }
        if p.place == "inside" {
            match p.folder_id.as_deref() {
                Some(f) if folders.contains(&f) => {}
                other => {
                    return Err(format!(
                        "Part \"{}\" is in folder \"{}\", which isn't one of this project's folders ({}).",
                        p.id,
                        short(other.unwrap_or("")),
                        folders.join(", ")
                    ))
                }
            }
        }
        if p.paths.len() > MAX_PATHS || p.key_files.len() > MAX_KEY_FILES || p.flags.len() > MAX_FLAGS {
            return Err(format!("Part \"{}\" lists too much; keep it to {MAX_PATHS} paths, {MAX_KEY_FILES} key files and {MAX_FLAGS} flags.", p.id));
        }
        for path in p.paths.iter().chain(p.key_files.iter().map(|k| &k.path)) {
            if !inside_repo(path) {
                return Err(format!(
                    "Part \"{}\" has the path \"{}\", which is outside the repo; use a path from the repo's top folder, without .. or a leading /.",
                    p.id,
                    short(path)
                ));
            }
        }
        if p.key_files.iter().any(|k| k.why.chars().count() > MAX_TEXT) {
            return Err(format!("Part \"{}\" has a key file note over {MAX_TEXT} characters.", p.id));
        }
        for f in &p.flags {
            if !FLAG_KINDS.contains(&f.kind.as_str()) {
                return Err(format!("Part \"{}\" has the flag \"{}\"; use {}.", p.id, short(&f.kind), FLAG_KINDS.join(", ")));
            }
            if !FLAG_SOURCES.contains(&f.source.as_str()) || f.why.chars().count() > MAX_TEXT {
                return Err(format!("Part \"{}\" has a {} flag without a known source or with a reason over {MAX_TEXT} characters.", p.id, f.kind));
            }
        }
    }
    // Per folder: at most 12 inside parts, and no two in the same place
    let mut per_folder: HashMap<&str, usize> = HashMap::new();
    let mut places: HashMap<(&str, u32, u32), &str> = HashMap::new();
    for p in parts {
        let folder = if p.place == "inside" { p.folder_id.as_deref().unwrap_or(MAIN_FOLDER) } else { "outside" };
        if p.place == "inside" {
            let n = per_folder.entry(folder).or_default();
            *n += 1;
            if *n > MAX_INSIDE_PER_FOLDER {
                let total = parts.iter().filter(|q| q.place == "inside" && q.folder_id.as_deref() == Some(folder)).count();
                return Err(format!("Folder \"{folder}\" has {total} parts; draw at most {MAX_INSIDE_PER_FOLDER} there by joining the smaller ones."));
            }
        }
        if let Some(other) = places.insert((folder, p.rank, p.order), p.id.as_str()) {
            let at = if p.place == "inside" { format!("in folder \"{folder}\"") } else { "outside".to_string() };
            return Err(format!("Parts \"{other}\" and \"{}\" both sit at rank {}, order {} {at}; give each its own place.", p.id, p.rank, p.order));
        }
    }
    for e in edges {
        for end in [&e.from, &e.to] {
            if !ids.contains(end.as_str()) {
                return Err(format!("The arrow from \"{}\" to \"{}\" names \"{}\", which isn't a part on the map.", short(&e.from), short(&e.to), short(end)));
            }
        }
        if !EDGE_KINDS.contains(&e.kind.as_str()) {
            return Err(format!("The arrow from \"{}\" to \"{}\" is a \"{}\"; use calls, feeds or deploys.", e.from, e.to, short(&e.kind)));
        }
        if e.label.as_deref().is_some_and(|l| l.chars().count() > MAX_NAME) {
            return Err(format!("The arrow from \"{}\" to \"{}\" has a label over {MAX_NAME} characters.", e.from, e.to));
        }
    }
    Ok(())
}

/// What a bot sent, made ready for [`check`]: flags it may not write are dropped (only
/// `bot_read` is its to write; one left without a source is taken as `bot_read`), an outside
/// part sits in no folder, and an inside part without a folder sits in the repo's own.
pub fn from_bot(parts: &mut [Part]) {
    for p in parts.iter_mut() {
        for f in p.flags.iter_mut() {
            if f.source.trim().is_empty() {
                f.source = BOT_READ.into();
            }
        }
        p.flags.retain(|f| f.source == BOT_READ);
        if p.place == "outside" {
            p.folder_id = None;
        } else if p.folder_id.as_deref().is_none_or(|f| f.trim().is_empty()) {
            p.folder_id = Some(MAIN_FOLDER.into());
        }
    }
}

/// A path from the repo's top folder: not empty, not absolute, no `..`.
pub fn inside_repo(path: &str) -> bool {
    let p = path.trim();
    let b = p.as_bytes();
    !(p.is_empty()
        || p.len() > MAX_PATH
        || p.contains('\0')
        || p.contains('\\')
        || p.starts_with('/')
        || p.starts_with('~')
        || (b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic())
        || p.split('/').any(|seg| seg == ".."))
}

fn ok_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// At most 40 characters of something the bot wrote, for a refusal line.
fn short(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).collect();
    if s.chars().count() > 40 {
        format!("{}…", s.chars().take(40).collect::<String>())
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Flag, KeyFile, RISK_RULE};
    use super::*;
    use serde_json::Value;

    const EXAMPLES: [(&str, &str); 3] = [
        ("kwant", include_str!("fixtures/kwant.map.json")),
        ("trading-bot", include_str!("fixtures/trading-bot.map.json")),
        ("trading-bot.after-add", include_str!("fixtures/trading-bot.after-add.map.json")),
    ];

    fn example(text: &str) -> (Vec<Part>, Vec<Edge>, Vec<String>) {
        let v: Value = serde_json::from_str(text).unwrap();
        let parts = serde_json::from_value(v["parts"].clone()).unwrap();
        let edges = serde_json::from_value(v["edges"].clone()).unwrap();
        let folders = v["project"]["folders"].as_array().unwrap().iter().map(|f| f["id"].as_str().unwrap().to_string()).collect();
        (parts, edges, folders)
    }

    fn kwant() -> (Vec<Part>, Vec<Edge>) {
        let (p, e, _) = example(EXAMPLES[0].1);
        (p, e)
    }

    fn refused(parts: &[Part], edges: &[Edge]) -> String {
        check(parts, edges, &[MAIN_FOLDER]).expect_err("refused")
    }

    #[test]
    fn the_three_example_maps_pass_the_checks() {
        for (name, text) in EXAMPLES {
            let (parts, edges, folders) = example(text);
            let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
            assert_eq!(check(&parts, &edges, &folders), Ok(()), "{name}");
            // What a bot sends: kwant's flags dropped, the rest still passes
            let mut sent = parts.clone();
            from_bot(&mut sent);
            assert_eq!(check(&sent, &edges, &folders), Ok(()), "{name} as a bot sends it");
        }
        // kwant's map fills its folder: 12 inside parts
        let (parts, _) = kwant();
        assert_eq!(parts.iter().filter(|p| p.place == "inside").count(), MAX_INSIDE_PER_FOLDER);
    }

    #[test]
    fn each_check_refuses_its_bad_case_with_its_line() {
        let (parts, edges) = kwant();
        let first = parts.iter().position(|p| p.place == "inside").unwrap();
        let id = parts[first].id.clone();
        let with = |f: &dyn Fn(&mut Vec<Part>)| {
            let mut p = parts.clone();
            f(&mut p);
            refused(&p, &edges)
        };

        // 13 inside parts in one folder
        let mut extra = parts[first].clone();
        extra.id = "extra".into();
        extra.rank = 99;
        let mut p = parts.clone();
        p.push(extra);
        assert_eq!(refused(&p, &edges), "Folder \"main\" has 13 parts; draw at most 12 there by joining the smaller ones.");

        // Two parts in one place
        let (a, b) = (parts[first].id.clone(), parts.iter().filter(|p| p.place == "inside").nth(1).unwrap().id.clone());
        let line = with(&|p| {
            let (r, o) = (p[first].rank, p[first].order);
            let second = p.iter().position(|q| q.id == b).unwrap();
            p[second].rank = r;
            p[second].order = o;
        });
        assert_eq!(line, format!("Parts \"{a}\" and \"{b}\" both sit at rank {}, order {} in folder \"main\"; give each its own place.", parts[first].rank, parts[first].order));

        // Two parts with one id
        let line = with(&|p| {
            let second = p.iter().position(|q| q.id == b).unwrap();
            p[second].id = a.clone();
        });
        assert_eq!(line, format!("Two parts share the id \"{a}\"; give each part its own id."));

        // An id that isn't one
        assert_eq!(with(&|p| p[first].id = "Risk Rules".into()), "Part id \"Risk Rules\" must be 1-40 lowercase letters, digits, - or _.");

        // A folder the project hasn't got
        assert_eq!(
            with(&|p| p[first].folder_id = Some("engine-core".into())),
            format!("Part \"{id}\" is in folder \"engine-core\", which isn't one of this project's folders (main).")
        );

        // A path outside the repo, in paths or key files
        for bad in ["../engine-core/", "/etc/passwd", "~/secrets", "C:/x", "src/../../x"] {
            assert_eq!(
                with(&|p| p[first].paths.push(bad.into())),
                format!("Part \"{id}\" has the path \"{bad}\", which is outside the repo; use a path from the repo's top folder, without .. or a leading /."),
                "{bad}"
            );
        }
        assert!(with(&|p| p[first].key_files.push(KeyFile { path: "../x.rs".into(), why: String::new() })).contains("outside the repo"));

        // An arrow to a part that isn't there, and an arrow of no known kind
        let mut e = edges.clone();
        e.push(Edge { from: a.clone(), to: "ghost".into(), label: None, kind: "calls".into() });
        assert_eq!(refused(&parts, &e), format!("The arrow from \"{a}\" to \"ghost\" names \"ghost\", which isn't a part on the map."));
        let mut e = edges.clone();
        e.push(Edge { from: a.clone(), to: b.clone(), label: None, kind: "imports".into() });
        assert_eq!(refused(&parts, &e), format!("The arrow from \"{a}\" to \"{b}\" is a \"imports\"; use calls, feeds or deploys."));

        // A flag of no known kind
        assert_eq!(
            with(&|p| p[first].flags.push(Flag { kind: "danger".into(), why: "x".into(), source: BOT_READ.into() })),
            format!("Part \"{id}\" has the flag \"danger\"; use money, production, secrets, customer_data, live_system.")
        );
        // A part neither inside nor outside
        assert_eq!(with(&|p| p[first].place = "nearby".into()), format!("Part \"{id}\" must be where \"inside\" or \"outside\"."));
    }

    #[test]
    fn a_bot_written_risk_rule_flag_is_dropped() {
        let mut parts = kwant().0;
        let i = parts.iter().position(|p| p.place == "inside").unwrap();
        parts[i].flags = vec![
            Flag { kind: "money".into(), why: "Says it handles payments".into(), source: RISK_RULE.into() },
            Flag { kind: "production".into(), why: "x".into(), source: "prod_floor".into() },
            Flag { kind: "secrets".into(), why: "Reads API keys".into(), source: String::new() },
            Flag { kind: "live_system".into(), why: "Talks to the live exchange".into(), source: BOT_READ.into() },
        ];
        from_bot(&mut parts);
        assert_eq!(
            parts[i].flags,
            [
                Flag { kind: "secrets".into(), why: "Reads API keys".into(), source: BOT_READ.into() },
                Flag { kind: "live_system".into(), why: "Talks to the live exchange".into(), source: BOT_READ.into() },
            ]
        );
        assert!(parts.iter().all(|p| p.flags.iter().all(|f| f.source == BOT_READ)));
    }

    #[test]
    fn from_bot_puts_outside_parts_in_no_folder_and_inside_ones_in_main() {
        let (mut parts, _) = kwant();
        let out = parts.iter().position(|p| p.place == "outside").unwrap();
        let inside = parts.iter().position(|p| p.place == "inside").unwrap();
        parts[out].folder_id = Some("main".into());
        parts[inside].folder_id = None;
        from_bot(&mut parts);
        assert_eq!(parts[out].folder_id, None);
        assert_eq!(parts[inside].folder_id.as_deref(), Some(MAIN_FOLDER));
    }

    #[test]
    fn paths_inside_the_repo() {
        for ok in ["src/", "src/server/dev/*.rs", "Cargo.toml", "apps/mac/**", "./src/"] {
            assert!(inside_repo(ok), "{ok}");
        }
        for bad in ["", " ", "/abs", "~/x", "a/../../b", "..", "a\\b", "C:/x", "a\0b"] {
            assert!(!inside_repo(bad), "{bad:?}");
        }
    }
}
