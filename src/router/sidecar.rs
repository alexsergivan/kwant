//! Managed Laya sidecar: installs `laya-serve` into the kwnt data dir on first run,
//! starts it next to the server, restarts it if it dies and reports its status.

use super::LayaRouter;
use serde::Serialize;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

/// Pinned so every install routes the same way; bump deliberately.
pub const LAYA_PACKAGE: &str = "laya[serve]==0.4.8";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LayaState {
    /// Not checked yet.
    Unknown,
    /// Reachable, but run by someone else (Docker, systemd, a dev shell).
    External,
    Installing,
    Starting,
    Online,
    Offline,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct LayaStatus {
    pub state: LayaState,
    pub detail: String,
    pub url: String,
    pub managed: bool,
}

impl LayaStatus {
    pub fn new(url: &str) -> Self {
        Self { state: LayaState::Unknown, detail: String::new(), url: url.to_string(), managed: false }
    }

    pub fn is_up(&self) -> bool {
        matches!(self.state, LayaState::Online | LayaState::External)
    }
}

#[derive(Debug, Clone)]
pub struct SidecarOptions {
    pub data_dir: PathBuf,
    pub managed: bool,
    /// Comma list of Laya checkpoints to preload (`english`, `multilingual`, `typed-decisions`).
    pub models: String,
}

/// The note kwant keeps in `<data>/laya` once its own Laya was online.
const FILES_NOTE: &str = "files-ready.json";

/// Laya asks Hugging Face at every start whether its files have changed, also when they are on the disk.
/// Once it was online the files of `models` are complete, so the next start of the same Laya can do without
/// asking. It fetches another model only when a message needs it (`multilingual`, for one that isn't English):
/// a start without asking can't, answers with an error, and is then started once more with the network.
struct Files {
    note: PathBuf,
    /// Where the files are.
    folder: PathBuf,
    /// What the note says when it was written for this very start: package, models and folder.
    fits: String,
}

impl Files {
    /// `None`: kwant leaves it alone. It isn't the Laya kwant installed, or the person decides with a setting
    /// of their own (`HF_HUB_OFFLINE=0` counts too).
    fn of(bin: &Path, dir: &Path, models: &str, env: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        let theirs = ["HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE"].iter().any(|k| env(k).is_some());
        if theirs || bin != venv_bin(&dir.join("venv"), "laya-serve") {
            return None;
        }
        let folder = ["HF_HUB_CACHE", "HUGGINGFACE_HUB_CACHE", "HF_HOME"].iter().find_map(|k| env(k));
        let folder = folder.map_or_else(|| dir.join("hf"), PathBuf::from);
        let fits = serde_json::json!({ "package": LAYA_PACKAGE, "models": models, "folder": folder.to_string_lossy() }).to_string();
        Some(Self { note: dir.join(FILES_NOTE), folder, fits })
    }

    fn ready(&self) -> bool {
        self.folder.is_dir() && std::fs::read_to_string(&self.note).is_ok_and(|n| n == self.fits)
    }

    fn keep(&self) {
        if let Err(e) = std::fs::write(&self.note, &self.fits) {
            tracing::warn!("Could not note that Laya's files are there, so its next start asks for them again: {e}");
        }
    }

    fn forget(&self) {
        let _ = std::fs::remove_file(&self.note);
    }
}

/// Starts the supervisor in the background. Cancel the token to stop the sidecar.
pub fn spawn(router: LayaRouter, opts: SidecarOptions, shutdown: CancellationToken) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move { supervise(router, opts, shutdown).await })
}

