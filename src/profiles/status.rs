//! Whether each profile is signed in, checked with the engine CLI's own status command and
//! cached so the profile list stays fast and turns never wait on a check.

use super::login::LoginManager;
use super::{managed_home, Engine};
use crate::db::models::LlmProfile;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a sign-in check is reused.
pub const STATUS_TTL: Duration = Duration::from_secs(60);
/// Longest a single check may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ProfileStatus {
    /// `None` when it couldn't be told (CLI not installed, check timed out).
    pub signed_in: Option<bool>,
    /// The account the CLI reports (email or sign-in method), or "API key".
    pub account_label: Option<String>,
    /// When a claude.ai sign-in ends, as Claude Code gives it: a UTC time, or a plain
    /// `YYYY-MM-DD`. `None` when it gives none or it can't be read.
    pub sign_in_ends: Option<String>,
}

/// Profile homes, sign-in checks and logins.
pub struct ProfileManager {
    pub data_dir: PathBuf,
    pub logins: LoginManager,
    cache: Mutex<HashMap<String, (Instant, ProfileStatus)>>,
    /// The last check of each Custom API account: its status and the models it lists.
    custom: Mutex<HashMap<String, (Instant, crate::drivers::custom::CustomCheck)>>,
    /// When each account's limits were last read on the person's "Check now".
    usage_checks: Mutex<HashMap<String, Instant>>,
    /// When each API key that couldn't be checked when it was added was last tried again.
    pub key_rechecks: super::key_check::Rechecks,
    /// What the checks said that [`ProfileStatus`] doesn't tell.
    heard: Mutex<Heard>,
}

#[derive(Default)]
struct Heard {
    /// Accounts signed in on some check since the start.
    in_once: HashSet<String>,
    /// Accounts whose last check answered something other than signed in or out. Failover skips
    /// them as signed out, but nobody is told that they are.
    unread: HashSet<String>,
}

