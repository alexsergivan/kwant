//! kwant Cloud AI4: the hosted "kwant AI" engine. A hosted kwant has one Custom API account,
//! "kwant AI", per space: the kwant AI gateway (`KWNT_AI_URL`) on the Anthropic Messages protocol,
//! with the key the host wrote (`KWNT_AI_KEY`) kept in the vault. It is seeded, never set up: at
//! start for every space, and again before a turn in a space that doesn't have it yet (a space
//! made, restored or moved in later). Seeding is idempotent: one account per space, its server,
//! key and switches (its own and the Custom API engine's) brought back to what they should be.
//! Every bot's turns run on it ([`turn_pin`], [`only_hosted`], [`keep_hosted`]); the API driver
//! asks for [`EVERYDAY`] or [`HARD`] and shows the gateway's own sentences, or one plain line when
//! it doesn't answer, never its address (`drivers::api`). A kwant run by its owner never gets any of this.

use super::AppState;
use crate::db::custom_api::ProfileEndpoint;
use crate::db::models::{LlmProfile, LlmProfilePatch, NewLlmProfile, ProfileKey};
use crate::db::space_move::{SealedKeys, ACCOUNT_KEY};
use crate::db::spaces::SpaceId;
use crate::drivers::custom::{normalize_base, Protocol};
use crate::drivers::engines::EngineId;
use std::sync::atomic::{AtomicBool, Ordering};

/// The seeded account's name.
pub const ACCOUNT: &str = "kwant AI";
/// The gateway's alias for ordinary turns; the account's own model.
pub const EVERYDAY: &str = "kwant-ai/everyday";
/// The gateway's alias for code changes and planning (see `drivers::api::hosted_alias`).
pub const HARD: &str = "kwant-ai/hard";
/// The gateway when `KWNT_AI_URL` isn't set (spec §8.1).
pub const DEFAULT_AI_URL: &str = "https://ai.kwant.si/v1";

/// Whether `p` is the seeded "kwant AI" account of a hosted kwant. Hosted mode refuses making or
/// renaming accounts (H1), and seeding points any account of that name at the gateway.
pub fn is_hosted_account(state: &AppState, p: &LlmProfile) -> bool {
    state.config.hosted && named_as_seeded(&p.kind, &p.name)
}

/// The kind and name seeding gives the account (names are unique per space whatever their case).
fn named_as_seeded(kind: &str, name: &str) -> bool {
    kind == "custom_api" && name.eq_ignore_ascii_case(ACCOUNT)
}

/// The pin a turn runs with: on a hosted kwant every bot runs on Custom API, whose account there
/// is "kwant AI"; elsewhere the bot's own pin.
pub fn turn_pin<'a>(state: &AppState, pin: &'a str) -> &'a str {
    if state.config.hosted {
        crate::profiles::Engine::Custom.as_str()
    } else {
        pin
    }
}

/// On a hosted kwant, the only account a plan is made from is "kwant AI": taken before the bot's own
/// binding and the limit on attempts, so neither can leave it out. Elsewhere all of them.
pub fn only_hosted(state: &AppState, profiles: &mut Vec<LlmProfile>) {
    if state.config.hosted {
        profiles.retain(|p| is_hosted_account(state, p));
    }
}

/// On a hosted kwant, a turn's accounts are "kwant AI" only (never this computer's engines or
/// an account a moved-in space brought along); elsewhere they stay as planned.
pub fn keep_hosted(state: &AppState, attempts: &mut Vec<Option<LlmProfile>>) {
    if state.config.hosted {
        attempts.retain(|a| a.as_ref().is_some_and(|p| is_hosted_account(state, p)));
    }
}

/// Seeds "kwant AI" in every space of a hosted kwant. Called once at start.
pub async fn seed(state: &AppState) {
    if !state.config.hosted {
        return;
    }
    let spaces = match state.db.list_spaces().await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "hosted: could not list the spaces to seed kwant AI in");
            return;
        }
    };
    for space in spaces {
        seed_space(state, &SpaceId::new(&space.id)).await;
    }
}