async fn supervise(router: LayaRouter, opts: SidecarOptions, shutdown: CancellationToken) {
    if router.is_reachable().await {
        router.set_status(LayaState::External, "Using the Laya service already running", false);
        router.warm_up().await;
        return monitor_external(router, shutdown).await;
    }

    let port = match local_port(&router.base_url) {
        Some(port) if opts.managed => port,
        _ => {
            let platform = crate::doctor::Platform::detect();
            let why = if opts.managed {
                let fix = match platform {
                    crate::doctor::Platform::Docker => crate::doctor::laya_fix(platform, false),
                    _ => "Start laya-serve at that address, or unset LAYA_URL so kwnt runs Laya here",
                };
                format!("Laya URL is not on this machine, so the app cannot start it. {fix}")
            } else {
                format!("Laya is not answering and the app is not managing it; using keyword routing. {}", crate::doctor::laya_fix(platform, false))
            };
            router.set_status(LayaState::Offline, &why, false);
            return monitor_external(router, shutdown).await;
        }
    };

    let dir = opts.data_dir.join("laya");
    let _ = std::fs::create_dir_all(&dir);
    let mut backoff = Duration::from_secs(5);
    // The start without asking just failed: this one asks, whatever the note says
    let mut ask = false;

    while !shutdown.is_cancelled() {
        let bin = match ensure_installed(&router, &dir).await {
            Ok(bin) => bin,
            Err(e) => {
                let fix = crate::doctor::laya_fix(crate::doctor::Platform::detect(), true);
                router.set_status(LayaState::Failed, &format!("Install failed: {e}. {fix}"), true);
                if wait_or_cancel(&shutdown, Duration::from_secs(300)).await {
                    return;
                }
                continue;
            }
        };

        let files = Files::of(&bin, &dir, &opts.models, |k| std::env::var_os(k));
        let offline = !std::mem::take(&mut ask) && files.as_ref().is_some_and(Files::ready);
        let loading = if offline {
            "Loading the routing model"
        } else {
            "Loading the routing model (the first start downloads it, ~420 MB)"
        };
        router.set_status(LayaState::Starting, loading, true);
        let log_path = dir.join("laya.log");
        let log_offset = std::fs::metadata(&log_path).map(|m| m.len()).unwrap_or(0);
        let mut child = match start(&bin, &dir, port, &opts.models, offline) {
            Ok(child) => child,
            Err(e) => {
                router.set_status(LayaState::Failed, &format!("Could not start laya-serve: {e}"), true);
                if wait_or_cancel(&shutdown, backoff).await {
                    return;
                }
                continue;
            }
        };

        let started = std::time::Instant::now();
        let (exit, enough) = run_until_exit(&router, &mut child, &shutdown, files.as_ref(), offline).await;
        if shutdown.is_cancelled() {
            let _ = child.kill().await;
            return;
        }

        let reason = last_error_line_from(&log_path, log_offset)
            .unwrap_or_else(|| format!("laya-serve exited ({})", exit.map(|s| s.to_string()).unwrap_or_default()));
        if let Some(files) = files.filter(|_| offline && !enough) {
            tracing::info!(%reason, "The files on the disk are not enough for Laya; starting it once more with the network");
            files.forget();
            ask = true;
            continue;
        }
        tracing::warn!(%reason, "Laya sidecar stopped; restarting in {:?}", backoff);
        router.set_status(LayaState::Failed, &reason, true);

        if started.elapsed() > Duration::from_secs(600) {
            backoff = Duration::from_secs(5);
        }
        if wait_or_cancel(&shutdown, backoff).await {
            return;
        }
        backoff = (backoff * 2).min(Duration::from_secs(300));
    }
}

/// Waits for the child to exit, flipping the status to online once `/health` answers; `files` notes that.
/// Also says whether its files were enough: it was online, and if it is `offline` it answered no question
/// with an error. The first such answer stops it.
async fn run_until_exit(
    router: &LayaRouter,
    child: &mut Child,
    shutdown: &CancellationToken,
    files: Option<&Files>,
    offline: bool,
) -> (Option<std::process::ExitStatus>, bool) {
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let mut online = false;
    let mut was_online = false;
    let mut refusals = router.refusals();
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => return (None, was_online),
            status = child.wait() => return (status.ok(), was_online),
            Ok(()) = refusals.changed(), if offline => {
                let _ = child.kill().await;
                return (None, false);
            }
            _ = tick.tick() => {
                let up = router.is_reachable().await;
                if up && !online {
                    online = true;
                    if !std::mem::replace(&mut was_online, true) {
                        files.inspect(|f| f.keep());
                    }
                    tick = tokio::time::interval(Duration::from_secs(15));
                    tracing::info!(url = %router.base_url, "Laya sidecar online");
                    router.warm_up().await;
                    router.set_status(LayaState::Online, "Model-based routing is active", true);
                } else if !up && online {
                    router.set_status(LayaState::Starting, "Laya stopped answering; waiting for it", true);
                    online = false;
                }
            }
        }
    }
}

