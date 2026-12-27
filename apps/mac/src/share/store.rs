//! What the person chose to share, in `desktop-share.json` beside the list of places. Nothing is
//! in it until a switch is turned on. The command is copied at that moment and the config file it
//! came from is not followed afterwards, so editing Claude's config can't change what a server
//! may run.
//!
//! The file holds the copied environment values (keys and tokens), like the config files it was
//! copied from, so only the person can read it.

use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE: &str = "desktop-share.json";

/// What starts a server: the copy.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

/// Never the values: a `{:?}` in a log line must not print a key.
impl std::fmt::Debug for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Program").field("args", &self.args.len()).field("env", &self.env.len()).finish_non_exhaustive()
    }
}

/// A server the person typed in "Add by command".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    pub name: String,
    pub program: Program,
}

/// A server that was switched on for one kwant server. Switched off it stays, so it keeps its
/// id when it is switched on again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Share {
    pub share_id: String,
    pub name: String,
    pub program: Program,
    /// Where it was found ("Claude Code"); empty when added by command.
    #[serde(default)]
    pub found_in: Vec<String>,
    pub on: bool,
    /// The space that gets it (only read by the server for a new share).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<String>,
    /// The server has taken it once, so its space is settled there.
    #[serde(default)]
    pub accepted: bool,
}

/// Why everything for a server was switched off without the person doing it here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cleared {
    /// Removed on the server, or the server no longer knows this Mac.
    Removed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    /// What this Mac is to that server: made once, per server.
    pub device_id: String,
    /// The server has welcomed this Mac before, so `known: false` means it forgot us.
    #[serde(default)]
    pub linked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleared: Option<Cleared>,
    /// The server may still hold a list with something in it: tell it when it becomes empty,
    /// also if that happened while it couldn't be reached.
    #[serde(default)]
    pub announced: bool,
    #[serde(default)]
    pub shares: Vec<Share>,
}

impl Server {
    pub fn any_on(&self) -> bool {
        self.shares.iter().any(|s| s.on)
    }

    pub fn share(&self, share_id: &str) -> Option<&Share> {
        self.shares.iter().find(|s| s.share_id == share_id)
    }

    pub fn share_mut(&mut self, share_id: &str) -> Option<&mut Share> {
        self.shares.iter_mut().find(|s| s.share_id == share_id)
    }

    pub fn all_off(&mut self) {
        for share in &mut self.shares {
            share.on = false;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// Hex of the key behind every `fingerprint`. It never leaves this Mac.
    #[serde(default)]
    key: String,
    #[serde(default)]
    pub added: Vec<Added>,
    /// By origin ("https://kwant.example.com").
    #[serde(default)]
    pub servers: BTreeMap<String, Server>,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

impl Saved {
    /// A missing file is nothing shared. So is one that can't be read: better to share nothing
    /// than to guess; it is kept aside for the person.
    pub fn load(data_dir: &Path) -> Saved {
        let file = path(data_dir);
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Saved::default(),
            Err(e) => {
                tracing::warn!(error = %e, "couldn't read what is shared; sharing nothing");
                return Saved::default();
            }
        };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            tracing::warn!("the file of shared servers is damaged; sharing nothing");
            let _ = std::fs::rename(&file, file.with_extension("json.damaged"));
            Saved::default()
        })
    }

    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        write_private(&path(data_dir), &serde_json::to_vec_pretty(self)?)
    }

    /// The entry for a server, made on first use.
    pub fn server(&mut self, origin: &str) -> &mut Server {
        self.servers.entry(origin.to_string()).or_insert_with(|| Server { device_id: new_id(), ..Server::default() })
    }

    /// HMAC over the command, its arguments and the environment variables' **names**: tells the
    /// server that the program changed, and nothing about it.
    pub fn fingerprint(&mut self, program: &Program) -> String {
        let key = self.key_bytes();
        let env: Vec<&String> = program.env.keys().collect();
        // JSON keeps the parts apart: ["a b"] and ["a","b"] differ
        let text = serde_json::json!([program.command, program.args, env]).to_string();
        hex(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &key), text.as_bytes()).as_ref())
    }

    fn key_bytes(&mut self) -> Vec<u8> {
        if let Some(key) = unhex(&self.key).filter(|k| k.len() == 32) {
            return key;
        }
        let mut key = [0u8; 32];
        SystemRandom::new().fill(&mut key).expect("the system's random numbers");
        self.key = hex(&key);
        key.to_vec()
    }
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || text.len() % 2 != 0 {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

/// Writes a file only the person can read, whole or not at all.
pub fn write_private(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(&tmp)?;
    out.write_all(bytes)?;
    out.sync_all()?;
    drop(out);
    std::fs::rename(&tmp, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(args: &[&str], env: &[(&str, &str)]) -> Program {
        Program {
            command: "npx".into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            env: env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        }
    }

    #[test]
    fn nothing_is_shared_until_a_switch_is_turned_on() {
        let dir = tempfile::tempdir().unwrap();
        let saved = Saved::load(dir.path());
        assert!(saved.servers.is_empty() && saved.added.is_empty());
        assert!(!path(dir.path()).exists(), "looking writes nothing");
        std::fs::write(path(dir.path()), "{ not json").unwrap();
        assert!(Saved::load(dir.path()).servers.is_empty(), "a damaged file shares nothing");
    }

    #[test]
    fn the_fingerprint_follows_the_command_and_not_the_values_of_keys() {
        let mut saved = Saved::default();
        let one = saved.fingerprint(&program(&["a b"], &[("TOKEN", "1")]));
        assert_eq!(
            one,
            saved.fingerprint(&program(&["a b"], &[("TOKEN", "2")])),
            "a new key value is the same program"
        );
        assert_ne!(one, saved.fingerprint(&program(&["a", "b"], &[("TOKEN", "1")])));
        assert_ne!(one, saved.fingerprint(&program(&["a b"], &[("OTHER", "1")])));
        assert_ne!(one, Saved::default().fingerprint(&program(&["a b"], &[("TOKEN", "1")])), "another Mac's key");
        assert_eq!(one.len(), 64);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_person_can_read_the_file_and_it_reads_back() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mut saved = Saved::default();
        saved.server("https://kwant.example.com").shares.push(Share {
            share_id: new_id(),
            name: "Echo".into(),
            program: program(&["x"], &[("TOKEN", "s3cret")]),
            found_in: vec!["Cursor".into()],
            on: true,
            space_id: None,
            accepted: false,
        });
        saved.save(dir.path()).unwrap();
        assert_eq!(std::fs::metadata(path(dir.path())).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(Saved::load(dir.path()), saved);
        assert!(!format!("{saved:?}").contains("s3cret"));
    }
}
