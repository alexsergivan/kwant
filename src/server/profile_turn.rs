//! Which profile a kwant turn runs on, the driver for it, and the chat notices when a turn
//! moves to another profile or every profile is out.

use super::AppState;
use crate::db::models::LlmProfile;
use crate::db::spaces::SpaceId;
use crate::drivers::engines::{EngineAccount, EngineId, EngineReport, EngineStatus, ModelWish, Tier};
use crate::drivers::{find_cli_binary, ApiDriver, CliDriver, Driver};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use crate::profiles::{
    failover_order, global_order, preference_order, Availability, Engine, FailClass, GlobalPlan,
    OrderRules, ProfileStatus, ProviderFailure, SignInBar,
};

/// The space's profiles and what decides whether each can take a turn now, from the db and the
/// cached sign-in checks (never waits on a check). `None` when the db can't be read.
async fn accounts(state: &AppState, space: &SpaceId) -> Option<(Vec<LlmProfile>, Availability)> {
    let db = &state.db;
    let (Ok(profiles), Ok(states), Ok(with_key)) = (
        db.list_profiles(space).await,
        db.list_profile_states().await,
        db.profile_ids_with_key().await,
    ) else {
        return None;
    };
    // Unread, no Custom API account counts as missing its key: each is still tried
    let endpoints = db.list_profile_endpoints().await.unwrap_or_default();
    let needs_key = endpoints.into_iter().filter(|(_, e)| crate::drivers::custom::needs_key(&e.base_url)).map(|(id, _)| id).collect();
    let avail = Availability {
        states,
        with_key,
        needs_key,
        signed_out: state.profiles.signed_out(),
        signed_in: state.profiles.signed_in(),
    };
    Some((profiles, avail))
}

/// Which accounts "Used by" passes over for a bot on automatic, and which it may name instead.
pub(super) struct Starts {
    /// Can't run without a key, have none, and aren't out of usage: those still show their limit.
    pub keyless: HashSet<String>,
    /// Nothing but a usage limit keeps a turn from running there.
    pub ready: HashSet<String>,
}

/// [`Starts`] of `profiles`, judged by what turns go by. `None` when the db can't be read.
pub(super) async fn starts(state: &AppState, space: &SpaceId, profiles: &[LlmProfile]) -> Option<Starts> {
    let (_, avail) = accounts(state, space).await?;
    let now = chrono::Utc::now();
    let last = |p: &LlmProfile| avail.states.get(&p.id);
    let lacks_key = |p: &LlmProfile| p.kind == "api_key" && !avail.with_key.contains(&p.id);
    let limited = |p: &LlmProfile| last(p).and_then(|s| s.limited_until).is_some_and(|t| t > now);
    let refused = |p: &LlmProfile| last(p).is_some_and(|s| s.last_error.as_deref() == Some("auth"));
    let runs = |p: &LlmProfile| {
        let Some((cli, api)) = Engine::parse(&p.engine).map(EngineId::of_family) else { return false };
        let ready = |e: EngineId| state.engines.status(e) == EngineStatus::Ready;
        match p.kind.as_str() {
            // This machine is judged by its engine check, as in `plan_global`
            "system" => ready(cli) || ready(api) || state.engines.quota_until(cli).is_some(),
            "cli_home" => !avail.signed_out.contains(&p.id) && state.engines.status(cli) != EngineStatus::NotInstalled,
            _ => !avail.signed_out.contains(&p.id),
        }
    };
    let ids = |keep: &dyn Fn(&LlmProfile) -> bool| profiles.iter().filter(|p| keep(p)).map(|p| p.id.clone()).collect();
    Some(Starts {
        keyless: ids(&|p| lacks_key(p) && !limited(p)),
        ready: ids(&|p| !lacks_key(p) && !refused(p) && profile_engine_on(state, p) && runs(p)),
    })
}

/// Profiles of the kwant's space to try for a turn on `engine`, in order. Empty when the model
/// has no profiles (e.g. Ollama) or the engine has none enabled: the turn then runs on the
/// host, unless [`host_off`] says This machine is off in that space.
pub async fn plan(state: &AppState, engine: Option<Engine>, kwant_id: &str) -> Vec<LlmProfile> {
    let Some(engine) = engine else {
        return Vec::new();
    };
    let Ok(Some(space)) = state.db.space_of_kwant(kwant_id).await else {
        return Vec::new();
    };
    let (Some((profiles, avail)), Ok(binding)) =
        (accounts(state, &space).await, state.db.get_kwant_binding(kwant_id).await)
    else {
        return Vec::new();
    };
    let (bound, failover) = binding.unwrap_or((None, true));
    failover_order(
        &profiles,
        engine,
        bound.as_deref(),
        failover,
        &avail,
        chrono::Utc::now(),
    )
    .into_iter()
    .filter(|p| profile_engine_on(state, p))
    .collect()
}

/// What a turn of a bot on `engine` may try across all the space's accounts, in order (see
/// [`crate::profiles::global_order`]). A bot on a model without accounts (Ollama) just runs.
pub async fn plan_global(state: &AppState, engine: Option<Engine>, kwant_id: &str) -> GlobalPlan {
    plan_global_with(state, engine, kwant_id, false).await
}

/// Every account of the space that could run a no-tools turn of a bot on `engine` now, in the
/// Accounts list order, whatever the bot's binding and failover setting: the other rungs of that
/// turn's ladder (see [`crate::profiles::no_tools`]). These are kwant's own turns (a review, a
/// card), never the person's chat, so a bot kept on one account still gets its checks run.
pub async fn plan_no_tools(state: &AppState, engine: Option<Engine>, kwant_id: &str) -> Vec<Option<LlmProfile>> {
    plan_global_with(state, engine, kwant_id, true).await.attempts
}

async fn plan_global_with(state: &AppState, engine: Option<Engine>, kwant_id: &str, every_account: bool) -> GlobalPlan {
    let Some(engine) = engine else {
        return GlobalPlan { attempts: vec![None], ..Default::default() };
    };
    let Ok(Some(space)) = state.db.space_of_kwant(kwant_id).await else {
        return GlobalPlan { attempts: vec![None], ..Default::default() };
    };
    let host_off = host_off(state, &space).await.contains(&engine);
    let (Some((mut profiles, mut avail)), Ok(binding)) =
        (accounts(state, &space).await, state.db.get_kwant_binding(kwant_id).await)
    else {
        return GlobalPlan { attempts: if host_off { Vec::new() } else { vec![None] }, ..Default::default() };
    };
    super::hosted_ai::only_hosted(state, &mut profiles);
    let (bound, failover) = if every_account { (None, true) } else { binding.unwrap_or((None, true)) };
    let reports = state.engines.snapshot();
    // Another engine's own login (This machine) only counts when that CLI is ready here
    let host_ready = |family: Engine| {
        let (cli, _) = EngineId::of_family(family);
        // An engine out of usage until a known time is limited, not unready: its account stays
        // in the plan and its own limited-until time decides when it is tried again
        state.engines.quota_until(cli).is_some()
            || reports.iter().any(|r| r.id == cli && r.enabled && r.status == EngineStatus::Ready)
    };
    // The host's own login is judged by its engine check (ready here), not by an account probe
    // that may predate it: a "This machine" account never counts as signed out then
    for p in profiles.iter().filter(|p| p.kind == "system") {
        if Engine::parse(&p.engine).is_some_and(host_ready) {
            avail.signed_out.remove(&p.id);
        }
    }
    // An engine the person switched off, or that isn't installed, is a setup matter, not an
    // outage: a bot on it is told so rather than answered on another engine
    let own_engine_off = {
        let (cli, _) = EngineId::of_family(engine);
        reports.iter().any(|r| r.id == cli && (!r.enabled || r.status == EngineStatus::NotInstalled))
    };
    let eligible = |p: &LlmProfile| {
        profile_engine_on(state, p)
            && (!own_engine_off || Engine::parse(&p.engine) == Some(engine))
            && (p.kind != "system" || Engine::parse(&p.engine).is_some_and(|f| f == engine || host_ready(f)))
    };
    global_order(
        &profiles,
        engine,
        bound.as_deref(),
        failover,
        &avail,
        chrono::Utc::now(),
        &OrderRules { host_head: !host_off, eligible: &eligible },
    )
}

/// Engines whose every enabled account of `space` is known to be out right now (out of usage,
/// signed out, no key): Laya never routes a message to one of them. An engine with no account
/// rows is not listed; the host's own login is judged by its engine check instead.
pub async fn unusable_engines(state: &AppState, space: &SpaceId) -> HashSet<Engine> {
    let Some((profiles, avail)) = accounts(state, space).await else {
        return HashSet::new();
    };
    let now = chrono::Utc::now();
    [Engine::Claude, Engine::Codex, Engine::Grok, Engine::Custom, Engine::Mistral]
        .into_iter()
        .filter(|f| {
            let mine: Vec<&LlmProfile> = profiles
                .iter()
                .filter(|p| p.enabled && Engine::parse(&p.engine) == Some(*f) && profile_engine_on(state, p))
                .collect();
            !mine.is_empty() && mine.iter().all(|p| !avail.usable(p, now))
        })
        .collect()
}

/// Why a turn that only Claude or Codex may run (a project map drawing, a ticket's brief) was left
/// with neither: the notice naming the account its bot would have used, out of usage until a known
/// time or refused as signed out or with a bad key. The bot's own account comes first, then the
/// Accounts list order. `pin`: the engine the turn is held to, if any; a bot kept on one account is
/// told about no other. `None` when no account is the reason: the bot is on another engine, one of
/// these accounts works, or none ever did.
pub async fn brief_account_out(state: &AppState, bot: &crate::db::models::Kwant, pin: &str) -> Option<String> {
    use crate::server::dev::tickets::brief_engine;
    let pinned = match crate::router::parse_pin(pin).family {
        Some(f) => Some(Engine::parse(&f).filter(|e| brief_engine(*e))?),
        None => None,
    };
    let space = state.db.space_of_kwant(&bot.id).await.ok()??;
    let (profiles, avail) = accounts(state, &space).await?;
    let (bound, failover) = state.db.get_kwant_binding(&bot.id).await.ok()?.unwrap_or((None, true));
    let with_key = super::profile_routes::keyed_ids(state, &profiles).await;
    let ready = |e: EngineId| state.engines.status(e) == EngineStatus::Ready;
    let now = chrono::Utc::now();
    let limited = |p: &LlmProfile| avail.states.get(&p.id).and_then(|s| s.limited_until).filter(|t| *t > now);
    let refused = |p: &LlmProfile| avail.states.get(&p.id).is_some_and(|s| s.last_error.as_deref() == Some("auth"));
    // Each with whether it runs on a key, and whether it works now. An engine turned off or not
    // installed is a setup matter, as in [`lost_sign_in`]
    let mut mine: Vec<(&LlmProfile, bool, bool)> = Vec::new();
    for p in profiles.iter().filter(|p| p.enabled) {
        let Some(family) = Engine::parse(&p.engine).filter(|e| brief_engine(*e) && pinned.is_none_or(|f| f == *e)) else { continue };
        let (cli, api) = EngineId::of_family(family);
        let keyed = p.kind == "api_key" || with_key.contains(&p.id);
        let gone = !keyed && state.engines.status(cli) == EngineStatus::NotInstalled;
        if gone || !state.engines.is_enabled(if keyed { api } else { cli }) {
            continue;
        }
        // This machine is judged by its engine check, a key by its last answer
        let works = match p.kind.as_str() {
            "system" => limited(p).is_none() && (ready(cli) || ready(api)),
            kind => avail.usable(p, now) && !(kind == "api_key" && refused(p)),
        };
        mine.push((p, keyed, works));
    }
    let other = |p: &LlmProfile| bound.as_deref() != Some(p.id.as_str());
    mine.sort_by(|(a, ..), (b, ..)| (other(a), a.priority, a.created_at, &a.id).cmp(&(other(b), b.priority, b.created_at, &b.id)));
    if !failover {
        // Kept on one account: only that one. Else a turn uses the first of whichever engine it gets
        let mut seen = HashSet::new();
        mine.retain(|(p, ..)| if bound.is_some() { !other(p) } else { seen.insert(p.engine.as_str()) });
    }
    if mine.iter().any(|(.., works)| *works) {
        return None;
    }
    let refusals = state.db.refused_sign_ins().await.unwrap_or_default();
    for (p, keyed, _) in mine {
        // This machine is one login for every space: out of usage in one, it is out here too
        let host_limit = || {
            let (cli, api) = EngineId::of_family(Engine::parse(&p.engine)?);
            state.engines.quota_until(if keyed { api } else { cli }).filter(|_| p.kind == "system")
        };
        if let Some(until) = limited(p).or_else(host_limit) {
            let failure = ProviderFailure { class: FailClass::Quota, retry_at: Some(until), detail: String::new() };
            return Some(give_up_notice(&bot.name, p, &failure, 1, &crate::zombie::settings::local_tz(&state.db).await));
        }
        if sign_in_lost(state, p, keyed, &refusals, true).await.is_some() {
            return Some(signed_out_notice(&bot.name, p, keyed).0);
        }
    }
    None
}

