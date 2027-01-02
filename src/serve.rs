//! `kwnt serve` as a library call: opens the database, starts the Laya sidecar and background
//! jobs, and serves the API and embedded UI until `shutdown` resolves. The CLI and the Mac app
//! (apps/mac) both start kwant through [`run`], so they behave the same.

use crate::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    router::{
        sidecar::{self, SidecarOptions},
        LayaRouter,
    },
    server::{create_router, AppState},
    tools::ToolRunner,
};
use std::future::Future;
use std::sync::OnceLock;
use tokio_util::sync::CancellationToken;

pub type ServeError = Box<dyn std::error::Error + Send + Sync>;

static PUBLIC_BIND: OnceLock<Option<String>> = OnceLock::new();

/// `kwnt serve --host`, when given: with a domain it also picks where 443 and 80 listen (else
/// every address). Only the CLI sets it; `KWNT_HOST` alone keeps those on every address.
pub fn set_public_bind(host: Option<String>) {
    let _ = PUBLIC_BIND.set(host);
}

/// A kwnt that has started: what [`run`] serves, and what it tidies up at the end.
struct Up {
    this_run: crate::last_run::ThisRun,
    listener: tokio::net::TcpListener,
    app: axum::Router,
    sidecar: tokio::task::JoinHandle<()>,
    browser: std::sync::Arc<crate::sandbox::service::BrowserService>,
    pocket: std::sync::Arc<crate::pocket::Hub>,
}