impl ProfileManager {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            logins: LoginManager::default(),
            cache: Mutex::new(HashMap::new()),
            custom: Mutex::new(HashMap::new()),
            usage_checks: Mutex::new(HashMap::new()),
            key_rechecks: Default::default(),
            heard: Default::default(),
        }
    }

    /// Takes this account's turn to read its limits fresh: `true` at most once per
    /// [`super::usage::CHECK_EVERY`], since each Claude read spends a little of its limit.
    pub fn claim_usage_check(&self, id: &str) -> bool {
        let Ok(mut checks) = self.usage_checks.lock() else { return false };
        let now = Instant::now();
        if checks.get(id).is_some_and(|at| now.duration_since(*at) < super::usage::CHECK_EVERY) {
            return false;
        }
        checks.insert(id.to_string(), now);
        true
    }

    /// The config dir a `cli_home` profile runs with.
    pub fn home_of(&self, p: &LlmProfile) -> Option<PathBuf> {
        (p.kind == "cli_home").then(|| {
            p.home_dir
                .as_ref()
                .map(PathBuf::from)
                .unwrap_or_else(|| managed_home(&self.data_dir, &p.id))
        })
    }

    pub fn set_status(&self, id: &str, status: ProfileStatus) {
        {
            let mut heard = self.heard.lock().unwrap();
            heard.unread.remove(id);
            if status.signed_in == Some(true) {
                heard.in_once.insert(id.to_string());
            }
        }
        self.cache
            .lock()
            .unwrap()
            .insert(id.to_string(), (Instant::now(), status));
    }

    pub fn invalidate(&self, id: &str) {
        self.cache.lock().unwrap().remove(id);
        self.custom.lock().unwrap().remove(id);
    }

    /// Forgets the check of the engine's own sign-in in every space, once it was signed in or out
    /// from Settings: the old answer (and its end date) is about a login that is gone.
    pub fn invalidate_system(&self, engine: &str) {
        let own = crate::db::profiles::system_profile_id(engine);
        let in_a_space = format!("{own}_");
        self.cache.lock().unwrap().retain(|id, _| *id != own && !id.starts_with(&in_a_space));
    }

    /// Records a Custom API account's check; "ready" counts as signed in.
    pub fn set_custom(&self, id: &str, check: crate::drivers::custom::CustomCheck) {
        self.set_status(
            id,
            ProfileStatus {
                signed_in: Some(check.ready()),
                account_label: Some(check.detail.clone()),
                sign_in_ends: None,
            },
        );
        self.custom
            .lock()
            .unwrap()
            .insert(id.to_string(), (Instant::now(), check));
    }

    /// A Custom API account's last check, if still fresh.
    pub fn custom_check(&self, id: &str) -> Option<crate::drivers::custom::CustomCheck> {
        self.custom
            .lock()
            .unwrap()
            .get(id)
            .filter(|(at, _)| at.elapsed() < STATUS_TTL)
            .map(|(_, c)| c.clone())
    }

    /// A Custom API account's last check, however old.
    pub fn last_custom_check(&self, id: &str) -> Option<crate::drivers::custom::CustomCheck> {
        self.custom.lock().unwrap().get(id).map(|(_, c)| c.clone())
    }

    /// Profiles whose last check said signed out, for failover to skip.
    pub fn signed_out(&self) -> HashSet<String> {
        self.cache
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, (_, s))| s.signed_in == Some(false))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// What the account's last check clearly said: signed in or signed out. `None` without a check,
    /// and when its answer couldn't be read.
    pub fn clear_answer(&self, id: &str) -> Option<bool> {
        let said = self.cache.lock().unwrap().get(id).and_then(|(_, s)| s.signed_in);
        said.filter(|_| !self.heard.lock().unwrap().unread.contains(id))
    }

    /// Whether a check since the start found the account signed in.
    pub fn was_signed_in(&self, id: &str) -> bool {
        self.heard.lock().unwrap().in_once.contains(id)
    }

    /// Profiles whose last check said signed in, for Engines to call ready.
    pub fn signed_in(&self) -> HashSet<String> {
        self.cache
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, (_, s))| s.signed_in == Some(true))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Sign-in status of every profile; checks run concurrently, only for stale entries.
    /// `with_key`: profiles (and system profiles whose engine has a Settings or env key) that
    /// count as signed in through an API key.
    pub async fn statuses(
        &self,
        profiles: &[LlmProfile],
        with_key: &HashSet<String>,
    ) -> HashMap<String, ProfileStatus> {
        let mut out = HashMap::new();
        let mut checks = Vec::new();
        {
            let cache = self.cache.lock().unwrap();
            for p in profiles {
                if p.kind == "api_key" || (p.kind == "system" && with_key.contains(&p.id)) {
                    let has = with_key.contains(&p.id);
                    out.insert(
                        p.id.clone(),
                        ProfileStatus {
                            signed_in: Some(has),
                            account_label: has.then(|| "API key".to_string()),
                            sign_in_ends: None,
                        },
                    );
                    continue;
                }
                if p.kind == "custom_api" {
                    // Checked over HTTP by the caller (`profile_turn::refresh_custom`), never by a CLI
                    if let Some((_, s)) = cache.get(&p.id) {
                        out.insert(p.id.clone(), s.clone());
                    }
                    continue;
                }
                match cache.get(&p.id) {
                    Some((at, s)) if at.elapsed() < STATUS_TTL => {
                        out.insert(p.id.clone(), s.clone());
                    }
                    _ => {
                        if let Some(engine) = Engine::parse(&p.engine) {
                            checks.push((p.id.clone(), engine, self.home_of(p)));
                        }
                    }
                }
            }
        }
        let results =
            futures::future::join_all(checks.into_iter().map(|(id, engine, home)| async move {
                let mut unread = false;
                let status = probe_noting(engine, home.as_deref(), &mut unread).await;
                (id, status, unread)
            }))
            .await;
        for (id, status, unread) in results {
            self.set_status(&id, status.clone());
            if unread {
                self.heard.lock().unwrap().unread.insert(id.clone());
            }
            out.insert(id, status);
        }
        out
    }
}

