//! The MCP servers this Mac's own tools already use: Claude Code, Claude Desktop, Cursor and
//! Codex. Read only, and read again each time the Share window looks: nothing here is started or
//! shared by being found. Only servers that are started by a command are listed; one that is
//! only an address has nothing to run on this Mac.

use super::store::{Added, Program};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub const CLAUDE_CODE: &str = "Claude Code";
pub const CLAUDE_DESKTOP: &str = "Claude Desktop";
pub const CURSOR: &str = "Cursor";
pub const CODEX: &str = "Codex";

/// The most of a config file that is read (Claude Code's holds history too).
const MAX_CONFIG_BYTES: u64 = 16 * 1024 * 1024;

/// One row: a name, what starts it, and where it was found. The same name with the same command
/// in two places is one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub program: Program,
    pub found_in: Vec<String>,
}

fn program(entry: &Value) -> Option<Program> {
    let command = entry["command"].as_str()?.trim();
    if command.is_empty() {
        return None;
    }
    let args = match entry.get("args") {
        None | Some(Value::Null) => Vec::new(),
        // an argument that isn't text means we don't know what would run
        Some(Value::Array(args)) => args.iter().map(|a| a.as_str().map(str::to_string)).collect::<Option<_>>()?,
        Some(_) => return None,
    };
    let env: BTreeMap<String, String> = entry["env"]
        .as_object()
        .map(|env| env.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
        .unwrap_or_default();
    Some(Program { command: command.to_string(), args, env })
}

fn add(rows: &mut Vec<Found>, name: &str, program: Program, source: &str) {
    let name = name.trim();
    // kwant's own entry, written for a turn, is not the person's server
    if name.is_empty() || matches!(name, "kwnt" | "kwnt_tools") {
        return;
    }
    match rows.iter_mut().find(|r| r.name == name && r.program == program) {
        Some(row) => {
            if !row.found_in.iter().any(|s| s == source) {
                row.found_in.push(source.to_string());
            }
        }
        None => rows.push(Found { name: name.to_string(), program, found_in: vec![source.to_string()] }),
    }
}

fn add_all(rows: &mut Vec<Found>, servers: &Value, source: &str) {
    for (name, entry) in servers.as_object().into_iter().flatten() {
        if let Some(program) = program(entry) {
            add(rows, name, program, source);
        }
    }
}

fn read(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    (meta.is_file() && meta.len() <= MAX_CONFIG_BYTES).then(|| std::fs::read_to_string(path).ok())?
}

fn json(path: &Path) -> Value {
    read(path).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
}

/// Everything found under `home`, by name.
pub fn look(home: &Path) -> Vec<Found> {
    let mut rows = Vec::new();

    let code = json(&home.join(".claude.json"));
    add_all(&mut rows, &code["mcpServers"], CLAUDE_CODE);
    for project in code["projects"].as_object().into_iter().flat_map(|p| p.values()) {
        add_all(&mut rows, &project["mcpServers"], CLAUDE_CODE);
    }

    let desktop = home.join("Library/Application Support/Claude/claude_desktop_config.json");
    add_all(&mut rows, &json(&desktop)["mcpServers"], CLAUDE_DESKTOP);
    add_all(&mut rows, &json(&home.join(".cursor/mcp.json"))["mcpServers"], CURSOR);

    let codex = read(&home.join(".codex/config.toml")).and_then(|t| toml::from_str::<Value>(&t).ok());
    if let Some(codex) = codex {
        add_all(&mut rows, &codex["mcp_servers"], CODEX);
    }

    rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    rows
}

/// The line typed in "Add by command", as Terminal would split it: spaces part the words, quotes
/// keep them together, a backslash keeps the next character. Nothing is expanded and no shell is
/// run. `None`: nothing to run, or a quote left open.
pub fn split_command(line: &str) -> Option<Program> {
    let mut words: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = line.chars();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('\''), c) => word.get_or_insert_default().push(c),
            (_, '\\') => word.get_or_insert_default().push(chars.next()?),
            (Some(_), c) => word.get_or_insert_default().push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (None, c) => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return None;
    }
    words.extend(word);
    let mut words = words.into_iter();
    // `NAME=value` before the command sets its environment, as in Terminal
    let mut env = BTreeMap::new();
    let command = loop {
        let word = words.next()?;
        match word.split_once('=') {
            Some((name, value)) if is_env_name(name) => {
                env.insert(name.to_string(), value.to_string());
            }
            _ => break word,
        }
    };
    (!command.is_empty()).then(|| Program { command, args: words.collect(), env })
}

fn is_env_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The rows of "Add by command", as found ones are.
pub fn added_rows(added: &[Added]) -> impl Iterator<Item = Found> + '_ {
    added.iter().map(|a| Found { name: a.name.clone(), program: a.program.clone(), found_in: Vec::new() })
}

/// The command as the Share window shows it. Environment values are never part of it.
pub fn shown_command(program: &Program) -> String {
    std::iter::once(&program.command)
        .chain(&program.args)
        .map(|w| {
            let plain = !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@=+,%".contains(c));
            if plain {
                w.clone()
            } else {
                format!("'{}'", w.replace('\'', r"'\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(home: &Path, file: &str, text: &str) {
        let path = home.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn servers_started_by_a_command_are_found_in_all_four_tools() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        write(
            h,
            ".claude.json",
            r#"{"mcpServers": {"figma": {"command": "npx", "args": ["figma-mcp"], "env": {"FIGMA_TOKEN": "x"}},
                                "online": {"type": "http", "url": "https://mcp.example.com"},
                                "kwnt": {"command": "kwnt"}},
                "projects": {"/p": {"mcpServers": {"db": {"command": "db-mcp"}}}}}"#,
        );
        write(
            h,
            "Library/Application Support/Claude/claude_desktop_config.json",
            r#"{"mcpServers": {"db": {"command": "db-mcp", "args": []}, "bad": {"command": "x", "args": [1]}}}"#,
        );
        write(h, ".cursor/mcp.json", r#"{"mcpServers": {"db": {"command": "db-mcp", "args": ["--other"]}}}"#);
        write(h, ".codex/config.toml", "[mcp_servers.notes]\ncommand = \"notes-mcp\"\nargs = [\"-v\"]\n");
        let rows: Vec<(String, Vec<String>)> = look(h).into_iter().map(|r| (r.name, r.found_in)).collect();
        let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            rows,
            [
                ("db".to_string(), s(&[CLAUDE_CODE, CLAUDE_DESKTOP])),
                ("db".to_string(), s(&[CURSOR])),
                ("figma".to_string(), s(&[CLAUDE_CODE])),
                ("notes".to_string(), s(&[CODEX])),
            ]
        );
    }

    #[test]
    fn a_typed_command_is_split_like_in_terminal_and_nothing_is_expanded() {
        let p = split_command(r#"TOKEN=a\ b npx -y "my server" 'it''s' $HOME ~ ; rm"#).unwrap();
        assert_eq!(p.command, "npx");
        assert_eq!(p.args, ["-y", "my server", "its", "$HOME", "~", ";", "rm"]);
        assert_eq!(p.env.get("TOKEN").map(String::as_str), Some("a b"));
        assert_eq!(split_command("x --flag=1").unwrap().args, ["--flag=1"]);
        for bad in ["", "   ", "A=1", "npx \"open", "trailing\\"] {
            assert_eq!(split_command(bad), None, "{bad:?}");
        }
        assert_eq!(shown_command(&p), r#"npx -y 'my server' its '$HOME' '~' ';' rm"#);
        assert!(!shown_command(&p).contains("TOKEN"));
    }
}