/// Deletes the "kwant AI" accounts, with their keys and addresses, that a kwant brought back from
/// Cloud in its data: the key stopped working when the person left. Called once at start, on a
/// kwant run by its owner only. An account goes only when its kind, its name and its server are all
/// the seeded one's, as a person may call an account of their own "kwant AI". Bots kept on it go
/// back to their engine's accounts.
pub async fn remove_left_over(state: &AppState) {
    if state.config.hosted || !state.db.custom_api_ready().await {
        return;
    }
    let gateway = state.config.ai_url.as_deref().unwrap_or(DEFAULT_AI_URL);
    let spaces = match state.db.list_spaces().await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "could not list the spaces to look for kwant Cloud's kwant AI account in");
            return;
        }
    };
    for space in spaces {
        let profiles = match state.db.list_profiles(&SpaceId::new(&space.id)).await {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(space = %space.id, error = %e, "could not look for kwant Cloud's kwant AI account");
                continue;
            }
        };
        for p in profiles.iter().filter(|p| named_as_seeded(&p.kind, &p.name)) {
            let removed = match state.db.get_profile_endpoint(&p.id).await {
                Ok(Some(e)) if same_server(&e.base_url, gateway) => state.db.delete_profile(&p.id).await,
                Ok(_) => continue,
                Err(e) => Err(e),
            };
            match removed {
                Ok(_) => tracing::info!(space = %space.id, "removed the kwant AI account left from kwant Cloud"),
                Err(e) => tracing::warn!(space = %space.id, error = %e, "could not remove the kwant AI account left from kwant Cloud"),
            }
        }
    }
}

/// Whether two addresses are on the same server: the same host and port, whatever the path.
fn same_server(a: &str, b: &str) -> bool {
    let server = |raw: &str| {
        let url = url::Url::parse(raw.trim()).ok()?;
        Some((url.host_str()?.to_string(), url.port_or_known_default()?))
    };
    server(a).is_some_and(|a| server(b) == Some(a))
}

/// Takes "kwant AI" and its key out of what a space moved away from Cloud carries: they are
/// Cloud's, and work nowhere else. On a kwant run by its owner every account goes along.
pub fn leave_out_of_move(state: &AppState, keys: &mut SealedKeys) {
    if !state.config.hosted {
        return;
    }
    let SealedKeys { accounts, covers, .. } = keys;
    accounts.retain(|a| {
        let seeded = named_as_seeded(&a.kind, &a.name);
        if seeded {
            let label = format!("{} ({})", a.name, a.engine);
            covers.retain(|c| c.kind != ACCOUNT_KEY || c.name != label);
        }
        !seeded
    });
}

/// Makes sure `space` has exactly one "kwant AI" account on the gateway, with the key, that a turn
/// can run on: on, default and first, with the Custom API engine on. The person can't switch either
/// on there. Runs before turns, so it writes only what differs. Returns the account, or `None` on a
/// kwant run by its owner or when it can't be made.
pub async fn seed_space(state: &AppState, space: &SpaceId) -> Option<LlmProfile> {
    if !state.config.hosted || !state.db.custom_api_ready().await {
        return None;
    }
    let url = state.config.ai_url.as_deref().unwrap_or(DEFAULT_AI_URL);
    let base_url = match normalize_base(url, Protocol::AnthropicMessages) {
        Ok(b) => b,
        Err(why) => {
            tracing::warn!(%why, "hosted: KWNT_AI_URL is not a usable URL; kwant AI is not set up");
            return None;
        }
    };
    if let Err(e) = super::engine_routes::ensure_enabled(state, EngineId::CustomApi).await {
        tracing::warn!(error = %e, "hosted: could not switch the Custom API engine on");
    }
    let profile = match find(state, space).await {
        Some(p) => switched_on(state, p).await,
        None => {
            let new = NewLlmProfile {
                engine: crate::profiles::Engine::Custom.as_str().into(),
                name: ACCOUNT.into(),
                kind: "custom_api".into(),
                home_dir: None,
                priority: 0,
                enabled: true,
                is_default: true,
            };
            match state.db.create_profile(space, &new).await {
                Ok(p) => {
                    tracing::info!(space = %space, "hosted: seeded the kwant AI account");
                    p
                }
                // Another turn in this space made it a moment ago (the name is unique per space)
                Err(e) => match find(state, space).await {
                    Some(p) => p,
                    None => {
                        tracing::warn!(error = %e, "hosted: could not make the kwant AI account");
                        return None;
                    }
                },
            }
        }
    };
    let want = ProfileEndpoint {
        profile_id: profile.id.clone(),
        protocol: Protocol::AnthropicMessages.as_str().into(),
        base_url,
        model: Some(EVERYDAY.into()),
    };
    if state.db.get_profile_endpoint(&profile.id).await.ok().flatten().as_ref() != Some(&want) {
        if let Err(e) = state.db.set_profile_endpoint(&want).await {
            tracing::warn!(error = %e, "hosted: could not point kwant AI at the gateway");
        }
    }
    let have = state.db.get_profile_key(&profile.id).await.ok().flatten().map(|k| k.0);
    let key = match state.config.ai_key.as_ref() {
        Some(k) => Some(k.expose().to_string()),
        // A start without the key (it was dropped from the env file after the first one): a new
        // space takes the vault's key from a space that has it
        None if have.is_none() => vaulted_key(state).await,
        None => None,
    };
    if let Some(key) = key.filter(|k| have.as_deref() != Some(k.as_str())) {
        if let Err(e) = state.db.set_profile_key(&profile.id, &ProfileKey(key)).await {
            tracing::warn!(error = %e, "hosted: could not keep the kwant AI key in the vault");
        }
    }
    Some(profile)
}