/// Asks the engine's CLI whether it's signed in, with `home` as its config dir (`None`: the
/// CLI's own default, i.e. the system profile).
pub async fn probe(engine: Engine, home: Option<&Path>) -> ProfileStatus {
    probe_noting(engine, home, &mut false).await
}

/// [`probe`], setting `unread` when a "signed out" only means the answer couldn't be read.
async fn probe_noting(engine: Engine, home: Option<&Path>, unread: &mut bool) -> ProfileStatus {
    if engine == Engine::Grok {
        // grok has no status command; a login is its auth file
        let file = match home {
            Some(h) => Some(h.join("auth.json")),
            None => std::env::var_os("GROK_AUTH_PATH")
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .or_else(|| engine.system_home().map(|h| h.join("auth.json"))),
        };
        let signed_in = file.is_some_and(|f| f.is_file());
        return ProfileStatus {
            signed_in: Some(signed_in),
            account_label: signed_in.then(|| "grok login".into()),
            sign_in_ends: None,
        };
    }
    let Some(bin) = crate::drivers::find_cli_binary(engine.as_str()) else {
        return ProfileStatus {
            signed_in: None,
            account_label: Some(format!("{} CLI not installed", engine.as_str())),
            sign_in_ends: None,
        };
    };
    let mut cmd = match home {
        Some(home) => super::CliEnv::for_home(engine, home).command(bin),
        None => crate::drivers::cli::cli_command(bin),
    };
    match engine {
        Engine::Claude => cmd.args(["auth", "status", "--json"]),
        _ => cmd.args(["login", "status"]),
    };
    cmd.env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let Ok(Ok(out)) = tokio::time::timeout(PROBE_TIMEOUT, cmd.output()).await else {
        return ProfileStatus::default();
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    match engine {
        Engine::Claude => claude_status(&stdout),
        _ => {
            *unread = codex_unread(out.status.success(), &stdout, &stderr);
            codex_status(out.status.success(), &stdout, &stderr)
        }
    }
}

pub(crate) fn claude_status(stdout: &str) -> ProfileStatus {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(stdout.trim()) else {
        return ProfileStatus::default();
    };
    let signed_in = v["loggedIn"].as_bool();
    // An auth method like "third_party" isn't an account: name the provider it runs on instead
    let label = ["email", "emailAddress", "account"]
        .iter()
        .find_map(|k| v[*k].as_str().filter(|s| !s.is_empty()))
        .map(|s| s.chars().take(80).collect())
        .or_else(|| (v["authMethod"] == "third_party").then(|| third_party_name(v["apiProvider"].as_str())));
    ProfileStatus {
        signed_in,
        account_label: if signed_in == Some(true) { label } else { None },
        // Only a claude.ai sign-in can be made again from Settings; a token or another provider can't
        sign_in_ends: (signed_in == Some(true) && v["authMethod"] == "claude.ai")
            .then(|| v["loginExpiresAt"].as_str().and_then(end_date))
            .flatten(),
    }
}

/// The end of a sign-in in the two forms kwnt passes on: a UTC time to the second, or a plain
/// date. The CLI's text itself never goes further, and anything else counts as no date.
fn end_date(text: &str) -> Option<String> {
    use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
    if text.len() == 10 {
        return NaiveDate::parse_from_str(text, "%Y-%m-%d").ok().map(|d| d.format("%Y-%m-%d").to_string());
    }
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|t| t.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Secs, true))
}

/// What Claude Code runs on when it's set up for another provider instead of a Claude login.
fn third_party_name(provider: Option<&str>) -> String {
    match provider {
        Some("bedrock") => "Amazon Bedrock",
        Some("vertex") => "Google Vertex AI",
        Some("foundry") => "Microsoft Foundry",
        _ => "a third-party provider",
    }
    .into()
}

/// Whether `codex login status` failed without saying it isn't logged in (a broken config, say).
pub(crate) fn codex_unread(success: bool, stdout: &str, stderr: &str) -> bool {
    !success && !format!("{stdout}{stderr}").to_lowercase().contains("not logged in")
}

