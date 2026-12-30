//! named-model-on-an-own-key: on an account whose models the server has no list of, the driver matches the bot's own
//! model against the provider's list. A made-up provider that keeps the model of each call.

use super::mistral_tests::tests_turn;
use super::*;
use crate::drivers::engines::{choose_model, choose_model_near, parse_api_models, EngineId, ModelWish, Tier};
use axum::{http::StatusCode, routing::{get, post}, Json, Router};
use std::sync::{Arc, Mutex};

/// (id, created), newest first. The older Sonnet, Opus and GPT are never a tier's pick, only a name's.
const CLAUDE: [(&str, i64); 5] = [
    ("claude-sonnet-5-6", 60),
    ("claude-opus-5-6", 50),
    ("claude-haiku-5-5", 40),
    ("claude-opus-5-5", 30),
    ("claude-sonnet-5", 20),
];
const GPT: [(&str, i64); 4] = [("gpt-6.1-sol", 60), ("gpt-6.1-luna", 50), ("gpt-6.1-astra", 40), ("gpt-6-sol", 30)];
/// No model of the deep tier.
const SMALL_GPT: [(&str, i64); 2] = [("gpt-6.1-luna", 60), ("gpt-6.1-sol", 50)];

fn list(models: &[(&str, i64)]) -> Value {
    json!({"data": models.iter().map(|(id, created)| json!({"id": id, "created": created})).collect::<Vec<_>>()})
}

/// The model a turn at `effort` asks a provider for, whose model list is `models` (`None`: it doesn't load), or why
/// the turn failed. `family` is the bot's engine, "claude" or an OpenAI-style one.
async fn asked_for(family: &str, models: Option<Value>, wish: Option<ModelWish>, effort: &str) -> Result<String, String> {
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = asked.clone();
    let chat = move |Json(body): Json<Value>| async move {
        seen.lock().unwrap().push(body["model"].as_str().unwrap_or_default().to_string());
        // Both shapes at once: each side reads its own
        Json(json!({"content": [{"type": "text", "text": "Hi"}], "choices": [{"message": {"role": "assistant", "content": "Hi"}}]}))
    };
    let listing = move || async move {
        match models {
            Some(m) => (StatusCode::OK, Json(m)),
            None => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "down"}))),
        }
    };
    let app = Router::new()
        .route("/v1/models", get(listing))
        .route("/v1/messages", post(chat.clone()))
        .route("/v1/chat/completions", post(chat));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let path = if family == "claude" { "messages" } else { "chat/completions" };
    let url = format!("http://{}/v1/{path}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let mut driver = ApiDriver::new(Some("made-up-key".into()), Some(url));
    if let Some(wish) = wish {
        driver.wish_model(wish);
    }
    let mut input = tests_turn("hi");
    input.kwant.preferred_model = family.into();
    input.effort_level = Some(effort.into());
    let (tx, mut rx) = mpsc::channel(64);
    tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let out = driver.stream_turn(input, tx).await;
    let asked = asked.lock().unwrap().clone();
    match out {
        Ok(out) => {
            assert_eq!(out.text, "Hi");
            assert_eq!(asked.len(), 1, "{asked:?}");
            assert_eq!(out.model.as_ref(), asked.first(), "the reply says what ran");
            Ok(asked[0].clone())
        }
        Err(e) => {
            assert!(asked.is_empty(), "no call after {e:?}: {asked:?}");
            Err(format!("{e:?}"))
        }
    }
}

fn named(name: &str) -> Option<ModelWish> {
    Some(ModelWish::Named(name.into()))
}

#[tokio::test]
async fn a_named_model_the_provider_lists_goes_out_as_named() {
    for effort in ["low", "medium", "high"] {
        assert_eq!(asked_for("claude", Some(list(&CLAUDE)), named("claude-sonnet-5"), effort).await.unwrap(), "claude-sonnet-5");
        assert_eq!(asked_for("codex", Some(list(&GPT)), named("gpt-6-sol"), effort).await.unwrap(), "gpt-6-sol");
    }
}

/// The rule: what the server picks when it has the list, whatever the name and the effort.
#[tokio::test]
async fn a_name_gets_the_model_the_server_would_pick_from_the_same_list() {
    let cases = [
        ("claude", EngineId::AnthropicApi, list(&CLAUDE), ["sonnet", "haiku", "claude-opus-5-1", "claude-nova-9"]),
        ("codex", EngineId::OpenaiApi, list(&GPT), ["GPT-6-SOL", "gpt-5-mini", "gpt-5.5", "opus"]),
    ];
    for (family, engine, body, names) in cases {
        let models = parse_api_models(engine, &body);
        for name in names {
            for effort in ["low", "medium", "high"] {
                let server = choose_model(&models, Some(name), Tier::from_effort(effort)).unwrap().id;
                let driver = asked_for(family, Some(body.clone()), named(name), effort).await.unwrap();
                assert_eq!(driver, server, "{name} at {effort}");
            }
        }
    }
    assert_eq!(asked_for("claude", Some(list(&CLAUDE)), named("sonnet"), "low").await.unwrap(), "claude-sonnet-5-6");
}

/// A turn that moved here from another engine: the tier of the bot's model, not the effort's.
#[tokio::test]
async fn a_moved_turn_gets_the_tier_of_the_bots_model() {
    for tier in [Tier::Fast, Tier::Balanced, Tier::Deep] {
        for models in [list(&GPT), list(&SMALL_GPT)] {
            let server = choose_model_near(&parse_api_models(EngineId::OpenaiApi, &models), None, tier).unwrap().id;
            for effort in ["low", "high"] {
                let driver = asked_for("codex", Some(models.clone()), Some(ModelWish::Tier(tier)), effort).await.unwrap();
                assert_eq!(driver, server, "{tier:?} at {effort}");
            }
        }
    }
}

/// Guard: a bot that names no model runs by effort, as before.
#[tokio::test]
async fn without_a_name_the_effort_picks() {
    for (effort, claude, gpt) in [
        ("low", "claude-haiku-5-5", "gpt-6.1-luna"),
        ("medium", "claude-sonnet-5-6", "gpt-6.1-sol"),
        ("high", "claude-opus-5-6", "gpt-6.1-astra"),
    ] {
        assert_eq!(asked_for("claude", Some(list(&CLAUDE)), None, effort).await.unwrap(), claude);
        assert_eq!(asked_for("codex", Some(list(&GPT)), None, effort).await.unwrap(), gpt);
    }
}

/// Guard: without the provider's list a name changes nothing, and never goes out as it is.
#[tokio::test]
async fn a_name_changes_nothing_when_the_list_does_not_load() {
    for wish in [None, named("sonnet"), named("claude-sonnet-5"), Some(ModelWish::Tier(Tier::Fast))] {
        assert_eq!(asked_for("claude", None, wish.clone(), "low").await.unwrap(), DEFAULT_CLAUDE_MODEL, "{wish:?}");
    }
    for wish in [None, named("mistral-large-latest"), Some(ModelWish::Tier(Tier::Deep))] {
        assert_eq!(asked_for("mistral", None, wish.clone(), "low").await.unwrap(), "mistral-small-latest", "{wish:?}");
    }
    for wish in [None, named("gpt-6-sol"), Some(ModelWish::Tier(Tier::Deep))] {
        let why = asked_for("codex", None, wish.clone(), "low").await.unwrap_err();
        assert!(why.contains("its model list didn't load"), "{wish:?}: {why}");
    }
}