/// Engines whose This machine profile is off in `space`. A turn on one of them never falls back
/// to the host's own login or Settings key there; it needs one of the space's own accounts.
pub async fn host_off(state: &AppState, space: &SpaceId) -> HashSet<Engine> {
    let Ok(profiles) = state.db.list_profiles(space).await else {
        return HashSet::new();
    };
    profiles
        .iter()
        .filter(|p| p.kind == "system" && !p.enabled)
        .filter_map(|p| Engine::parse(&p.engine))
        .collect()
}

/// The engine a profile's turns run on: its family's API for a key, else its CLI. The system
/// profile runs on whichever host engine routing picks, so it has none of its own.
pub fn profile_engine(p: &LlmProfile) -> Option<EngineId> {
    let family = Engine::parse(&p.engine)?;
    let (cli, api) = EngineId::of_family(family);
    match p.kind.as_str() {
        "system" => None,
        "api_key" => Some(api),
        _ => Some(cli),
    }
}

/// The account a turn on `engine` runs on, for Details' "Ran on …" and the server log: the profile's name,
/// else "This machine" for a CLI's own login. API keys from Settings and Ollama have none.
pub fn account_name(profile: Option<&LlmProfile>, engine: EngineId) -> Option<String> {
    match profile {
        Some(p) => Some(p.name.clone()),
        None => (engine.kind() == crate::drivers::engines::EngineKind::Cli).then(|| "This machine".into()),
    }
}

/// An engine turned off in Settings is off for every account on it too.
fn profile_engine_on(state: &AppState, p: &LlmProfile) -> bool {
    profile_engine(p).is_none_or(|e| state.engines.is_enabled(e))
}

/// Tells `driver` the bot's own model, on an account whose models the server has no list of: the one it names, or
/// after a move to another engine (`named` is `None`) that model's `tier`. Out of line: the turn loop's frame is
/// near the debug stack's limit.
#[inline(never)]
pub fn wish_model(driver: &mut dyn Driver, named: Option<&str>, tier: Tier) {
    driver.wish_model(match named {
        Some(name) => ModelWish::Named(name.to_string()),
        None => ModelWish::Tier(tier),
    });
}

/// The driver for one attempt, and the engine it runs on when it's the host's own (no profile
/// or the system profile; see [`crate::drivers::resolve_driver_for_model`]). `Err` when that engine can't run.
pub async fn driver_for(
    state: &AppState,
    profile: Option<&LlmProfile>,
    target_model: &str,
    configured_key: Option<String>,
    endpoint: Option<String>,
) -> Result<(Box<dyn Driver>, Option<EngineId>), String> {
    let Some(p) = profile.filter(|p| p.kind != "system") else {
        // This computer's Claude sign-in runs isolated too; its API key never does
        let isolation = isolation_for(state, Engine::Claude, None).await;
        return crate::drivers::resolve_driver_isolated(target_model, configured_key, endpoint, &state.engines, isolation)
            .map(|(d, e)| (d, Some(e)));
    };
    let engine = Engine::parse(&p.engine).unwrap_or(Engine::Claude);
    if p.kind == "custom_api" {
        let (endpoint, key) = custom_endpoint(state, p).await?;
        let protocol = crate::drivers::custom::Protocol::parse(&endpoint.protocol)
            .ok_or_else(|| format!("Custom API account \"{}\" has an unknown protocol", p.name))?;
        let chat = crate::drivers::custom::chat_url(&endpoint.base_url, protocol);
        let driver = ApiDriver::for_custom(key, chat, endpoint.base_url).hosted_ai(super::hosted_ai::is_hosted_account(state, p));
        return Ok((Box::new(driver), None));
    }
    if p.kind == "api_key" {
        let key = state
            .db
            .get_profile_key(&p.id)
            .await
            .ok()
            .flatten()
            .map(|k| k.0);
        return Ok((Box::new(ApiDriver::for_profile(key)), None));
    }
    let home = state.profiles.home_of(p).unwrap_or_default();
    let isolation = isolation_for(state, engine, Some(home.clone())).await;
    Ok((
        Box::new(
            CliDriver::new(
                find_cli_binary(engine.as_str()),
                Some(engine.as_str().into()),
            )
            .with_profile_home(engine, home)
            .with_account(p.name.clone())
            .with_isolation(isolation),
        ),
        None,
    ))
}

/// Whether the driver [`driver_for`] gives for these has no shell or file tools of its own (an API
/// engine, #715): what the turn's attempt loop asks the driver, known before the prompt is written.
/// `false` when no driver can run it.
pub async fn needs_folder_tools(
    state: &AppState,
    profile: Option<&LlmProfile>,
    target_model: &str,
    configured_key: Option<String>,
    endpoint: Option<String>,
) -> bool {
    driver_for(state, profile, target_model, configured_key, endpoint)
        .await
        .is_ok_and(|(d, _)| d.needs_folder_tools())
}

/// Whether Claude sign-in turns run in the bot's agent container, on its own Claude Code
/// ([`crate::sandbox::agent_vm::CLAUDE_VERSION`]) and not this computer's: "Run Claude inside the
/// VM" is on, the computer is in vm mode and this OS has isolation (D1: outside vm mode the switch
/// does nothing).
pub async fn claude_runs_in_vm(state: &AppState) -> bool {
    crate::sandbox::agent_vm::supported_os().is_ok()
        && super::computer::isolate_claude_setting(state).await
        && super::computer::current_mode(state).await == crate::sandbox::computer::ComputerMode::Vm
}

/// Set when a Claude sign-in turn runs in the bot's agent container ([`claude_runs_in_vm`]).
/// API-key and Custom accounts never get here.
pub async fn isolation_for(
    state: &AppState,
    engine: Engine,
    profile_home: Option<std::path::PathBuf>,
) -> Option<crate::drivers::cli::Isolation> {
    if engine != Engine::Claude || !claude_runs_in_vm(state).await {
        return None;
    }
    Some(crate::drivers::cli::Isolation {
        vm: state.agent_vm.clone(),
        profile_home,
        kwnt_origin: super::mcp_runtime::local_base_url(state),
    })
}

/// A Custom API account's server and key. `Err` when its server was never saved.
pub async fn custom_endpoint(
    state: &AppState,
    p: &LlmProfile,
) -> Result<(crate::db::custom_api::ProfileEndpoint, Option<String>), String> {
    let endpoint = state
        .db
        .get_profile_endpoint(&p.id)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| format!("Custom API account \"{}\" has no server set", p.name))?;
    let key = state.db.get_profile_key(&p.id).await.ok().flatten().map(|k| k.0);
    Ok((endpoint, key))
}

/// Checks a Custom API account against its server (GET {base}/models) and caches the result.
/// Reuses a fresh check unless `force`, and the last one while the account's key can't be read.
pub async fn refresh_custom(
    state: &AppState,
    p: &LlmProfile,
    force: bool,
) -> Option<crate::drivers::custom::CustomCheck> {
    use crate::drivers::custom::{check, CheckStatus, CustomCheck, Protocol};
    if p.kind != "custom_api" {
        return None;
    }
    if !force {
        if let Some(c) = state.profiles.custom_check(&p.id) {
            return Some(c);
        }
    }
    // Asking without the key it has would keep a refusal that isn't one
    if state.db.get_profile_key(&p.id).await.is_err() {
        return state.profiles.last_custom_check(&p.id);
    }
    let result = match custom_endpoint(state, p).await {
        Ok((endpoint, key)) => match Protocol::parse(&endpoint.protocol) {
            Some(proto) => check(proto, &endpoint.base_url, key.as_deref(), endpoint.model.as_deref()).await,
            None => CustomCheck::new(CheckStatus::Error, "Unknown protocol", Vec::new()),
        },
        Err(e) => CustomCheck::new(CheckStatus::Error, e, Vec::new()),
    };
    state.profiles.set_custom(&p.id, result.clone());
    Some(result)
}

/// The model a turn on a Custom API account runs: the bot's pinned model as is (the server
/// knows its own ids best), else the account's own model, else the one its server lists for the
/// tier. `None` when none is known; the driver then says so.
pub async fn custom_model(
    state: &AppState,
    p: &LlmProfile,
    pinned: Option<&str>,
    tier: crate::drivers::engines::Tier,
) -> Option<crate::drivers::engines::ModelChoice> {
    use crate::drivers::engines::{choose_model, ModelChoice};
    let named = |id: &str| ModelChoice {
        id: id.to_string(),
        label: id.to_string(),
        tier: crate::drivers::engines::tier_from_name(id),
    };
    if let Some(pin) = pinned.map(str::trim).filter(|m| !m.is_empty()) {
        return Some(named(pin));
    }
    let stored = state.db.get_profile_endpoint(&p.id).await.ok().flatten().and_then(|e| e.model);
    if let Some(m) = stored {
        return Some(named(&m));
    }
    let models = refresh_custom(state, p, false).await.map(|c| c.models).unwrap_or_default();
    choose_model(&models, None, tier)
}

/// `family`'s own accounts (not the system profile) that pass `bar` and whose engine is on,
/// in the order failover prefers them. The one rule for "this account can take a turn".
fn own_accounts<'a>(
    state: &AppState,
    profiles: &'a [LlmProfile],
    family: Engine,
    avail: &Availability,
    bar: SignInBar,
) -> Vec<&'a LlmProfile> {
    let now = chrono::Utc::now();
    preference_order(profiles, family, None)
        .into_iter()
        .filter(|p| p.kind != "system" && avail.admits(p, now, bar))
        .filter(|p| profile_engine_on(state, p))
        .collect()
}