/// `profile` on, default and first, as a new "kwant AI" is made: one a kwant brought along may be off.
async fn switched_on(state: &AppState, profile: LlmProfile) -> LlmProfile {
    if profile.enabled && profile.is_default && profile.priority == 0 {
        return profile;
    }
    let patch = LlmProfilePatch { name: None, priority: Some(0), enabled: Some(true), is_default: Some(true) };
    match state.db.update_profile(&profile.id, &patch).await {
        Ok(Some(p)) => {
            tracing::info!(space = %p.space_id, "hosted: switched the kwant AI account on");
            p
        }
        Ok(None) => profile,
        Err(e) => {
            tracing::warn!(error = %e, "hosted: could not switch the kwant AI account on");
            profile
        }
    }
}

/// The space's "kwant AI" account, when it has one.
async fn find(state: &AppState, space: &SpaceId) -> Option<LlmProfile> {
    let profiles = state.db.list_profiles(space).await.ok()?;
    profiles.into_iter().find(|p| is_hosted_account(state, p))
}

/// The gateway key some space's "kwant AI" account keeps in the vault.
async fn vaulted_key(state: &AppState) -> Option<String> {
    for space in state.db.list_spaces().await.ok()? {
        if let Some(p) = find(state, &SpaceId::new(&space.id)).await {
            if let Ok(Some(k)) = state.db.get_profile_key(&p.id).await {
                return Some(k.0);
            }
        }
    }
    None
}

/// The header the gateway puts the month's state in (`normal`, `light`, `paused`; spec §7.2).
pub const STATE_HEADER: &str = "x-kwant-ai-state";
/// The header it adds while the switch for every kwant is on (`light`, `paused`).
pub const FLEET_HEADER: &str = "x-kwant-ai-fleet";

/// Whether the gateway's last answer said calls run on the light setting. A hosted kwant is one
/// person's, so the whole process shares it; it starts normal and follows every answer.
static LIGHT: AtomicBool = AtomicBool::new(false);

/// Notes the setting from an answer of the gateway's, when it says one: light when this kwant's
/// own month is, or everyone's. Only the prompt limit reads it; what is stored as the kwant's own
/// month comes from [`STATE_HEADER`] alone.
pub fn note_state(headers: &reqwest::header::HeaderMap) {
    let light = |name: &str| Some(headers.get(name)?.to_str().ok()?.trim().eq_ignore_ascii_case("light"));
    let (own, everyone) = (light(STATE_HEADER), light(FLEET_HEADER) == Some(true));
    // A pause for everyone doesn't say how the kwant's own month is
    if own.is_some() || everyone {
        LIGHT.store(own == Some(true) || everyone, Ordering::Relaxed);
    }
}

/// Whether calls run on the light setting, as the gateway last said (spec §7.2: a 32k prompt cap).
pub fn light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The month's state follows the gateway's last answer; an answer without the header changes nothing.
    #[test]
    fn a_light_month_is_what_the_gateway_last_said() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(STATE_HEADER, "light".parse().unwrap());
        note_state(&headers);
        assert!(light());
        note_state(&reqwest::header::HeaderMap::new());
        assert!(light());
        headers.insert(STATE_HEADER, "normal".parse().unwrap());
        note_state(&headers);
        assert!(!light());
        // The switch for everyone counts too, whatever the kwant's own month says
        headers.insert(FLEET_HEADER, "light".parse().unwrap());
        note_state(&headers);
        assert!(light());
        let mut paused = reqwest::header::HeaderMap::new();
        paused.insert(FLEET_HEADER, "paused".parse().unwrap());
        note_state(&paused);
        assert!(light(), "a pause for everyone says nothing about the setting");
        headers.remove(FLEET_HEADER);
        note_state(&headers);
        assert!(!light());
    }

    /// Only the gateway's own host and port count as its server, whatever the path or the case.
    #[test]
    fn a_server_is_a_host_and_a_port() {
        for same in ["https://ai.kwant.si/v1", "https://AI.kwant.si", "https://ai.kwant.si:443/other"] {
            assert!(same_server(same, DEFAULT_AI_URL), "{same}");
        }
        for other in [
            "https://ai.kwant.si:8443/v1",
            "https://kwant.si/v1",
            "https://ai.kwant.si.example.net/v1",
            "https://example.net/ai.kwant.si/v1",
            "http://127.0.0.1:4000/v1",
            "ai.kwant.si",
            "",
        ] {
            assert!(!same_server(other, DEFAULT_AI_URL), "{other}");
        }
        assert!(!same_server("", ""), "an address nobody can read is no server");
    }
}