/// Everything before the first page is answered. Its background jobs end with `cancel`.
async fn start(mut config: Config, cancel: CancellationToken) -> Result<Up, ServeError> {
    #[cfg(windows)]
    {
        // Keys, tokens and logins live here: this user and SYSTEM only, before anything is in it
        let _ = std::fs::create_dir_all(&config.data_dir);
        crate::fsx::restrict_to_user(&config.data_dir);
    }
    // Claude turns on a Mac deny this folder's secrets to the bot's tools: name the one in use
    crate::drivers::mac_local::set_data_dir(&config.data_dir);
    // --domain (cb6): checked and 80/443 bound before anything starts, so a typo or a refused
    // port stops kwant with one plain line
    let public = match config.domain.as_deref() {
        None => None,
        Some(domain) => {
            let bind = PUBLIC_BIND.get().cloned().flatten();
            let opts = crate::https::Options::from_env(domain, bind).map_err(crate::https::StartError)?;
            let listeners = crate::https::bind_public(&opts).await?;
            config.domain = Some(opts.domain.clone());
            Some((opts, listeners))
        }
    };
    let db = Database::init(&config.data_dir).await?;
    restrict_data_dir(&config.data_dir);
    let this_run = crate::last_run::ThisRun::begin(&config.data_dir, crate::last_run::Seen::now());
    let tools = ToolRunner::new(config.data_dir.join("workspace"));
    let broker = PermissionBroker::new();
    if config.laya_managed {
        if let Some(url) = sidecar::free_url(&config.laya_url).await {
            tracing::warn!(taken = %config.laya_url, %url, "another program has Laya's port; kwant's Laya uses a free one");
            config.laya_url = url;
        }
    }
    let router = LayaRouter::new(config.laya_url.clone());
    let sidecar = sidecar::spawn(
        router.clone(),
        SidecarOptions {
            data_dir: config.data_dir.clone(),
            managed: config.laya_managed,
            models: config.laya_models.clone(),
        },
        cancel.clone(),
    );
    if config.laya_managed {
        println!(
            "🔮 Laya router at {} (managed; logs in {})",
            router.base_url,
            config.data_dir.join("laya").display()
        );
    } else {
        println!("🔮 Laya router at {} (external)", router.base_url);
    }

    let mut state = AppState::new(config.clone(), db, tools, broker, router);
    state.memory_ran_out = this_run.before == Some(crate::last_run::End::MemoryRanOut);
    this_run.keep_up(cancel.clone());
    // kwant Cloud AI4: a hosted kwant's every space has its "kwant AI" account before any turn
    crate::server::hosted_ai::seed(&state).await;
    // And a kwant that left Cloud keeps none of them
    crate::server::hosted_ai::remove_left_over(&state).await;
    let kept = state.broker.load_saved().await;
    if kept > 0 {
        tracing::info!(count = kept, "kept the \"always allow\" answers from before the restart");
    }
    // Saved passwords left in a bot's folder by older versions move into the vault
    crate::server::passwords::migrate_all(&state).await;
    crate::server::passwords::warn_if_exposed(&state).await;
    // Before anything can start a turn: cards the last run waited on stay answerable, and the
    // chats say which replies it cut off
    crate::server::mcp_runtime::keep_cards_after_restart(&state).await;
    // KWNT_SCHEDULER=off: a copy of a kwant that may still run (a restored snapshot). It starts
    // nothing by itself, and leaves alone what the original may be using. docs/llm-profiles.md,
    // "Back up and restore", lists what is off
    let acts = !crate::server::scheduler::off();
    let mut left = None;
    if acts {
        match this_run.before {
            Some(crate::last_run::End::MemoryRanOut) => tracing::warn!("the last run was cut off, probably because the computer ran out of memory"),
            Some(crate::last_run::End::CutOff) => tracing::warn!("the last run was cut off: it was killed, it crashed or the computer went down"),
            _ => {}
        }
        // Before anything can hand out work: the scheduler starts these again while the page is already
        // open, and would take a hand-off this run started for one the last run left
        left = state.db.left_open_delegations().await.ok();
        resume_after_restart(&state).await;
    } else {
        println!("⏸ KWNT_SCHEDULER=off: kwant starts nothing by itself (no routines, notifications, Telegram or email); your own chats work");
    }
    crate::server::scheduler::spawn_background(state.clone(), left, cancel.clone());
    // Show it once: stop recordings a restart cut off, then purge steps and expire recordings
    crate::server::show_once::spawn_sweeper(state.clone(), cancel.clone());
    // pa12 DS8: before any check can start, a version a restart cut off mid-check becomes failed
    crate::pocket::made::versions::fail_interrupted(&state).await;
    // pa3b: the Quizmaster opens, moves and closes pockets through the core (every use checks the switch)
    crate::server::quizmaster_tools::register_pocket_core(std::sync::Arc::new(crate::server::quizmaster_live::CoreAdapter));
    if acts {
        spawn_own_jobs(&state, &cancel);
    }
    // Off the desktop app: look for a newer release, so Settings can say "latest" or how to update
    crate::app_update::start_release_check(state.app_update.clone());
    // browser containers left by this or another kwant: remove orphans, stop idle ones
    let browser = state.browser_service.clone();
    browser.clone().spawn_reaper(cancel.clone());
    // Claude's VM containers: remove ones a previous run left, then idle ones (Linux only)
    if crate::sandbox::agent_vm::supported_os().is_ok() {
        state.agent_vm.start_reaper();
    }
    let api_token = state.api_token.clone();
    let pocket = state.pocket.clone();
    let db = state.db.clone();
    let app = create_router(state);

    let addr = format!("{}:{}", config.host, config.port);
    crate::mcp::shell_risk::set_serve_port(config.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    // Suggested tools whose install the last stop cut off. Only here, with the port taken and nothing served yet: a
    // second `kwnt serve` ends on the line above, so it can't remove a tool the running one is just installing
    match db.clear_unfinished_mcp_installs().await {
        Ok(0) => {}
        Ok(count) => tracing::info!(count, "a suggested tool's install was cut off when kwant stopped; it can be installed again"),
        Err(e) => tracing::warn!(error = %e, "couldn't tidy up after a suggested tool's install that was cut off"),
    }

    tracing::info!(
        host = %config.host,
        port = config.port,
        data_dir = %config.data_dir.display(),
        laya_url = %config.laya_url,
        "Starting Kwant..."
    );
    let public_origin = public.as_ref().map(|(opts, _)| opts.origin());
    match &public_origin {
        None => println!(
            "⚡ kwant: your team of super-intelligent bots, listening at http://{}",
            addr
        ),
        Some(origin) => println!(
            "⚡ kwant: your team of super-intelligent bots, listening at {origin} (and http://{addr} on this machine)"
        ),
    }
    if let Some((opts, listeners)) = public {
        crate::https::start(opts, listeners, &config.data_dir, app.clone(), cancel.clone())?;
    }
    // stdout only: a one-time link, never the API token. With a domain kwant is reachable from
    // anywhere, so the link is printed whatever --host is.
    let link_bind = if public_origin.is_some() { "0.0.0.0" } else { config.host.as_str() };
    if crate::server::auth::startup_link_needed(link_bind, api_token.require) {
        let code = api_token.signin.create_link(crate::server::signin::LINK_TTL);
        let link = crate::server::auth::one_time_link(&config.host, config.port, api_token.public_base(), &code);
        for line in crate::server::auth::one_time_notice(&link, true) {
            println!("{line}");
        }
    }

    Ok(Up { this_run, listener, app, sidecar, browser, pocket })
}

/// Runs the server on `config.host:config.port` until `shutdown` resolves, then stops the
/// background jobs, stops kwant's browser container and gives the Laya sidecar up to 5 s to exit.
/// Told to stop while it still starts, it leaves the rest of the start undone.
pub async fn run(config: Config, shutdown: impl Future<Output = ()>) -> Result<(), ServeError> {
    tokio::pin!(shutdown);
    let cancel = CancellationToken::new();
    let up = tokio::select! {
        // Asked first, so the signal is listened for before anything starts: one nobody listens for
        // ends kwnt on the spot, and the next start would take that for a kill
        biased;
        _ = &mut shutdown => None,
        up = start(config, cancel.clone()) => Some(up?),
    };
    let Some(Up { this_run, listener, app, sidecar, browser, pocket }) = up else {
        // The start that was left let go of its `ThisRun`, and that noted the end
        println!("Shutting down…");
        cancel.cancel();
        return Ok(());
    };
    let app = app.into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::select! {
        res = axum::serve(listener, app) => res?,
        _ = shutdown => {
            // First of all: Docker ends kwnt 10 s from now, tidied up or not
            this_run.ends();
            println!("Shutting down…");
        }
    }
    cancel.cancel();
    // A quick tunnel never outlives kwant (and a restart never brings it back)
    pocket.tunnel.stop_all();
    pocket.awake.set(false);
    browser.shutdown().await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), sidecar).await;
    Ok(())
}