/// Engines with an enabled account of their own (not the system profile) that failover
/// would use: these engines can run even when the host's own CLI or key can't. Routing keeps
/// the lenient bar (an unchecked profile counts) so turns right after startup, before any
/// sign-in check, still reach a profile that is in fact signed in.
pub async fn profile_engines(state: &AppState, space: &SpaceId) -> HashSet<Engine> {
    engines_with_accounts(state, space, true).await
}

/// [`profile_engines`]. `refused_keys`: an account whose key was refused ([`key_refused`]) counts too.
async fn engines_with_accounts(state: &AppState, space: &SpaceId, refused_keys: bool) -> HashSet<Engine> {
    let Some((profiles, avail)) = accounts(state, space).await else {
        return HashSet::new();
    };
    [Engine::Claude, Engine::Codex, Engine::Grok, Engine::Custom, Engine::Mistral]
        .into_iter()
        .filter(|f| {
            let own = own_accounts(state, &profiles, *f, &avail, SignInBar::NotSignedOut);
            own.into_iter().any(|p| refused_keys || !key_refused(p, &avail))
        })
        .collect()
}

/// Whether `report`'s engine is ready and the account a kwant on it uses: the first of the
/// engine's accounts in failover order (the default first) that can take a turn, the system
/// profile ("This machine") counting when the engine's own login is ready. Off ⇒ not ready, and
/// This machine turned off means the host's own login doesn't count either. An account whose key was
/// refused isn't ready ([`key_refused`]).
pub fn readiness(
    report: &EngineReport,
    profiles: &[LlmProfile],
    avail: &Availability,
    now: chrono::DateTime<chrono::Utc>,
) -> (bool, Option<EngineAccount>) {
    if !report.enabled {
        return (false, None);
    }
    let host = report.status == EngineStatus::Ready;
    let Some(family) = report.id.family() else {
        return (host, None);
    };
    let system = |p: &&LlmProfile| p.kind == "system";
    let host_off = profiles.iter().any(|p| system(&p) && p.engine == family.as_str() && !p.enabled);
    // Custom API runs only on the space's own accounts, never on anything of the host's
    let host = host && !host_off && family != Engine::Custom;
    let candidates: Vec<&LlmProfile> = preference_order(profiles, family, None)
        .into_iter()
        .filter(|p| system(p) || profile_engine(p) == Some(report.id))
        .filter(|p| !key_refused(p, avail))
        .collect();
    // A signed-in account that is only waiting for its usage limit to reset still counts, so a
    // short limit never looks like "no account yet". A free account is named first, as it is
    // the one the next turn runs on; the limited one only when every account is limited.
    let picked = candidates
        .iter()
        .copied()
        .find(|p| {
            if system(p) {
                host
            } else {
                avail.admits(p, now, SignInBar::SignedIn)
            }
        })
        .or_else(|| candidates.iter().copied().find(|p| !system(p) && avail.signed_in_ignoring_limit(p)));
    let uses = picked.map(|p| EngineAccount { profile_id: p.id.clone(), label: p.name.clone() });
    (host || uses.is_some(), uses)
}

/// Fills in `ready` and `uses` on every report, for `space`'s accounts.
pub async fn with_accounts(state: &AppState, space: &SpaceId, mut reports: Vec<EngineReport>) -> Vec<EngineReport> {
    let accounts = accounts(state, space).await;
    let now = chrono::Utc::now();
    for r in &mut reports {
        let (ready, uses) = match &accounts {
            Some((profiles, avail)) => readiness(r, profiles, avail, now),
            None => (r.enabled && r.status == EngineStatus::Ready, None),
        };
        // An engine switched off is off for its accounts too (see profile_engine_on)
        r.ready = ready;
        r.uses = uses;
    }
    reports
}

/// How many of `space`'s enabled accounts could take a turn now: This machine when its
/// engine's own login is ready and the engine is on, any other account when it is signed in, its
/// key wasn't refused ([`key_refused`]) and its engine is on, plus each engine that runs with no
/// account at all (Ollama) when it is on and ready, so the space never says "no account yet" while the sidebar says Ollama is ready.
/// On a hosted kwant only "kwant AI" takes turns, so it is the one that counts.
pub async fn ready_accounts(state: &AppState, space: &SpaceId) -> usize {
    if state.config.hosted {
        let accounts = call_accounts(state, space).await;
        return accounts.ready.len() + usize::from(accounts.limited.is_some());
    }
    let reports = state.engines.snapshot();
    let accountless = reports.iter().filter(|r| runs_without_account(r)).count();
    let Some((profiles, avail)) = accounts(state, space).await else {
        return accountless;
    };
    accountless + profiles.iter().filter(|p| p.enabled && !key_refused(p, &avail) && is_ready(state, p, &avail, &reports)).count()
}

/// Whether the provider refused this account's key and nothing has worked on it since. Only for what
/// the person is shown as ready and for how long a kept message waits ([`can_answer`]): a turn still
/// tries the account, as nothing else would find out that its key works again. So this isn't part of
/// [`is_ready`], which also decides what may run.
fn key_refused(p: &LlmProfile, avail: &Availability) -> bool {
    p.kind == "api_key" && avail.states.get(&p.id).is_some_and(|s| s.last_error.as_deref() == Some("auth"))
}

/// An engine with no accounts (no model family: Ollama) that is on and passed its check.
fn runs_without_account(r: &EngineReport) -> bool {
    r.id.family().is_none() && r.enabled && r.status == EngineStatus::Ready
}

/// Whether an enabled account is set up to take turns (see [`ready_accounts`]): a signed-in
/// account waiting for its usage limit to reset counts, so a short limit never reads as "no
/// account yet". Routing and failover skip it until then ([`Availability::admits`]), and
/// [`call_accounts`] sets limited accounts aside before asking this.
fn is_ready(state: &AppState, p: &LlmProfile, avail: &Availability, reports: &[EngineReport]) -> bool {
    match (p.kind.as_str(), Engine::parse(&p.engine)) {
        // This machine runs on the engine's CLI login or on its API key from Settings, as the
        // sidebar's `readiness` counts either
        ("system", Some(family)) => {
            let (cli, api) = EngineId::of_family(family);
            reports.iter().any(|r| (r.id == cli || r.id == api) && r.enabled && r.status == EngineStatus::Ready)
        }
        ("system", None) => false,
        _ => avail.signed_in_ignoring_limit(p) && profile_engine_on(state, p),
    }
}

/// The accounts a one-off model call outside a chat (drafting a team from the person's words)
/// may run on, in the Accounts list order (`priority`, then oldest), as failover tries them.
#[derive(Debug, Default)]
pub struct CallAccounts {
    /// Ready now and not out of usage.
    pub ready: Vec<LlmProfile>,
    /// When none is ready only because of usage limits: the account that comes back first, and when.
    pub limited: Option<(String, chrono::DateTime<chrono::Utc>)>,
}

/// [`CallAccounts`] for `space`. On a hosted kwant that is "kwant AI" alone, made now when the
/// space has none yet, as for a bot's turn.
pub async fn call_accounts(state: &AppState, space: &SpaceId) -> CallAccounts {
    super::hosted_ai::seed_space(state, space).await;
    let Some((mut profiles, avail)) = accounts(state, space).await else {
        return CallAccounts::default();
    };
    super::hosted_ai::only_hosted(state, &mut profiles);
    // Nobody signs "kwant AI" in: it is set up without a passed check (seeding runs none, and a
    // restart forgets them), as a bot's turn takes it
    let hosted = |p: &LlmProfile| super::hosted_ai::is_hosted_account(state, p) && profile_engine_on(state, p);
    profiles.sort_by(|a, b| (a.priority, a.created_at, &a.id).cmp(&(b.priority, b.created_at, &b.id)));
    let reports = state.engines.snapshot();
    let now = chrono::Utc::now();
    let limited_until = |p: &LlmProfile| avail.states.get(&p.id).and_then(|s| s.limited_until).filter(|t| *t > now);
    let mut out = CallAccounts::default();
    for p in profiles.iter().filter(|p| p.enabled) {
        // An account out of usage is ready apart from its limit when it would be without it
        if let Some(until) = limited_until(p) {
            let signed_in = match p.kind.as_str() {
                "system" => is_ready(state, p, &avail, &reports),
                "api_key" => !avail.lacks_key(p),
                _ => hosted(p) || (avail.signed_in.contains(&p.id) && !avail.lacks_key(p)),
            };
            if signed_in && profile_engine_on(state, p) && out.limited.as_ref().is_none_or(|(_, t)| until < *t) {
                out.limited = Some((p.name.clone(), until));
            }
            continue;
        }
        if hosted(p) || is_ready(state, p, &avail, &reports) {
            out.ready.push(p.clone());
        }
    }
    if !out.ready.is_empty() {
        out.limited = None;
    }
    out
}

/// The account a bot's next turn would run on, for its card: the first account failover would
/// try, else This machine when the engine's own login may be used there. `blocked` when This
/// machine is off in the space and no account of its own can take the turn. Bots on "auto" or
/// on a model without accounts (Ollama) have none.
pub async fn runs_on(state: &AppState, kwant: &crate::db::models::Kwant) -> serde_json::Value {
    let model = kwant.preferred_model.as_str();
    let engine = Engine::parse(model).or_else(|| Engine::from_model(model));
    let Some(engine) = engine else {
        return serde_json::json!({ "auto": model == "auto", "engine": null, "account": null, "profile_id": null, "blocked": false });
    };
    if let Some(p) = plan(state, Some(engine), &kwant.id).await.into_iter().next() {
        return serde_json::json!({ "auto": false, "engine": engine.as_str(), "account": p.name, "profile_id": p.id, "blocked": false });
    }
    let space = SpaceId::new(&kwant.space_id);
    let blocked = host_off(state, &space).await.contains(&engine);
    serde_json::json!({
        "auto": false,
        "engine": engine.as_str(),
        "account": if blocked { None } else { Some("This machine") },
        "profile_id": null,
        "blocked": blocked,
    })
}

static REFRESHING: AtomicBool = AtomicBool::new(false);

/// Runs the stale profile sign-in checks so `ready` is current; one run at a time, others
/// return at once.
pub async fn refresh_sign_ins(state: &AppState) {
    if REFRESHING.swap(true, Ordering::AcqRel) {
        return;
    }
    for space in state.db.list_spaces().await.unwrap_or_default() {
        if let Ok(profiles) = state.db.list_profiles(&SpaceId::new(&space.id)).await {
            let keyed = super::profile_routes::keyed_ids(state, &profiles).await;
            state.profiles.statuses(&profiles, &keyed).await;
            for p in profiles.iter().filter(|p| p.kind == "custom_api" && p.enabled) {
                refresh_custom(state, p, false).await;
            }
        }
    }
    REFRESHING.store(false, Ordering::Release);
}

/// Remembers a refusal so failover skips the profile: until its quota resets, or until it is
/// signed in again.
pub async fn record_failure(state: &AppState, profile: &LlmProfile, failure: &ProviderFailure) {
    let until = (failure.class == FailClass::Quota)
        .then_some(failure.retry_at)
        .flatten();
    let _ = state
        .db
        .record_profile_failure(&profile.id, failure.class.as_str(), until)
        .await;
    if failure.class == FailClass::Auth && profile.kind != "api_key" {
        state.profiles.set_status(
            &profile.id,
            ProfileStatus {
                signed_in: Some(false),
                ..Default::default()
            },
        );
    }
}