async fn monitor_external(router: LayaRouter, shutdown: CancellationToken) {
    loop {
        if wait_or_cancel(&shutdown, Duration::from_secs(30)).await {
            return;
        }
        let up = router.is_reachable().await;
        let current = router.status();
        if up && !current.is_up() {
            router.set_status(LayaState::External, "Using the Laya service already running", false);
            router.warm_up().await;
        } else if !up && current.is_up() {
            router.set_status(LayaState::Offline, "Laya stopped answering; using keyword routing", false);
        }
    }
}

/// Returns the `laya-serve` executable, installing it into `<data>/laya/venv` when missing.
async fn ensure_installed(router: &LayaRouter, dir: &Path) -> Result<PathBuf, String> {
    if let Ok(bin) = std::env::var("KWNT_LAYA_SERVE_BIN") {
        if !bin.is_empty() {
            return Ok(PathBuf::from(bin));
        }
    }
    let venv = dir.join("venv");
    let bin = venv_bin(&venv, "laya-serve");
    if bin.exists() {
        return Ok(bin);
    }

    router.set_status(
        LayaState::Installing,
        "Installing the Laya router (one-time, downloads PyTorch)",
        true,
    );
    let log = dir.join("install.log");
    // The data dir is the parent of `<data>/laya`; uv, else a real Python, else uv installed there
    let data_dir = dir.parent().unwrap_or(dir);
    let home = dirs::home_dir();
    let platform = crate::doctor::Platform::detect();
    let cmds = crate::setup::laya_commands(
        data_dir,
        crate::setup::find_uv(data_dir, home.as_deref()).as_deref(),
        crate::setup::find_python(platform).as_deref(),
        platform == crate::doctor::Platform::Linux,
    );

    let offset = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
    for cmd in cmds {
        let out = log_file(&log)?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let status = Command::new(&cmd.argv[0])
            .args(&cmd.argv[1..])
            .envs(cmd.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err))
            .status()
            .await
            .map_err(|e| format!("{}: {e}", cmd.argv[0]))?;
        if !status.success() {
            let _ = std::fs::remove_dir_all(&venv);
            let reason = last_error_line_from(&log, offset).unwrap_or_else(|| format!("`{}` failed", cmd.display()));
            return Err(reason);
        }
    }

    if bin.exists() {
        Ok(bin)
    } else {
        Err(format!("install finished but {} is missing", bin.display()))
    }
}

/// `offline`: with the files on the disk, without asking Hugging Face about them.
pub(crate) fn start(bin: &Path, dir: &Path, port: u16, models: &str, offline: bool) -> Result<Child, String> {
    let log = log_file(&dir.join("laya.log"))?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let default_model = models.split(',').map(str::trim).find(|m| !m.is_empty()).unwrap_or("english");

    let mut cmd = Command::new(bin);
    cmd.env("LAYA_HOST", "127.0.0.1")
        .env("LAYA_PORT", port.to_string())
        .env("LAYA_MODELS", models)
        .env("LAYA_DEFAULT_MODEL", default_model)
        .env("LAYA_LOG_LEVEL", "warning")
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(err))
        .kill_on_drop(true);
    if std::env::var_os("HF_HOME").is_none() {
        cmd.env("HF_HOME", dir.join("hf"));
    }
    if offline {
        cmd.env("HF_HUB_OFFLINE", "1");
    }
    cmd.spawn().map_err(|e| e.to_string())
}

/// Where kwant's own Laya goes when another program (vLLM, by default) already has Laya's default
/// port: the same address on a free port. `None` keeps `url`: the port is free, Laya itself answers
/// there, or the person chose the address.
pub async fn free_url(url: &str) -> Option<String> {
    let port = local_port(url)?;
    if url != crate::config::DEFAULT_LAYA_URL || !taken_by_another(url, port).await {
        return None;
    }
    let free = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).ok()?.port();
    Some(format!("http://127.0.0.1:{free}"))
}

async fn taken_by_another(url: &str, port: u16) -> bool {
    tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() && !LayaRouter::new(url.into()).is_reachable().await
}

/// Port of a loopback URL (`http://127.0.0.1:8000`), or `None` for remote hosts.
pub fn local_port(url: &str) -> Option<u16> {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let authority = rest.split('/').next()?;
    let (host, port) = match authority.rfind(':').filter(|&i| !authority[i..].contains(']')) {
        Some(i) => (&authority[..i], authority[i + 1..].parse().ok()?),
        None => (authority, if url.starts_with("https") { 443 } else { 80 }),
    };
    matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "0.0.0.0").then_some(port)
}