/// What the last run left unfinished. Not with KWNT_SCHEDULER=off: the original finishes its own.
async fn resume_after_restart(state: &AppState) {
    // Chats archived while nothing could stop their work (the upgrade, or a crash) go quiet first
    crate::server::channel_archive::settle(state).await;
    crate::server::routes::interrupt_running_turns(state).await;
    // Cards that ran out of time while kwant was down tell their chat (0.9.5)
    crate::server::mcp_runtime::expire_unanswered(state).await;
    // signin-clears-siblings 3: sign-in asks an older kwant left open after the same sign-in was
    // done in their browser close, with why
    let healed = crate::server::human_steps::heal_left_behind_sign_ins(state).await;
    if healed > 0 {
        tracing::info!(count = healed, "closed sign-in steps left open after the same sign-in was done");
    }
    // Audits that were waiting their turn when kwant stopped run now (the cut-off ones ended)
    crate::server::missions::auditor::resume_after_restart(state).await;
    crate::server::missions::watch::resume_after_restart(state).await;
    crate::server::missions::verifier::resume_after_restart(state).await;
    crate::server::missions::foundry::resume_after_restart(state).await;
    // Away P1b: a move this kwant was running when it stopped lifts its hold before routines run
    crate::server::space_move_relay::recover_after_restart(state).await;
}

/// The jobs outside [`spawn_background`](crate::server::scheduler::spawn_background) that act
/// without anyone asking. Not with KWNT_SCHEDULER=off: they make bots, open ports, refresh
/// logins, or tidy containers and browser pages the original may be using.
fn spawn_own_jobs(state: &AppState, cancel: &CancellationToken) {
    // kg4: Pip, the kwant guide, is made once per space when its first AI account works (or on upgrade)
    crate::server::guide::spawn_sweep(state.clone(), cancel.clone());
    // Pocket apps (pa1): the guest listener, expiry sweeper and kit timers, only while switched on
    crate::pocket::listener::spawn(state.clone(), cancel.clone());
    crate::server::engine_routes::spawn_startup_check(state.clone());
    crate::server::parallel_routes::spawn_startup_sweep(state.clone());
    crate::server::app_update_routes::spawn_notifier(state.clone());
    // each job's own browser page: closed once idle past its limit (never one a step holds)
    crate::server::browser_pages::spawn_sweeper(state.clone(), cancel.clone());
    // an external sidecar's CDP pages left by an earlier kwant process (no-op otherwise): close
    // them once now, the idle sweep repeats this (browser-outage-self-heals)
    let orphans = state.browser_service.clone();
    tokio::spawn(async move {
        let closed = orphans.close_orphans().await;
        if closed > 0 { tracing::info!("browser: closed {closed} orphan browser page(s) left by an earlier kwant"); }
    });
}

/// The data dir holds the database (keys, MCP tokens) and profile logins: owner only.
fn restrict_data_dir(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        for name in ["kwnt.db", "kwnt.db-wal", "kwnt.db-shm"] {
            let path = dir.join(name);
            if path.exists() {
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}