/// Why an account can't take the turn; a reset time is a clock time in `tz`, the zone
/// [`clock_text`] uses, so one screen shows one zone.
fn reason(failure: &ProviderFailure, tz: &str) -> String {
    match (failure.class, failure.retry_at) {
        (FailClass::Quota, Some(at)) => format!("is out of usage until {}", day_clock_in(tz, at, chrono::Utc::now())),
        (FailClass::Quota, None) => "is out of usage".into(),
        _ => "is signed out or its key was rejected".into(),
    }
}

/// Shown while the turn moves on: "Work ran out of usage until 18:00 CET; switching to Personal."
/// (`tz`: the person's zone, see [`clock_text`]).
pub fn switch_notice(from: &LlmProfile, to: &LlmProfile, failure: &ProviderFailure, tz: &str) -> String {
    format!(
        "🔁 {} account \"{}\" {}; switching to \"{}\".",
        from.engine,
        from.name,
        reason(failure, tz),
        to.name
    )
}

/// Where accounts and keys are, as Settings names it.
pub const ACCOUNTS_PAGE: &str = "Settings › This space › Apps & accounts";

/// The reply when every account tried refused the turn (`tz`: the person's zone, see
/// [`clock_text`]). The engine as the person names it, never a count (failover also tries the
/// hidden host account, so a count can't match what the person sees), and the page that exists
/// (#1798).
pub fn give_up_notice(
    kwant_name: &str,
    last: &LlmProfile,
    failure: &ProviderFailure,
    tried: usize,
    tz: &str,
) -> String {
    let fix = match failure.class {
        FailClass::Quota => format!("Add another account in {ACCOUNTS_PAGE}, or wait for the limit to reset."),
        _ if matches!(last.kind.as_str(), "api_key" | "custom_api") => format!("Update the key in {ACCOUNTS_PAGE}."),
        _ => format!("Sign in again or update the key in {ACCOUNTS_PAGE}."),
    };
    // A Custom API account's engine label is its own name; "the Maestro account "Maestro"" says nothing
    let engine = if last.kind == "custom_api" { "Custom API".to_string() } else { engine_label(last) };
    // The built-in account is never shown as "This machine": the card says "on this computer"
    let (first, inner) = if last.kind == "system" {
        let a = format!("{engine} on this computer");
        (a.clone(), a)
    } else {
        let a = format!("{engine} account \"{}\"", last.name);
        (format!("The {a}"), format!("the {a}"))
    };
    let which = if tried > 1 { format!("No account could answer. The last one tried, {inner},") } else { first };
    format!("⚠️ [{kwant_name}] {which} {}. {fix}", reason(failure, tz))
}

/// What a gave-up reply's meta says about the account to fix, so the chat's main action is
/// "Update key" or "Sign in again" on that account (#1798). `None` for a usage limit: that turn
/// parks or waits, and there's nothing to update.
/// `keyed`: the built-in account runs on a key (Settings or the environment), so its fix is the key
/// too, not a sign-in.
pub fn gave_up_account(last: &LlmProfile, failure: &ProviderFailure, keyed: bool) -> Option<serde_json::Value> {
    if failure.class == FailClass::Quota {
        return None;
    }
    let fix = if matches!(last.kind.as_str(), "api_key" | "custom_api") || keyed { "update_key" } else { "sign_in" };
    Some(serde_json::json!({
        "kind": "turn_failed",
        "gave_up": true,
        "account": { "profile_id": last.id, "name": last.name, "engine": engine_label(last), "fix": fix },
    }))
}

/// How an account's sign-in was lost.
enum SignInLost {
    /// A turn was refused as signed out or with a bad key: the place in the list of refusals, 0 the newest.
    Refused(usize),
    /// It worked before, and kwnt's own check now finds it signed out.
    Found,
}

/// Whether the sign-in (or, `keyed`, the key) of the account `p` was lost. `None` when it wasn't: it
/// never worked, it is signed in again, or its engine was turned off or uninstalled since, which
/// signing in wouldn't fix. `refused`: [`crate::db::Database::refused_sign_ins`]. `find`: also tell
/// one that only the check found; that can read through the saved messages, so ask only when it matters.
async fn sign_in_lost(state: &AppState, p: &LlmProfile, keyed: bool, refused: &[String], find: bool) -> Option<SignInLost> {
    let (cli, api) = EngineId::of_family(Engine::parse(&p.engine)?);
    if !state.engines.is_enabled(if keyed { api } else { cli }) {
        return None;
    }
    let refused_at = |ids: &[String]| refused.iter().position(|id| ids.contains(id)).map(SignInLost::Refused);
    let mut own = vec![p.id.clone()];
    if keyed {
        return refused_at(&own);
    }
    let system = p.kind == "system";
    // The computer's own sign-in is judged by the engine's check, newer than the account's
    // right after a sign-in
    let signed_in = match state.engines.status(cli) {
        EngineStatus::NotInstalled => return None,
        EngineStatus::Ready if system => Some(true),
        EngineStatus::SignedOut if system => Some(false),
        _ if system => None,
        _ => state.profiles.clear_answer(&p.id),
    };
    match signed_in {
        Some(true) => return None,
        // No clear answer: only this account's own refusal counts
        None => return refused_at(&own),
        Some(false) => {}
    }
    if system {
        own = state.db.system_profile_ids(&p.engine).await.unwrap_or(own);
    }
    if let Some(lost) = refused_at(&own) {
        return Some(lost);
    }
    let seen = || if system { state.engines.was_ready(cli) } else { state.profiles.was_signed_in(&p.id) };
    let worked = find && (seen() || state.db.sign_in_worked(&own, cli.as_str()).await.unwrap_or(false));
    worked.then_some(SignInLost::Found)
}

/// The account to name when nothing in `space` can run a turn because a sign-in was lost: an
/// enabled account whose last turn was refused as signed out or with a bad key, the newest first,
/// else one that worked before and that kwnt's own check now finds signed out. With it, whether it
/// runs on a key. `None` when there is none: the space never had one that worked, it is signed in
/// again, or its engine was turned off or uninstalled since, which signing in wouldn't fix.
///
/// Worked out here from what is stored and the last check, so it ends by itself. This machine is one
/// sign-in for every space: what happened to it in one counts in each where that account is on.
pub async fn lost_sign_in(state: &AppState, space: &SpaceId) -> Option<(LlmProfile, bool)> {
    let refused = state.db.refused_sign_ins().await.ok()?;
    let profiles = state.db.list_profiles(space).await.ok()?;
    let with_key = super::profile_routes::keyed_ids(state, &profiles).await;
    // The newest refusal, and the first sign-in only the check found gone
    let mut newest: Option<(usize, (LlmProfile, bool))> = None;
    let mut found = None;
    for p in profiles.into_iter().filter(|p| p.enabled) {
        let keyed = matches!(p.kind.as_str(), "api_key" | "custom_api") || with_key.contains(&p.id);
        match sign_in_lost(state, &p, keyed, &refused, found.is_none()).await {
            Some(SignInLost::Refused(at)) if newest.as_ref().is_none_or(|(n, _)| at < *n) => newest = Some((at, (p, keyed))),
            Some(SignInLost::Found) => found = Some((p, keyed)),
            _ => {}
        }
    }
    newest.map(|(_, account)| account).or(found)
}

/// Forgets, in every space, what This machine was refused on the old key of `engines`, whose key was
/// just replaced. Call it after the check of the new key: one that is refused too keeps the refusal.
///
/// A refusal doesn't say whether it was the key or the computer's own sign-in. Where that sign-in
/// worked before and isn't known to work now it can be either, so it stays until a turn is answered.
pub async fn forget_replaced_keys(state: &AppState, engines: &[Engine]) {
    let mut ids = Vec::new();
    for engine in engines {
        let (cli, api) = EngineId::of_family(*engine);
        if state.engines.status(api) == EngineStatus::SignedOut {
            continue;
        }
        let Ok(own) = state.db.system_profile_ids(engine.as_str()).await else { continue };
        let sign_in_lost = cli != api
            && !matches!(state.engines.status(cli), EngineStatus::Ready | EngineStatus::NotInstalled | EngineStatus::Disabled)
            && (state.engines.was_ready(cli) || state.db.sign_in_worked(&own, cli.as_str()).await.unwrap_or(true));
        if !sign_in_lost {
            ids.extend(own);
        }
    }
    if let Err(e) = state.db.forget_refusals(&ids).await {
        tracing::warn!(error = %e, "could not forget what a replaced key was refused for");
    }
}

/// Why nothing in a space can run a bot's turn, for the notice in its chat.
pub enum Stuck {
    /// The bot is pinned to Ollama, which isn't answering at this address.
    OllamaDown(String),
    /// This account worked until its sign-in (or, `true`, its key) was lost.
    SignedOut(Box<LlmProfile>, bool),
    /// No account here ever worked, or its engine is off or gone.
    NoAccount,
    /// The space's own switch keeps its turns off this computer's accounts.
    HostOff,
}

impl Stuck {
    /// The chat message `bot` leaves, and its `meta`.
    pub fn notice(&self, bot: &str) -> (String, serde_json::Value) {
        use crate::drivers::engines::{no_engine_notice, ollama_down_notice};
        match self {
            Stuck::OllamaDown(root) => ollama_down_notice(bot, root),
            Stuck::SignedOut(account, keyed) => signed_out_notice(bot, account, *keyed),
            Stuck::NoAccount => no_engine_notice(bot, false),
            Stuck::HostOff => no_engine_notice(bot, true),
        }
    }
}

/// The models a turn of a bot pinned to `pin` can run on in `space` now, or why there are none: the
/// one check a turn and a routine that is about to start share. Empty only for a bot pinned to Custom
/// API, which runs on its account even when that account's last check failed.
pub async fn can_run(state: &AppState, space: &SpaceId, pin: &str) -> Result<Vec<crate::drivers::ModelDescriptor>, Stuck> {
    models_for(state, space, pin, true).await
}

/// [`can_run`] for a message kwant keeps until an account works again: a key the provider refused
/// doesn't count until it is replaced or a turn is answered on it. With [`can_run`] the message would
/// only be refused again.
pub async fn can_answer(state: &AppState, space: &SpaceId, pin: &str) -> Result<(), Stuck> {
    models_for(state, space, pin, false).await.map(|_| ())
}

/// [`can_run`], or with `refused_keys` false [`can_answer`].
async fn models_for(
    state: &AppState,
    space: &SpaceId,
    pin: &str,
    refused_keys: bool,
) -> Result<Vec<crate::drivers::ModelDescriptor>, Stuck> {
    use crate::drivers::engines::SECOND_LOOK;
    // A space made or moved in since the start gets its "kwant AI" account now (hosted only)
    if state.config.hosted {
        super::hosted_ai::seed_space(state, space).await;
    }
    let profile_engines = engines_with_accounts(state, space, refused_keys).await;
    let host_off = host_off(state, space).await;
    let models = crate::drivers::detect_available_models(&state.db, &state.engines, &profile_engines, &host_off).await;
    if !models.is_empty() || pinned_to_custom(state, pin) {
        return Ok(models);
    }
    // Ollama may have come up after its last check (a restart): look once more, joining a check
    // already running, before saying nothing can run (26c)
    let pinned_ollama = crate::router::parse_pin(pin).family.as_deref() == Some("local_ollama");
    let env = super::engine_routes::probe_env(state).await;
    if (pinned_ollama || env.ollama_configured)
        && !matches!(state.engines.status(EngineId::Ollama), EngineStatus::Ready | EngineStatus::Disabled)
        && state.engines.recheck_joined(EngineId::Ollama, &env, SECOND_LOOK).await == EngineStatus::Ready
    {
        let models = crate::drivers::detect_available_models(&state.db, &state.engines, &profile_engines, &host_off).await;
        if !models.is_empty() {
            return Ok(models);
        }
    }
    // Say why when it's this space's own switch, so nobody hunts for a broken engine; a bot pinned
    // to Ollama says Ollama isn't answering, never "add an account"
    if pinned_ollama && state.engines.is_enabled(EngineId::Ollama) {
        return Err(Stuck::OllamaDown(env.ollama_root));
    }
    if !host_off.is_empty() {
        return Err(Stuck::HostOff);
    }
    // An account that worked until its sign-in was lost is named, never "add one"
    Err(match lost_sign_in(state, space).await {
        Some((account, keyed)) => Stuck::SignedOut(Box::new(account), keyed),
        None => Stuck::NoAccount,
    })
}