/// Last line of a log that looks like an error, to show users why Laya is down.
pub fn last_error_line(log: &Path) -> Option<String> {
    last_error_line_from(log, 0)
}

/// Like [`last_error_line`], but only looks at bytes written after `offset`.
pub fn last_error_line_from(log: &Path, offset: u64) -> Option<String> {
    let bytes = std::fs::read(log).ok()?;
    let text = String::from_utf8_lossy(bytes.get(offset as usize..)?);
    let tail: Vec<&str> = text.lines().rev().take(200).collect();
    let line = tail
        .iter()
        .find(|l| {
            let l = l.trim_start();
            l.starts_with("ERROR") || l.contains("Error:") || l.contains("error:")
        })
        .or_else(|| tail.iter().find(|l| !l.trim().is_empty()))?;
    let line = line.trim();
    Some(if line.len() > 300 { format!("{}…", &line[..line.floor_char_boundary(300)]) } else { line.to_string() })
}

async fn wait_or_cancel(shutdown: &CancellationToken, wait: Duration) -> bool {
    tokio::select! {
        _ = shutdown.cancelled() => true,
        _ = tokio::time::sleep(wait) => false,
    }
}

fn log_file(path: &Path) -> Result<std::fs::File, String> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn venv_bin(venv: &Path, name: &str) -> PathBuf {
    if cfg!(windows) {
        venv.join("Scripts").join(format!("{name}.exe"))
    } else {
        venv.join("bin").join(name)
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::get, Json, Router};
    use serde_json::json;

    async fn health(body: serde_json::Value) -> (String, u16) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = Router::new().route("/health", get(move || async move { Json(body) }));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://127.0.0.1:{port}"), port)
    }

    #[tokio::test]
    async fn a_model_server_on_layas_port_is_not_laya() {
        // llama-server's own answer, and Laya 0.4.8's
        let (url, port) = health(json!({"status": "ok"})).await;
        assert!(!LayaRouter::new(url.clone()).is_reachable().await);
        assert!(taken_by_another(&url, port).await);
        let (url, port) = health(json!({"status": "ok", "loaded": ["english"], "device": "cpu"})).await;
        assert!(LayaRouter::new(url.clone()).is_reachable().await);
        assert!(!taken_by_another(&url, port).await);
        assert_eq!(free_url(&url).await, None, "an address the person chose stays");
    }

    #[test]
    fn the_note_fits_only_the_same_laya_with_the_same_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("laya");
        std::fs::create_dir_all(dir.join("hf")).unwrap();
        let own = venv_bin(&dir.join("venv"), "laya-serve");
        let with = |bin: &Path, set: &[(&str, &Path)]| {
            let set: Vec<(String, OsString)> = set.iter().map(|(k, v)| (k.to_string(), v.as_os_str().to_owned())).collect();
            Files::of(bin, &dir, "english", move |k| set.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()))
        };
        let plain = with(&own, &[]).unwrap();
        assert!(!plain.ready(), "nothing noted yet");
        plain.keep();
        assert!(with(&own, &[]).unwrap().ready());

        // Theirs wins, whatever it says
        for (k, v) in [("HF_HUB_OFFLINE", "0"), ("HF_HUB_OFFLINE", "1"), ("HF_HUB_OFFLINE", ""), ("TRANSFORMERS_OFFLINE", "0")] {
            assert!(with(&own, &[(k, Path::new(v))]).is_none(), "{k}={v}");
        }
        // Their own laya-serve may be another version
        assert!(with(&tmp.path().join("laya-serve"), &[]).is_none());
        // Another folder, also one that is there
        for k in ["HF_HOME", "HF_HUB_CACHE", "HUGGINGFACE_HUB_CACHE"] {
            assert!(!with(&own, &[(k, tmp.path())]).unwrap().ready(), "{k}");
        }
        assert!(with(&own, &[]).unwrap().ready(), "looking changes nothing");
        with(&own, &[]).unwrap().forget();
        assert!(!with(&own, &[]).unwrap().ready());
    }

    // ---- kwant starting Laya, with a stand-in for laya-serve ----
    #[cfg(unix)]
    struct Stand {
        tmp: tempfile::TempDir,
        router: LayaRouter,
    }

    #[cfg(unix)]
    impl Stand {
        /// `plan`: what each start of the stand-in does, in order: `up` or `fail`. Its `/health` is served
        /// from here and answers only while a start is up. So are questions: "Привіт" needs a file that only a
        /// start with the network can fetch, "broken" is always an error, "busy" is Laya with too many questions.
        async fn new(plan: &[&str]) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let bin = tmp.path().join("laya/venv/bin/laya-serve");
            std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
            let d = tmp.path().display();
            std::fs::write(tmp.path().join("plan"), plan.join("\n") + "\n").unwrap();
            let script = tmp.path().join("script");
            std::fs::write(
                &script,
                format!(
                    "#!/bin/sh\ncd '{d}'; mkdir -p \"$HF_HOME\"; echo \"${{HF_HUB_OFFLINE-asks}}\" >> starts\n\
                     n=$(wc -l < starts); [ \"$(sed -n ${{n}}p plan)\" = up ] || {{ echo 'Error: a file is missing' >&2; exit 1; }}\n\
                     : > up; while [ -e up ]; do sleep 0.1; done\n"
                ),
            )
            .unwrap();
            // `install`, not a write of our own: see tests/common/exe.rs on "Text file busy"
            assert!(std::process::Command::new("install").args(["-m", "755"]).args([&script, &bin]).status().unwrap().success());

            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let (up, starts) = (tmp.path().join("up"), tmp.path().join("starts"));
            let health = move || async move { Json(if up.exists() { json!({"loaded": ["english"]}) } else { json!({}) }) };
            use axum::{http::StatusCode, routing::post};
            let answer = move |Json(asked): Json<serde_json::Value>| async move {
                let offline = std::fs::read_to_string(starts).unwrap_or_default().lines().last() == Some("1");
                let prompt = &asked["state"]["prompt"];
                if prompt == "busy" { StatusCode::SERVICE_UNAVAILABLE } else if prompt == "broken" || (prompt == "Привіт" && offline) { StatusCode::INTERNAL_SERVER_ERROR } else { StatusCode::OK }
            };
            let app = Router::new().route("/health", get(health)).route("/v1/systemone", post(answer));
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            Self { tmp, router: LayaRouter::new(format!("http://127.0.0.1:{port}")) }
        }

        fn note(&self) -> PathBuf {
            self.tmp.path().join("laya/files-ready.json")
        }

        /// `HF_HUB_OFFLINE` of each start so far; `asks` when it wasn't set.
        fn starts(&self) -> Vec<String> {
            let all = std::fs::read_to_string(self.tmp.path().join("starts")).unwrap_or_default();
            all.lines().map(String::from).collect()
        }

        /// kwant starts, and runs until `done` or `secs` are over; then it is stopped. Every status it showed.
        async fn kwant(&self, models: &str, secs: u64, done: impl Fn(&Self) -> bool) -> Vec<(LayaState, String)> {
            self.router.set_status(LayaState::Unknown, "", false);
            let stop = CancellationToken::new();
            let opts = SidecarOptions { data_dir: self.tmp.path().into(), managed: true, models: models.into() };
            let run = spawn(self.router.clone(), opts, stop.clone());
            let (mut seen, from) = (Vec::new(), std::time::Instant::now());
            while from.elapsed() < Duration::from_secs(secs) && !done(self) {
                let now = self.router.status();
                if seen.last() != Some(&(now.state, now.detail.clone())) {
                    seen.push((now.state, now.detail));
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            stop.cancel();
            run.await.unwrap();
            let _ = std::fs::remove_file(self.tmp.path().join("up"));
            seen
        }

        /// A message that kwant asks Laya about; nobody waits for the answer.
        fn message(&self, prompt: &'static str) {
            let router = self.router.clone();
            tokio::spawn(async move { router.route_prompt(prompt, "").await.map(|_| ()) });
        }

        /// One start of kwant until Laya is online.
        async fn online(&self, models: &str) -> Vec<(LayaState, String)> {
            let seen = self.kwant(models, 20, |s| s.router.status().state == LayaState::Online).await;
            assert_eq!(self.router.status().state, LayaState::Online, "{seen:?}");
            seen
        }
    }

    #[cfg(unix)]
    fn says_download(seen: &[(LayaState, String)]) -> bool {
        seen.iter().any(|(_, detail)| detail.contains("420 MB"))
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn once_laya_was_online_the_next_start_asks_nobody() {
        let laya = Stand::new(&["up"; 2]).await;
        assert!(says_download(&laya.online("english").await));
        assert!(!says_download(&laya.online("english").await));
        assert_eq!(laya.starts(), ["asks", "1"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_start_from_the_disk_that_fails_goes_on_with_the_network_at_once() {
        let laya = Stand::new(&["up", "fail", "up", "up"]).await;
        laya.online("english").await;
        let from = std::time::Instant::now();
        let seen = laya.online("english").await;
        assert_eq!(laya.starts(), ["asks", "1", "asks"]);
        assert!(!seen.iter().any(|(state, _)| *state == LayaState::Failed), "{seen:?}");
        assert!(says_download(&seen));
        assert!(from.elapsed() < Duration::from_secs(5), "it waited");
        // Laya was online again, so the files are there again
        laya.online("english").await;
        assert_eq!(laya.starts()[3], "1");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_message_its_files_are_not_enough_for_starts_it_once_with_the_network() {
        let laya = Stand::new(&["up"; 4]).await;
        laya.online("english").await;
        let (step, last) = (std::cell::Cell::new(0), std::cell::Cell::new(std::time::Instant::now()));
        let seen = laya
            .kwant("english", 10, |s| {
                let online = s.router.status().state == LayaState::Online;
                match step.get() {
                    // Busy says nothing about the files: no start after it
                    0 if online => s.message("busy"),
                    1 if last.get().elapsed() > Duration::from_secs(1) => {
                        assert_eq!(s.starts(), ["asks", "1"]);
                        s.message("Привіт");
                    }
                    // With the network an error is only an error: no start after it either
                    2 if online && s.starts().len() == 3 => s.message("broken"),
                    3 => return last.get().elapsed() > Duration::from_secs(1),
                    _ => return false,
                }
                last.set(std::time::Instant::now());
                step.set(step.get() + 1);
                false
            })
            .await;
        assert_eq!(laya.starts(), ["asks", "1", "asks"]);
        assert_eq!(step.get(), 3, "{seen:?}");
        assert!(!seen.iter().any(|(state, _)| *state == LayaState::Failed), "{seen:?}");
        laya.online("english").await;
        assert_eq!(laya.starts()[3], "1");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn when_both_starts_fail_it_says_so_and_waits() {
        let laya = Stand::new(&["up", "fail", "fail", "up"]).await;
        laya.online("english").await;
        let seen = laya.kwant("english", 3, |_| false).await;
        assert_eq!(laya.starts(), ["asks", "1", "asks"], "one start with the network, then the usual wait");
        assert_eq!(seen.last().unwrap(), &(LayaState::Failed, "Error: a file is missing".into()));
        assert!(!laya.note().exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_laya_that_dies_later_starts_again_from_the_disk() {
        let laya = Stand::new(&["up"; 2]).await;
        let died = std::cell::Cell::new(false);
        laya.kwant("english", 20, |s| {
            if s.router.status().state == LayaState::Online && !died.replace(true) {
                std::fs::remove_file(s.tmp.path().join("up")).unwrap();
            }
            s.starts().len() == 2
        })
        .await;
        assert_eq!(laya.starts(), ["asks", "1"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn other_models_another_version_or_a_deleted_folder_start_as_the_first_time() {
        let laya = Stand::new(&["up"; 7]).await;
        laya.online("english").await;
        assert!(says_download(&laya.online("english,multilingual").await));
        laya.online("english,multilingual").await;
        assert_eq!(laya.starts(), ["asks", "asks", "1"], "other models");

        let note = std::fs::read_to_string(laya.note()).unwrap();
        assert!(note.contains(LAYA_PACKAGE), "{note}");
        std::fs::write(laya.note(), note.replace(LAYA_PACKAGE, "laya[serve]==0.4.7")).unwrap();
        assert!(says_download(&laya.online("english,multilingual").await));
        laya.online("english,multilingual").await;
        assert_eq!(laya.starts()[3..], ["asks", "1"], "another version");

        std::fs::remove_dir_all(laya.tmp.path().join("laya/hf")).unwrap();
        assert!(says_download(&laya.online("english,multilingual").await));
        laya.online("english,multilingual").await;
        assert_eq!(laya.starts()[5..], ["asks", "1"], "a deleted folder");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_download_that_broke_off_leaves_no_note() {
        let laya = Stand::new(&["fail", "up"]).await;
        laya.kwant("english", 20, |s| s.router.status().state == LayaState::Failed).await;
        assert!(!laya.note().exists());
        laya.online("english").await;
        assert_eq!(laya.starts(), ["asks", "asks"]);
    }
}