pub(crate) fn codex_status(success: bool, stdout: &str, stderr: &str) -> ProfileStatus {
    let text = format!("{stdout}\n{stderr}");
    let line = text
        .lines()
        .map(|l| super::login::strip_ansi(l).trim().to_string())
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    let signed_in = success && !line.to_lowercase().contains("not logged in");
    ProfileStatus {
        signed_in: Some(signed_in),
        account_label: signed_in
            .then(|| super::classify::redact_detail(&line, 60))
            .filter(|s| !s.is_empty()),
        sign_in_ends: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_status_output() {
        let s =
            claude_status(r#"{"loggedIn":true,"authMethod":"claude.ai","email":"me@example.com"}"#);
        assert_eq!(
            s,
            ProfileStatus {
                signed_in: Some(true),
                account_label: Some("me@example.com".into()),
                ..Default::default()
            }
        );
        let s = claude_status(r#"{"loggedIn":false,"authMethod":"none"}"#);
        assert_eq!(
            s,
            ProfileStatus {
                signed_in: Some(false),
                account_label: None,
                ..Default::default()
            }
        );
        assert_eq!(claude_status("garbage"), ProfileStatus::default());
        // Set up for Bedrock (as this machine's env can do): the provider, never "third_party"
        let s = claude_status(r#"{"loggedIn":true,"authMethod":"third_party","apiProvider":"bedrock"}"#);
        assert_eq!(s.account_label.as_deref(), Some("Amazon Bedrock"));
        let s = claude_status(r#"{"loggedIn":true,"authMethod":"claude.ai"}"#);
        assert_eq!(s.account_label, None);
        let s = codex_status(true, "Logged in using ChatGPT\n", "");
        assert_eq!(s.signed_in, Some(true));
        assert_eq!(s.account_label.as_deref(), Some("Logged in using ChatGPT"));
        assert_eq!(
            codex_status(false, "", "Not logged in\n").signed_in,
            Some(false)
        );
    }

    #[tokio::test]
    async fn grok_status_is_its_auth_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            probe(Engine::Grok, Some(dir.path())).await.signed_in,
            Some(false)
        );
        std::fs::write(dir.path().join("auth.json"), "{}").unwrap();
        assert_eq!(
            probe(Engine::Grok, Some(dir.path())).await.signed_in,
            Some(true)
        );
    }

    #[test]
    fn only_a_clear_codex_answer_is_read() {
        assert!(!codex_unread(true, "Logged in using ChatGPT\n", ""));
        assert!(!codex_unread(false, "", "Not logged in\n"));
        assert!(codex_unread(false, "", "Error loading configuration: invalid value\n"));
        assert!(codex_unread(false, "", ""));
    }

    #[test]
    fn a_check_that_found_an_account_signed_in_is_remembered() {
        let m = ProfileManager::new(PathBuf::from("/tmp/x"));
        let says = |signed_in| ProfileStatus { signed_in, ..Default::default() };
        m.set_status("a", says(Some(false)));
        assert_eq!((m.clear_answer("a"), m.was_signed_in("a")), (Some(false), false));
        m.set_status("a", says(Some(true)));
        m.invalidate("a");
        assert_eq!((m.clear_answer("a"), m.was_signed_in("a")), (None, true));
        m.set_status("a", says(None));
        assert_eq!((m.clear_answer("a"), m.was_signed_in("a")), (None, true));
    }

    #[test]
    fn signed_out_cache() {
        let m = ProfileManager::new(PathBuf::from("/tmp/x"));
        m.set_status(
            "a",
            ProfileStatus {
                signed_in: Some(false),
                account_label: None,
                ..Default::default()
            },
        );
        m.set_status(
            "b",
            ProfileStatus {
                signed_in: Some(true),
                account_label: None,
                ..Default::default()
            },
        );
        m.set_status("c", ProfileStatus::default());
        assert_eq!(m.signed_out(), HashSet::from(["a".to_string()]));
        m.invalidate("a");
        assert!(m.signed_out().is_empty());
    }
}