/// Whether a bot pinned to `pin` runs on Custom API: always on a hosted kwant. [`can_run`] never
/// refuses one, whatever its account's last check said.
pub fn pinned_to_custom(state: &AppState, pin: &str) -> bool {
    crate::router::parse_pin(super::hosted_ai::turn_pin(state, pin)).family.as_deref() == Some(Engine::Custom.as_str())
}

/// Runs the sign-in checks a restart forgot, unless an account in `space` is already known to work:
/// then nothing is checked. Returns whether one is known to work now. Until its first check an account
/// counts as one that works, so a turn right after the start isn't refused; a routine can wait for the
/// answer instead.
pub async fn finish_first_checks(state: &AppState, space: &SpaceId) -> bool {
    super::engine_routes::load_disabled(state).await;
    if known_to_work(state, space).await {
        return true;
    }
    if EngineId::ALL.into_iter().any(|id| state.engines.status(id) == EngineStatus::Checking) {
        let env = super::engine_routes::probe_env(state).await;
        state.engines.recheck(&env).await;
        if known_to_work(state, space).await {
            return true;
        }
    }
    let Some((mut profiles, avail)) = accounts(state, space).await else { return false };
    profiles.retain(|p| {
        let known = avail.signed_in.contains(&p.id) || avail.signed_out.contains(&p.id);
        p.enabled && !known && !matches!(p.kind.as_str(), "system" | "api_key")
    });
    if profiles.is_empty() {
        return false;
    }
    state.profiles.statuses(&profiles, &avail.with_key).await;
    for p in &profiles {
        refresh_custom(state, p, false).await;
    }
    known_to_work(state, space).await
}

/// Whether something in `space` can take a turn now, by the checks already made: it starts none.
async fn known_to_work(state: &AppState, space: &SpaceId) -> bool {
    let reports = state.engines.snapshot();
    if reports.iter().any(runs_without_account) {
        return true;
    }
    let Some((profiles, mut avail)) = accounts(state, space).await else { return false };
    let now = chrono::Utc::now();
    // This machine's sign-in is judged by its engine's check, in `is_ready`: its account's own answer
    // is reused for a minute, so right after a sign-in it can still say signed out
    for p in profiles.iter().filter(|p| p.kind == "system") {
        avail.signed_out.remove(&p.id);
    }
    let takes_turns = |p: &LlmProfile| match p.kind.as_str() {
        "system" => avail.usable(p, now),
        _ => avail.admits(p, now, SignInBar::SignedIn),
    };
    profiles.iter().any(|p| p.enabled && takes_turns(p) && is_ready(state, p, &avail, &reports))
}

/// Where a turn that no account could run leaves why, for a caller that shows it somewhere else
/// than the chat (the project map). Only sentences kwant wrote are ever left here, by the code that
/// wrote them: a turn's `Err` can also carry an engine's own text, and no reading of that text
/// could tell the two apart for sure.
#[derive(Debug, Clone, Default)]
pub struct CantRun(Arc<Mutex<Option<String>>>);

impl CantRun {
    /// Keeps `notice` (a chat notice of `bot`) without its "⚠️ [bot] " front.
    pub fn leave(&self, bot: &str, notice: &str) {
        let line = notice.strip_prefix(&format!("⚠️ [{bot}] ")).unwrap_or(notice);
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(super::routes::scrub_urls(line.trim()));
    }

    pub fn take(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// Why a turn that shows its failure outside a chat gave no reply.
#[derive(Debug, Clone, Default)]
pub struct TurnFailed {
    /// The turn's error. It can carry an engine's own words, so it's never shown to the person.
    pub error: String,
    /// kwant's own sentence when no account could run the turn (see [`CantRun`]): safe to show.
    pub cant_run: Option<String>,
}

impl From<String> for TurnFailed {
    fn from(error: String) -> Self {
        TurnFailed { error, cant_run: None }
    }
}

/// One turn for a caller that shows a failure outside the chat, at most `limit` long (then its
/// error is `timed_out`). The sentence slot is this turn's own, so an earlier try's never carries
/// over, and it only counts when the turn itself ended.
pub(super) async fn turn_or_why(
    scope: &super::routes::TurnScope,
    bot: &crate::db::models::Kwant,
    prompt: String,
    mut opts: super::routes::TurnOpts,
    limit: std::time::Duration,
    timed_out: &str,
) -> Result<String, TurnFailed> {
    let slot = CantRun::default();
    opts.cant_run = Some(slot.clone());
    match tokio::time::timeout(limit, super::routes::turn_once(scope, bot, prompt, opts)).await {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(error)) => Err(TurnFailed { error, cant_run: slot.take() }),
        Err(_) => Err(timed_out.to_string().into()),
    }
}

/// The chat message `bot` leaves when nothing can run its turn because the sign-in (or key,
/// `keyed`) of account `p` was refused, and its `meta`: kind `setup_needed`, reason `signed_out`,
/// with the card's own line and the account its button opens (as in [`gave_up_account`]).
pub fn signed_out_notice(bot: &str, p: &LlmProfile, keyed: bool) -> (String, serde_json::Value) {
    let what = if keyed { "key" } else { "sign-in" };
    let label = engine_label(p);
    let which = match p.kind.as_str() {
        "system" => format!("The {label} {what} on this computer"),
        "custom_api" => format!("The {what} for the Custom API account \"{}\"", p.name),
        _ => format!("The {what} for the {label} account \"{}\"", p.name),
    };
    let line = format!("{which} no longer works.");
    let (fix, act) = if keyed { ("update_key", "Update it") } else { ("sign_in", "Sign in again") };
    (
        format!("⚠️ [{bot}] {line} {act} in {ACCOUNTS_PAGE}."),
        serde_json::json!({
            "kind": "setup_needed",
            "reason": "signed_out",
            "line": line,
            "account": { "profile_id": p.id, "name": p.name, "engine": label, "fix": fix },
        }),
    )
}

/// How a person names an account's engine: "Claude", "Codex", "Grok", "Mistral", or a Custom API
/// account by its own name ("Maestro").
pub fn engine_label(p: &LlmProfile) -> String {
    match Engine::parse(&p.engine) {
        Some(Engine::Claude) => "Claude".into(),
        Some(Engine::Codex) => "Codex".into(),
        Some(Engine::Grok) => "Grok".into(),
        Some(Engine::Mistral) => "Mistral".into(),
        _ => p.name.clone(),
    }
}

/// `at` as a clock time in the person's zone that names it, with the day when that isn't today:
/// "09:00 CET", "Mon 4 Jan, 15:00 CET" (see [`day_clock_in`]). The zone is the saved one, else this
/// computer's, else UTC (`zombie::settings::local_tz`).
pub async fn clock_text(state: &AppState, at: chrono::DateTime<chrono::Utc>) -> String {
    day_clock_in(&crate::zombie::settings::local_tz(&state.db).await, at, chrono::Utc::now())
}

/// A wait shorter than this is said as a plain time, also across midnight: "00:03 CET" at 23:58.
const PLAIN_TIME_UNDER: chrono::TimeDelta = chrono::TimeDelta::hours(1);

/// [`clock_text_in`] as read at `now`: with the day in front when `at` is on a later day in `tz`. The
/// date, never "tomorrow": the line stays in the chat and is read on other days too. A zone that
/// cannot be read compares UTC days, as the time is then in UTC.
pub fn day_clock_in(tz: &str, at: chrono::DateTime<chrono::Utc>, now: chrono::DateTime<chrono::Utc>) -> String {
    let clock = clock_text_in(tz, at);
    // The same fallback as the clock's, so the day and the time are always in one zone
    let named = crate::routines::clock_with_zone(tz, at).is_ok();
    let day = |t: chrono::DateTime<chrono::Utc>| {
        let local = if named { crate::routines::local_datetime(tz, t).ok().flatten() } else { None };
        local.unwrap_or_else(|| t.naive_utc()).date()
    };
    // RED PROOF, never merge: as on main, always the time alone
    if at - now < PLAIN_TIME_UNDER || day(at) <= day(now) || !clock.is_empty() {
        return clock;
    }
    format!("{}, {clock}", day(at).format("%a %-d %b"))
}

/// [`clock_text`]'s time alone, in `tz`. A zone that cannot be read, or has no abbreviation, gives the time
/// converted to UTC and labelled "UTC", never a local time under the wrong label.
pub fn clock_text_in(tz: &str, at: chrono::DateTime<chrono::Utc>) -> String {
    crate::routines::clock_with_zone(tz, at).unwrap_or_else(|_| format!("{} UTC", at.format("%H:%M")))
}

/// `at` as RFC 3339 with an explicit offset ("2026-11-03T08:00:00+00:00"), for `meta.failover`.
pub fn rfc3339(at: chrono::DateTime<chrono::Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// The quiet line when a turn runs on another engine because its own is out:
/// "Claude is out until 03:00 UTC · Architect is answering on Codex (gpt-6.1)".
pub fn cross_engine_notice(
    from: &LlmProfile,
    until_text: Option<&str>,
    kwant_name: &str,
    to: &LlmProfile,
    to_model: Option<&str>,
) -> String {
    let why = match until_text {
        Some(t) => format!("is out until {t}"),
        None => "is unavailable".to_string(),
    };
    let model = to_model.map(|m| format!(" ({m})")).unwrap_or_default();
    format!("🔁 {} {why} · {kwant_name} is answering on {}{model}", engine_label(from), engine_label(to))
}

/// The one line when no account of the space can answer: the turn waits for the earliest reset.
pub fn all_out_line(until_text: &str) -> String {
    format!("Every model is out until {until_text}; I'll answer then.")
}

/// [`all_out_line`] without its promise, for a turn that isn't kept for the reset.
pub fn all_out_no_promise(until_text: &str) -> String {
    format!("Every model is out until {until_text}.")
}

/// What one can do about a long wait, after [`all_out_line`] or [`all_out_no_promise`]. A message
/// that waits already isn't started by a new account, so this doesn't say so.
pub const ADD_ACCOUNT_HINT: &str = "To get new messages answered sooner, add another AI account in Settings › This space › Apps & accounts.";

/// The wait from which on [`ADD_ACCOUNT_HINT`] is said.
// RED PROOF, never merge: as on main, no wait is that long
const LONG_WAIT: chrono::TimeDelta = chrono::TimeDelta::days(100_000);

/// `line` with [`ADD_ACCOUNT_HINT`] when the wait until `until` is a long one, once per `chat` and
/// outage ([`announce_once`]).
pub fn with_hint(line: &str, chat: &str, until: chrono::DateTime<chrono::Utc>) -> String {
    // Nothing is tried while every account is out, so one outage keeps one end. A later one has
    // another, also when an account added meanwhile ran out before the first one's end
    let outage = || format!("every account until {}", until.timestamp());
    if until - chrono::Utc::now() >= LONG_WAIT && announce_once(chat, &outage(), Some(until)) {
        format!("{line} {ADD_ACCOUNT_HINT}")
    } else {
        line.to_string()
    }
}

/// Outages already announced in a chat: (chat, account that ran out) to when that outage ends.
static ANNOUNCED: std::sync::Mutex<Vec<(String, String, chrono::DateTime<chrono::Utc>)>> =
    std::sync::Mutex::new(Vec::new());

/// Whether the notice for `account` running out in `chat` hasn't been shown yet for this outage
/// (until `until`, else an hour). Marks it shown, so a chat gets one line per outage, however
/// many turns it takes. A later outage of the same account is announced again.
pub fn announce_once(chat: &str, account: &str, until: Option<chrono::DateTime<chrono::Utc>>) -> bool {
    let now = chrono::Utc::now();
    let end = until.unwrap_or(now + chrono::Duration::hours(1));
    let Ok(mut seen) = ANNOUNCED.lock() else { return true };
    seen.retain(|(_, _, t)| *t > now);
    if seen.iter().any(|(c, a, _)| c == chat && a == account) {
        return false;
    }
    seen.push((chat.to_string(), account.to_string(), end));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::models::LlmProfileState;
    use chrono::{DateTime, Duration, TimeZone, Utc};

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 17, 12, 0, 0).unwrap()
    }

    fn profile(id: &str, name: &str, kind: &str, priority: i64, default: bool) -> LlmProfile {
        LlmProfile {
            id: id.into(),
            engine: "claude".into(),
            name: name.into(),
            kind: kind.into(),
            home_dir: None,
            priority,
            enabled: true,
            is_default: default,
            created_at: None,
            space_id: "spc_default".into(),
        }
    }

    #[test]
    fn give_up_points_to_where_accounts_and_keys_live() {
        // QA d: the old Profiles page is gone. #1798: so is the page named plain "Accounts";
        // keys and sign-ins are in Settings › This space › Apps & accounts
        let p = profile("p1", "Work", "api_key", 0, true);
        let auth = ProviderFailure { class: FailClass::Auth, retry_at: None, detail: "401".into() };
        let quota = ProviderFailure { class: FailClass::Quota, retry_at: None, detail: String::new() };
        for t in [
            give_up_notice("Ann", &p, &auth, 1, "UTC"),
            give_up_notice("Ann", &p, &auth, 2, "UTC"),
            give_up_notice("Ann", &p, &quota, 1, "UTC"),
            switch_notice(&p, &profile("p2", "Personal", "subscription", 1, false), &auth, "UTC"),
        ] {
            assert!(!t.to_lowercase().contains("profile"), "{t}");
        }
        for t in [give_up_notice("Ann", &p, &auth, 1, "UTC"), give_up_notice("Ann", &p, &quota, 3, "UTC")] {
            assert!(t.contains("Settings › This space › Apps & accounts"), "{t}");
            assert!(!t.contains("› Accounts"), "the page that doesn't exist: {t}");
        }
    }

    #[test]
    fn give_up_names_the_engine_and_counts_nothing() {
        // #1798: "All 2 claude accounts tried are unavailable" counted the hidden host account and
        // said the engine's id. Now: the engine as the person names it, and no number
        let work = profile("p1", "Work", "api_key", 0, true);
        let auth = ProviderFailure { class: FailClass::Auth, retry_at: None, detail: "401".into() };
        assert_eq!(
            give_up_notice("Ann", &work, &auth, 1, "UTC"),
            "⚠️ [Ann] The Claude account \"Work\" is signed out or its key was rejected. Update the key in Settings › This space › Apps & accounts."
        );
        assert_eq!(
            give_up_notice("Ann", &work, &auth, 2, "UTC"),
            "⚠️ [Ann] No account could answer. The last one tried, the Claude account \"Work\", is signed out or its key was rejected. Update the key in Settings › This space › Apps & accounts."
        );
        let host = profile("h", "This machine", "system", 0, false);
        let t = give_up_notice("Ann", &host, &auth, 5, "UTC");
        assert_eq!(
            t,
            "⚠️ [Ann] No account could answer. The last one tried, Claude on this computer, is signed out or its key was rejected. Sign in again or update the key in Settings › This space › Apps & accounts."
        );
        // Mira's C1: the card never names the built-in account "This machine"
        assert_eq!(
            give_up_notice("Ann", &host, &auth, 1, "UTC"),
            "⚠️ [Ann] Claude on this computer is signed out or its key was rejected. Sign in again or update the key in Settings › This space › Apps & accounts."
        );
        let limit = ProviderFailure { class: FailClass::Quota, retry_at: None, detail: String::new() };
        assert_eq!(
            give_up_notice("Ann", &host, &limit, 1, "UTC"),
            "⚠️ [Ann] Claude on this computer is out of usage. Add another account in Settings › This space › Apps & accounts, or wait for the limit to reset."
        );
        for t in [give_up_notice("Ann", &work, &auth, 2, "UTC"), t] {
            assert!(!t.contains("claude"), "{t}");
            assert!(!t.chars().any(|c| c.is_ascii_digit()), "no count: {t}");
        }
        // The chat's main action: Update key for a key, Sign in again for a login, none for a limit
        let m = gave_up_account(&work, &auth, false).unwrap();
        assert_eq!(m["kind"], "turn_failed");
        assert_eq!(m["gave_up"], true);
        assert_eq!(m["account"], serde_json::json!({"profile_id": "p1", "name": "Work", "engine": "Claude", "fix": "update_key"}));
        assert_eq!(gave_up_account(&host, &auth, false).unwrap()["account"]["fix"], "sign_in");
        // Mira's O2: the built-in account on a key (Settings or env) is fixed by its key
        assert_eq!(gave_up_account(&host, &auth, true).unwrap()["account"]["fix"], "update_key");
        let quota = ProviderFailure { class: FailClass::Quota, retry_at: None, detail: String::new() };
        assert_eq!(gave_up_account(&work, &quota, false), None);
    }

    #[test]
    fn signed_out_notice_names_the_account_and_what_fixes_it() {
        let host = profile("h", "This machine", "system", 0, false);
        let work = profile("p1", "Work", "subscription", 0, true);
        let page = "Settings › This space › Apps & accounts";
        for (p, keyed, line, act) in [
            (&host, false, "The Claude sign-in on this computer no longer works.", "Sign in again"),
            (&host, true, "The Claude key on this computer no longer works.", "Update it"),
            (&work, false, "The sign-in for the Claude account \"Work\" no longer works.", "Sign in again"),
            (&profile("p2", "Work", "api_key", 0, true), true, "The key for the Claude account \"Work\" no longer works.", "Update it"),
            (&profile("p3", "Maestro", "custom_api", 0, true), true, "The key for the Custom API account \"Maestro\" no longer works.", "Update it"),
        ] {
            let (text, meta) = signed_out_notice("Ann", p, keyed);
            assert_eq!(text, format!("⚠️ [Ann] {line} {act} in {page}."));
            assert_eq!(meta["kind"], "setup_needed");
            assert_eq!(meta["reason"], "signed_out");
            assert_eq!(meta["line"], line);
            assert_eq!(meta["account"]["profile_id"], p.id.as_str());
            assert_eq!(meta["account"]["fix"], if keyed { "update_key" } else { "sign_in" });
        }
        assert_eq!(signed_out_notice("Ann", &host, false).1["account"]["engine"], "Claude");
    }

    #[test]
    fn cant_run_keeps_the_sentence_without_the_bot() {
        let why = CantRun::default();
        assert_eq!(why.take(), None);
        why.clone().leave("Ann", &signed_out_notice("Ann", &profile("p1", "Work", "subscription", 0, true), false).0);
        let line = "The sign-in for the Claude account \"Work\" no longer works. Sign in again in Settings › This space › Apps & accounts.";
        assert_eq!(why.take().as_deref(), Some(line));
        assert_eq!(why.take(), None, "taken once");
        // A bot's name with brackets of its own, and a sentence that never had the front
        why.leave("Ann] [x", "⚠️ [Ann] [x] This machine is off.");
        assert_eq!(why.take().as_deref(), Some("This machine is off."));
        why.leave("Ann", "Every model is out until 09:00 CET.");
        assert_eq!(why.take().as_deref(), Some("Every model is out until 09:00 CET."));
        // An address keeps no path, as in the error the turn returns
        why.leave("Ann", "⚠️ [Ann] Ollama isn't answering at http://me:pw@127.0.0.1:1/x?k=1 now.");
        assert_eq!(why.take().as_deref(), Some("Ollama isn't answering at http://127.0.0.1:1/… now."));
    }

    #[test]
    fn out_until_text_names_its_zone() {
        let winter = Utc.with_ymd_and_hms(2026, 11, 3, 8, 0, 0).unwrap();
        let summer = Utc.with_ymd_and_hms(2026, 7, 3, 8, 0, 0).unwrap();
        // The person's zone, with its abbreviation at that instant
        assert_eq!(clock_text_in("Europe/Ljubljana", winter), "09:00 CET");
        assert_eq!(clock_text_in("Europe/Ljubljana", summer), "10:00 CEST");
        assert_eq!(clock_text_in("America/New_York", winter), "03:00 EST");
        assert_eq!(clock_text_in("Europe/Istanbul", winter), "11:00 +03");
        assert_eq!(clock_text_in("UTC", winter), "08:00 UTC");
        // Unreadable zones are converted to UTC, not labelled local
        for bad in ["Not/AZone", "", "../etc/passwd", "Europe/Ljubljana/../x"] {
            assert_eq!(clock_text_in(bad, winter), "08:00 UTC", "{bad:?}");
        }
        let line = all_out_line(&clock_text_in("Europe/Ljubljana", winter));
        assert_eq!(line, "Every model is out until 09:00 CET; I'll answer then.");
        let claude = profile("c", "This machine", "system", 0, false);
        let codex = profile("x", "Codex", "system", 1, false);
        let line = cross_engine_notice(&claude, Some(&clock_text_in("Europe/Ljubljana", winter)), "Ann", &codex, Some("gpt-6.1"));
        assert!(line.contains("is out until 09:00 CET · Ann is answering on"), "{line}");
        let line = cross_engine_notice(&claude, None, "Ann", &codex, None);
        assert!(line.contains("is unavailable") && !line.contains("until"), "{line}");
    }

    /// a-limit-names-its-day: "out until 15:00" was read as today, and it was Monday.
    #[test]
    fn a_time_on_another_day_names_the_day() {
        let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
        for (tz, until, now, said) in [
            // Today, tomorrow, 3.5 days ahead and over a week ahead
            ("Europe/Ljubljana", "2027-01-01T14:00:00Z", "2027-01-01T06:30:00Z", "15:00 CET"),
            ("Europe/Ljubljana", "2027-01-02T08:10:00Z", "2027-01-01T06:30:00Z", "Sat 2 Jan, 09:10 CET"),
            ("Europe/Ljubljana", "2027-01-04T14:00:00Z", "2027-01-01T06:30:00Z", "Mon 4 Jan, 15:00 CET"),
            ("Europe/Ljubljana", "2027-01-12T14:00:00Z", "2027-01-01T06:30:00Z", "Tue 12 Jan, 15:00 CET"),
            // The day is the person's: one UTC day, two days in Tokyo; two UTC days, one in New York
            ("Asia/Tokyo", "2027-01-01T18:00:00Z", "2027-01-01T12:00:00Z", "Sat 2 Jan, 03:00 JST"),
            ("America/New_York", "2027-01-02T02:00:00Z", "2027-01-01T20:00:00Z", "21:00 EST"),
            // Summer time starts in between
            ("Europe/Ljubljana", "2027-03-28T10:00:00Z", "2027-03-27T10:00:00Z", "Sun 28 Mar, 12:00 CEST"),
            // Minutes across midnight stay a plain time, an hour doesn't
            ("Europe/Ljubljana", "2027-01-01T23:03:00Z", "2027-01-01T22:58:00Z", "00:03 CET"),
            ("Europe/Ljubljana", "2027-01-01T23:58:00Z", "2027-01-01T22:58:00Z", "Sat 2 Jan, 00:58 CET"),
            // A server on UTC, and zones nobody can read: UTC days beside UTC times
            ("UTC", "2027-01-04T14:00:00Z", "2027-01-01T06:30:00Z", "Mon 4 Jan, 14:00 UTC"),
            ("UTC", "2027-01-01T14:00:00Z", "2027-01-01T06:30:00Z", "14:00 UTC"),
            ("Not/AZone", "2027-01-04T14:00:00Z", "2027-01-01T06:30:00Z", "Mon 4 Jan, 14:00 UTC"),
            ("", "2027-01-01T14:00:00Z", "2027-01-01T06:30:00Z", "14:00 UTC"),
            // Over already
            ("Europe/Ljubljana", "2026-12-30T14:00:00Z", "2027-01-01T06:30:00Z", "15:00 CET"),
        ] {
            assert_eq!(day_clock_in(tz, at(until), at(now)), said, "{tz} {until} at {now}");
        }
        // The other lines about a limit say it the same way
        let until = Utc::now() + Duration::days(3);
        let quota = ProviderFailure { class: FailClass::Quota, retry_at: Some(until), detail: String::new() };
        let (work, personal) = (profile("p1", "Work", "subscription", 0, true), profile("p2", "Personal", "subscription", 1, false));
        let day = until.format("%a %-d %b, %H:%M UTC");
        assert!(give_up_notice("Ann", &work, &quota, 1, "UTC").contains(&format!("is out of usage until {day}. Add")));
        assert!(switch_notice(&work, &personal, &quota, "UTC").contains(&format!("is out of usage until {day}; switching")));
    }

    #[test]
    fn a_long_wait_says_what_to_do_once_per_chat_and_outage() {
        let line = "Every model is out until Mon 4 Jan, 15:00 CET.";
        let hinted = format!("{line} {ADD_ACCOUNT_HINT}");
        let chat = || uuid::Uuid::new_v4().to_string();
        let (ann, ben) = (chat(), chat());
        let monday = Utc::now() + Duration::hours(80);
        assert_eq!(with_hint(line, &ann, monday), hinted);
        assert_eq!(with_hint(line, &ann, monday), line, "once");
        assert_eq!(with_hint(line, &ben, monday), hinted, "each chat");
        // An account added meanwhile ran out too, before Monday: another outage
        let sunday = monday - Duration::hours(30);
        assert_eq!(with_hint(line, &ann, sunday), hinted);
        assert_eq!(with_hint(line, &ann, sunday), line);
        // From 6 hours on
        assert_eq!(with_hint(line, &chat(), Utc::now() + Duration::minutes(359)), line);
        assert_eq!(with_hint(line, &chat(), Utc::now() + Duration::minutes(361)), hinted);
    }

    #[test]
    fn out_of_usage_notices_use_the_persons_clock() {
        // limit-stop-says-so: the same clock as "Every model is out until 09:00 CET"
        let winter = Utc.with_ymd_and_hms(2026, 11, 3, 8, 0, 0).unwrap();
        let quota = ProviderFailure { class: FailClass::Quota, retry_at: Some(winter), detail: String::new() };
        let work = profile("p1", "Work", "subscription", 0, true);
        let personal = profile("p2", "Personal", "subscription", 1, false);
        assert_eq!(
            give_up_notice("Researcher", &work, &quota, 1, "Europe/Ljubljana"),
            "⚠️ [Researcher] The Claude account \"Work\" is out of usage until 09:00 CET. Add another account in Settings › This space › Apps & accounts, or wait for the limit to reset."
        );
        assert_eq!(switch_notice(&work, &personal, &quota, "Europe/Ljubljana"), "🔁 claude account \"Work\" is out of usage until 09:00 CET; switching to \"Personal\".");
        assert_eq!(switch_notice(&work, &personal, &quota, "UTC"), "🔁 claude account \"Work\" is out of usage until 08:00 UTC; switching to \"Personal\".");
        assert!(give_up_notice("Researcher", &work, &quota, 2, "UTC").contains("is out of usage until 08:00 UTC."));
        // No reset time: no clock at all
        let open = ProviderFailure { class: FailClass::Quota, retry_at: None, detail: String::new() };
        assert!(give_up_notice("Researcher", &work, &open, 1, "Europe/Ljubljana").contains("\"Work\" is out of usage. Add"));
    }

    #[test]
    fn retry_at_is_rfc3339_with_an_offset() {
        let at = Utc.with_ymd_and_hms(2026, 11, 3, 8, 0, 5).unwrap();
        assert_eq!(rfc3339(at), "2026-11-03T08:00:05+00:00");
        assert_eq!(DateTime::parse_from_rfc3339(&rfc3339(at)).unwrap().with_timezone(&Utc), at);
    }

    fn report(id: EngineId, enabled: bool, status: EngineStatus) -> EngineReport {
        EngineReport {
            id,
            name: id.name().into(),
            kind: id.kind(),
            enabled,
            status,
            detail: None,
            version: None,
            models: Vec::new(),
            checked_at: None,
            ready: false,
            uses: None,
        }
    }

    fn signed_in(ids: &[&str]) -> Availability {
        Availability {
            signed_in: ids.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    fn uses(r: (bool, Option<EngineAccount>)) -> (bool, Option<String>) {
        (r.0, r.1.map(|a| a.label))
    }

    /// Alex's setup: This machine plus a Personal Claude account that is the default.
    fn alex() -> Vec<LlmProfile> {
        vec![
            profile("prf_system_claude", "This machine", "system", 0, false),
            profile("p_personal", "Personal", "cli_home", 100, true),
        ]
    }

    #[test]
    fn engine_off_is_not_ready_even_with_a_signed_in_account() {
        let r = report(EngineId::Claude, false, EngineStatus::Disabled);
        let avail = signed_in(&["p_personal"]);
        assert_eq!(readiness(&r, &alex(), &avail, now()), (false, None));
    }

    #[test]
    fn host_signed_out_but_personal_signed_in_is_ready_on_personal() {
        let r = report(EngineId::Claude, true, EngineStatus::SignedOut);
        let got = readiness(&r, &alex(), &signed_in(&["p_personal"]), now());
        assert!(got.0);
        assert_eq!(
            got.1,
            Some(EngineAccount { profile_id: "p_personal".into(), label: "Personal".into() })
        );
        // Host signed out and no account signed in: not ready
        let got = readiness(&r, &alex(), &Availability::default(), now());
        assert_eq!(got, (false, None));
    }

    #[test]
    fn unknown_sign_in_is_not_ready_but_routing_still_tries_it() {
        let r = report(EngineId::Claude, true, EngineStatus::SignedOut);
        let unknown = Availability::default();
        assert_eq!(readiness(&r, &alex(), &unknown, now()), (false, None));
        // Routing keeps the lenient bar: an unchecked profile is still tried by a turn
        let personal = &alex()[1];
        assert!(unknown.admits(personal, now(), SignInBar::NotSignedOut));
        assert!(!unknown.admits(personal, now(), SignInBar::SignedIn));
    }

    /// `base` with `ids` out of usage until `until`.
    fn limited(base: Availability, ids: &[&str], until: DateTime<Utc>) -> Availability {
        let states = ids
            .iter()
            .map(|id| {
                let state = LlmProfileState {
                    profile_id: id.to_string(),
                    limited_until: Some(until),
                    last_error: Some("quota".into()),
                };
                (id.to_string(), state)
            })
            .collect();
        Availability { states, ..base }
    }

    #[test]
    fn a_signed_in_account_on_a_usage_limit_is_still_ready() {
        // A short limit is not "no account yet": the account stays signed in and is named
        let r = report(EngineId::Claude, true, EngineStatus::SignedOut);
        let avail = limited(signed_in(&["p_personal"]), &["p_personal"], now() + Duration::hours(1));
        assert_eq!(uses(readiness(&r, &alex(), &avail, now())), (true, Some("Personal".into())));
        assert!(avail.signed_in_ignoring_limit(&alex()[1]));
        // And after the reset, as before
        let avail = limited(signed_in(&["p_personal"]), &["p_personal"], now() - Duration::minutes(1));
        assert_eq!(uses(readiness(&r, &alex(), &avail, now())), (true, Some("Personal".into())));
    }

    #[test]
    fn a_limited_account_that_is_signed_out_or_unchecked_is_not_ready() {
        let r = report(EngineId::Claude, true, EngineStatus::SignedOut);
        let later = now() + Duration::hours(1);
        let out = Availability {
            signed_out: HashSet::from(["p_personal".to_string()]),
            ..Default::default()
        };
        let avail = limited(out, &["p_personal"], later);
        assert_eq!(readiness(&r, &alex(), &avail, now()), (false, None));
        assert!(!avail.signed_in_ignoring_limit(&alex()[1]));
        // Never checked: the limit doesn't make it look signed in
        let avail = limited(Availability::default(), &["p_personal"], later);
        assert_eq!(readiness(&r, &alex(), &avail, now()), (false, None));
        assert!(!avail.signed_in_ignoring_limit(&alex()[1]));
    }

    #[test]
    fn a_limited_api_key_account_needs_its_key_to_be_ready() {
        let api = report(EngineId::AnthropicApi, true, EngineStatus::SignedOut);
        let profiles = vec![
            profile("prf_system_claude", "This machine", "system", 0, true),
            profile("p_key", "Team key", "api_key", 10, false),
        ];
        let later = now() + Duration::hours(1);
        let keyless = limited(Availability::default(), &["p_key"], later);
        assert_eq!(readiness(&api, &profiles, &keyless, now()), (false, None));
        assert!(!keyless.signed_in_ignoring_limit(&profiles[1]));
        let keyed = Availability {
            with_key: HashSet::from(["p_key".to_string()]),
            ..Default::default()
        };
        let keyed = limited(keyed, &["p_key"], later);
        assert_eq!(uses(readiness(&api, &profiles, &keyed, now())), (true, Some("Team key".into())));
    }

    /// `base` with `id`'s last turn stored as `error`, limited until `until`.
    fn last_error(mut base: Availability, id: &str, error: &str, until: Option<DateTime<Utc>>) -> Availability {
        let state = LlmProfileState { profile_id: id.into(), limited_until: until, last_error: Some(error.into()) };
        base.states.insert(id.into(), state);
        base
    }

    /// This machine without a key of its own and two accounts with one each, "Work" before "Spare".
    fn two_keys() -> (EngineReport, Vec<LlmProfile>) {
        let api = report(EngineId::AnthropicApi, true, EngineStatus::NotInstalled);
        let profiles = vec![
            profile("prf_system_claude", "This machine", "system", 0, false),
            profile("p_work", "Work", "api_key", 10, true),
            profile("p_spare", "Spare", "api_key", 20, false),
        ];
        (api, profiles)
    }

    fn keyed() -> Availability {
        Availability { with_key: HashSet::from(["p_work".to_string(), "p_spare".to_string()]), ..Default::default() }
    }

    #[test]
    fn an_account_whose_key_was_refused_is_not_ready() {
        let (api, profiles) = two_keys();
        let alone = &profiles[..2];
        assert_eq!(uses(readiness(&api, alone, &keyed(), now())), (true, Some("Work".into())));
        let refused = last_error(keyed(), "p_work", "auth", None);
        assert_eq!(readiness(&api, alone, &refused, now()), (false, None));
        // Out of usage too, before and after the reset
        for until in [now() + Duration::hours(1), now() - Duration::minutes(1)] {
            let both = last_error(keyed(), "p_work", "auth", Some(until));
            assert_eq!(readiness(&api, alone, &both, now()), (false, None), "{until}");
        }
    }

    #[test]
    fn a_working_account_is_named_instead_of_one_whose_key_was_refused() {
        let (api, profiles) = two_keys();
        let refused = last_error(keyed(), "p_work", "auth", None);
        assert_eq!(uses(readiness(&api, &profiles, &refused, now())), (true, Some("Spare".into())));
        // This machine's own key
        let host = report(EngineId::AnthropicApi, true, EngineStatus::Ready);
        assert_eq!(uses(readiness(&host, &profiles[..2], &refused, now())), (true, Some("This machine".into())));
    }

    #[test]
    fn a_key_that_was_not_refused_is_as_ready_as_before() {
        let (api, profiles) = two_keys();
        let later = Some(now() + Duration::hours(1));
        for (error, until) in [("quota", None), ("quota", later), ("unchecked", None), ("transient", None)] {
            let avail = last_error(keyed(), "p_work", error, until);
            assert_eq!(uses(readiness(&api, &profiles[..2], &avail, now())), (true, Some("Work".into())), "{error} {until:?}");
        }
    }

    #[test]
    fn a_refusal_counts_only_for_an_account_that_runs_on_a_key() {
        // This machine is judged by its engine's check, a sign-in or a Custom API account by its own
        let host = report(EngineId::Claude, true, EngineStatus::Ready);
        let refused = last_error(Availability::default(), "prf_system_claude", "auth", None);
        assert_eq!(uses(readiness(&host, &alex()[..1], &refused, now())), (true, Some("This machine".into())));
        let r = report(EngineId::Claude, true, EngineStatus::SignedOut);
        let refused = last_error(signed_in(&["p_personal"]), "p_personal", "auth", None);
        assert_eq!(uses(readiness(&r, &alex(), &refused, now())), (true, Some("Personal".into())));
        let mut custom = profile("p_custom", "My gateway", "custom_api", 10, true);
        custom.engine = "custom".into();
        let r = report(EngineId::CustomApi, true, EngineStatus::NotInstalled);
        let refused = last_error(signed_in(&["p_custom"]), "p_custom", "auth", None);
        assert_eq!(uses(readiness(&r, &[custom], &refused, now())), (true, Some("My gateway".into())));
    }

    #[test]
    fn a_turn_still_tries_a_key_that_was_refused() {
        // Only what the person sees changes: nothing but a turn finds out that the key works again
        let (_, profiles) = two_keys();
        let refused = last_error(keyed(), "p_work", "auth", None);
        let work = &profiles[1];
        assert!(refused.usable(work, now()) && refused.signed_in_ignoring_limit(work));
        assert!(refused.admits(work, now(), SignInBar::NotSignedOut) && refused.admits(work, now(), SignInBar::SignedIn));
        let order = failover_order(&profiles[1..], Engine::Claude, None, true, &refused, now());
        assert_eq!(order.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Work", "Spare"]);
    }

    #[test]
    fn a_free_account_is_named_before_a_limited_one() {
        let r = report(EngineId::Claude, true, EngineStatus::SignedOut);
        let profiles = vec![
            profile("prf_system_claude", "This machine", "system", 0, false),
            profile("p_work", "Work", "cli_home", 10, false),
            profile("p_personal", "Personal", "cli_home", 20, true),
        ];
        let later = now() + Duration::hours(1);
        // Personal is the default but out of usage: the next turn runs on Work, so Work is named
        let avail = limited(signed_in(&["p_work", "p_personal"]), &["p_personal"], later);
        assert_eq!(uses(readiness(&r, &profiles, &avail, now())), (true, Some("Work".into())));
        // The host's own login, when ready, also comes before a limited account
        let host = report(EngineId::Claude, true, EngineStatus::Ready);
        let avail = limited(signed_in(&["p_personal"]), &["p_personal"], later);
        assert_eq!(uses(readiness(&host, &profiles, &avail, now())), (true, Some("This machine".into())));
        // Every account limited: the first in failover order is named
        let avail = limited(signed_in(&["p_work", "p_personal"]), &["p_work", "p_personal"], later);
        assert_eq!(uses(readiness(&r, &profiles, &avail, now())), (true, Some("Personal".into())));
    }

    #[test]
    fn turn_routing_still_skips_a_limited_account() {
        // Only what the person sees changes: a turn never runs on an account out of usage
        let profiles = vec![
            profile("p_work", "Work", "cli_home", 10, false),
            profile("p_personal", "Personal", "cli_home", 20, true),
        ];
        let later = now() + Duration::hours(1);
        let avail = limited(signed_in(&["p_work", "p_personal"]), &["p_personal"], later);
        let personal = &profiles[1];
        assert!(avail.signed_in_ignoring_limit(personal));
        assert!(!avail.usable(personal, now()));
        assert!(!avail.admits(personal, now(), SignInBar::SignedIn));
        assert!(!avail.admits(personal, now(), SignInBar::NotSignedOut));
        let order = failover_order(&profiles, Engine::Claude, Some("p_personal"), true, &avail, now());
        assert_eq!(order.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Work"]);
        let eligible = |_: &LlmProfile| true;
        let rules = OrderRules { host_head: false, eligible: &eligible };
        let plan = global_order(&profiles, Engine::Claude, Some("p_personal"), true, &avail, now(), &rules);
        assert_eq!(plan.skipped.map(|p| p.name), Some("Personal".into()));
        assert_eq!(plan.skipped_until, Some(later));
        let tried: Vec<_> = plan.attempts.iter().flatten().map(|p| p.name.as_str()).collect();
        assert_eq!(tried, ["Work"]);
        // Every account limited: the turn parks until the earliest reset, as before
        let all = limited(signed_in(&["p_work", "p_personal"]), &["p_work", "p_personal"], later);
        let plan = global_order(&profiles, Engine::Claude, Some("p_personal"), true, &all, now(), &rules);
        assert_eq!(plan.all_out_until, Some(later));
    }

    #[test]
    fn uses_the_default_first_then_priority_order() {
        let r = report(EngineId::Claude, true, EngineStatus::Ready);
        let profiles = vec![
            profile("prf_system_claude", "This machine", "system", 0, false),
            profile("p_work", "Work", "cli_home", 10, false),
            profile("p_personal", "Personal", "cli_home", 20, true),
        ];
        // The default wins over a higher priority, signed-in account and the host's own login
        let all = signed_in(&["p_work", "p_personal"]);
        assert_eq!(uses(readiness(&r, &profiles, &all, now())), (true, Some("Personal".into())));
        // Default not signed in: next by priority, here This machine (host ready)
        let work = signed_in(&["p_work"]);
        assert_eq!(uses(readiness(&r, &profiles, &work, now())), (true, Some("This machine".into())));
        // Host signed out too: Work
        let r = report(EngineId::Claude, true, EngineStatus::SignedOut);
        assert_eq!(uses(readiness(&r, &profiles, &work, now())), (true, Some("Work".into())));
    }

    #[test]
    fn disabled_profiles_and_other_engines_accounts_do_not_count() {
        let r = report(EngineId::Claude, true, EngineStatus::SignedOut);
        let mut profiles = alex();
        profiles[1].enabled = false;
        assert_eq!(readiness(&r, &profiles, &signed_in(&["p_personal"]), now()), (false, None));
        // An API-key account runs on the Anthropic API, not the Claude CLI, and needs its key
        let profiles = vec![
            profile("prf_system_claude", "This machine", "system", 0, true),
            profile("p_key", "Team key", "api_key", 10, false),
        ];
        assert_eq!(readiness(&r, &profiles, &Availability::default(), now()), (false, None));
        let api = report(EngineId::AnthropicApi, true, EngineStatus::SignedOut);
        assert_eq!(readiness(&api, &profiles, &Availability::default(), now()), (false, None));
        let keyed = Availability {
            with_key: HashSet::from(["p_key".to_string()]),
            ..Default::default()
        };
        assert_eq!(uses(readiness(&api, &profiles, &keyed, now())), (true, Some("Team key".into())));
        assert_eq!(readiness(&r, &profiles, &keyed, now()), (false, None));
    }

    #[test]
    fn this_machine_off_is_never_a_fallback_even_when_the_host_is_ready() {
        let r = report(EngineId::Claude, true, EngineStatus::Ready);
        let mut profiles = alex();
        profiles[0].enabled = false;
        assert_eq!(readiness(&r, &profiles, &Availability::default(), now()), (false, None));
        // Another account of the space still makes it ready
        assert_eq!(
            uses(readiness(&r, &profiles, &signed_in(&["p_personal"]), now())),
            (true, Some("Personal".into()))
        );
        // Custom API is ready only through a checked account of the space, never the host
        let c = report(EngineId::CustomApi, true, EngineStatus::Ready);
        let mut maestro = profile("p_maestro", "Maestro", "custom_api", 10, true);
        maestro.engine = "custom".into();
        assert_eq!(readiness(&c, &[], &Availability::default(), now()), (false, None));
        assert_eq!(readiness(&c, std::slice::from_ref(&maestro), &Availability::default(), now()), (false, None));
        assert_eq!(
            uses(readiness(&c, std::slice::from_ref(&maestro), &signed_in(&["p_maestro"]), now())),
            (true, Some("Maestro".into()))
        );
        // Ollama has no accounts: ready from its own check alone
        let o = report(EngineId::Ollama, true, EngineStatus::Ready);
        assert_eq!(readiness(&o, &profiles, &Availability::default(), now()), (true, None));
    }

    #[test]
    fn no_file_names_the_accounts_page_that_does_not_exist() {
        // accounts-page-name-everywhere: the page is ACCOUNTS_PAGE. Messages, bot guides and docs
        // that named it plain "Accounts" (under This space, or straight under Settings) sent people
        // to a tab that isn't there. CHANGELOG.md keeps its history and frontend/ is out of scope;
        // the needles are built so this file doesn't match itself
        let gone = [format!("This space {} Accounts", '›'), format!("Settings {} Accounts", '›')];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut dirs: Vec<std::path::PathBuf> = ["src", "docs", "tests"].iter().map(|d| root.join(d)).collect();
        let mut found = Vec::new();
        while let Some(dir) = dirs.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                let path = e.path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else { continue };
                for (n, line) in text.lines().enumerate() {
                    if gone.iter().any(|g| line.contains(g.as_str())) {
                        found.push(format!("{}:{}: {}", path.strip_prefix(root).unwrap_or(&path).display(), n + 1, line.trim()));
                    }
                }
            }
        }
        assert!(found.is_empty(), "say {ACCOUNTS_PAGE} instead:\n{}", found.join("\n"));
    }
}
