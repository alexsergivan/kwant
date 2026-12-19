//! video-tools brief B: a bot makes a short video. End to end on a real install of the video maker
//! (HyperFrames, its Node and chrome-headless-shell, laid out as `<data>/video-maker`): a Custom API
//! bot against a fake OpenAI-compatible server asks for a 5 s clip; kwant renders it with the
//! network cut, encodes VP9 WebM with its own ffmpeg, posts it in the bot's chat where it plays
//! inline, and hands the bot a storyboard of what it made. A CLI engine's turn gets the storyboard
//! as images.
//!
//! Opt-in (tests/NOT_IN_CI.md): `KWANT_VIDEO_MAKER_FROM` names an installed `video-maker` folder;
//! `KWANT_VIDEO_FFMPEG_DIR`, when set, puts an ffmpeg with libvpx-vp9 first on PATH.

#[path = "support/skip.rs"]
mod skip;

mod common;

use axum::{
    body::{to_bytes, Body},
    extract::State,
    http::{Request, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use common::*;
use kwnt::drivers::RuntimeEvent;
use kwnt::server::continuity::{SelfScope, TurnOrigin};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tower::ServiceExt;

const KEY: &str = "sk-custom-video-0123456789";

const CLIP: &str = r#"<!doctype html><html><head><meta charset="utf-8"><style>
html, body { margin: 0; background: #14121f; }
#root { position: absolute; inset: 0; overflow: hidden; font-family: sans-serif; color: #f4f1ff; background: #14121f; }
.title { position: absolute; left: 220px; top: 250px; font-size: 72px; font-weight: 700; }
.bar { position: absolute; left: 224px; top: 440px; width: 0px; height: 16px; border-radius: 8px; background: #7cf2c0; }
@keyframes rise { from { transform: translateY(40px); opacity: 0; } to { transform: translateY(0px); opacity: 1; } }
@keyframes grow { from { width: 0px; } to { width: 832px; } }
#t1 { animation: rise 1s ease-out 0s 1 both; }
#bar { animation: grow 2s linear 2s 1 both; }
</style></head><body>
<div id="root" data-composition-id="main" data-start="0" data-duration="5" data-width="1280" data-height="720" data-fps="30" data-no-timeline>
  <div id="t1" class="title clip" data-start="0" data-duration="5">kwant made this</div>
  <div id="bar" class="bar clip" data-start="0" data-duration="5"></div>
</div></body></html>"#;

/// The video maker and ffmpeg for this run, or `None` (skipped) when the run didn't ask for them.
fn install(env: &Env) -> Option<()> {
    let from = skip::opt_in("KWANT_VIDEO_MAKER_FROM", "a real render with the video maker")?;
    if let Some(dir) = std::env::var_os("KWANT_VIDEO_FFMPEG_DIR") {
        let mut path = vec![std::path::PathBuf::from(dir)];
        path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        // SAFETY: edition 2021; this binary's tests touch PATH before any render reads it
        std::env::set_var("PATH", std::env::join_paths(path).unwrap());
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&from, env.state.config.data_dir.join("video-maker")).unwrap();
    assert!(kwnt::server::make_video::offered(&env.state), "{from} has node/bin/node, the hyperframes cli and chrome");
    assert!(kwnt::server::video::tools().is_some(), "ffmpeg and ffprobe on PATH");
    Some(())
}

/// Every chat request the fake model got.
type Seen = Arc<Mutex<Vec<Value>>>;

/// A fake OpenAI-compatible server: a request with no tool result yet asks kwant for the clip
/// through `kwnt_call_tool`; one with a tool result answers with that result's first line.
async fn fake_model() -> (String, Seen) {
    let seen: Seen = Arc::default();
    let app = Router::new()
        .route("/v1/models", get(|| async { Json(json!({"data": [{"id": "gpt-video"}]})) }))
        .route(
            "/v1/chat/completions",
            post(|State(seen): State<Seen>, Json(body): Json<Value>| async move {
                seen.lock().unwrap().push(body.clone());
                let reply = |content: String| Json(json!({"choices": [{"message": {"role": "assistant", "content": content}}], "usage": {"total_tokens": 9}})).into_response();
                let messages = body["messages"].as_array().cloned().unwrap_or_default();
                if let Some(result) = messages.iter().rev().find(|m| m["role"] == "tool") {
                    let text = result["content"].as_str().unwrap_or("").lines().next().unwrap_or("").to_string();
                    return reply(format!("Done: {text}"));
                }
                if body["stream"] == true {
                    return reply("NO TOOLS".into());
                }
                let args = json!({"name": "mcp__kwnt_tools__make_video", "arguments": {"html": CLIP, "name": "kwant clip"}});
                Json(json!({
                    "choices": [{"message": {"role": "assistant", "content": "", "tool_calls": [{
                        "id": "call_video", "type": "function",
                        "function": {"name": "kwnt_call_tool", "arguments": args.to_string()},
                    }]}}],
                    "usage": {"total_tokens": 9},
                }))
                .into_response()
            }),
        )
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (root, seen)
}

async fn turn(env: &Env, kwant: &str, prompt: &str) {
    let mut rx = env.state.event_sender.subscribe();
    send_direct(env, kwant, prompt, json!({})).await;
    tokio::time::timeout(Duration::from_secs(300), async {
        while let Ok(e) = rx.recv().await {
            if matches!(e.unscoped(), RuntimeEvent::TurnEnded { kwant_id: k, .. } if k == kwant) {
                break;
            }
        }
    })
    .await
    .expect("turn did not end");
}

async fn content(env: &Env, id: &str) -> (StatusCode, String, Vec<u8>) {
    let req = Request::builder().uri(format!("/api/attachments/{id}/content")).body(Body::empty()).unwrap();
    let resp = env.app.clone().oneshot(req).await.unwrap();
    let (parts, body) = resp.into_parts();
    let disposition = parts.headers.get("content-disposition").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    (parts.status, disposition, to_bytes(body, usize::MAX).await.unwrap().to_vec())
}

/// Codec, size and length of a video, from ffprobe.
fn probe(bytes: &[u8]) -> (String, u64, u64, f64) {
    let tools = kwnt::server::video::tools().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("v.webm");
    std::fs::write(&file, bytes).unwrap();
    let out = std::process::Command::new(&tools.ffprobe)
        .args(["-v", "error", "-select_streams", "v:0", "-count_frames", "-show_entries", "stream=codec_name,width,height,nb_read_frames:format=duration", "-of", "json"])
        .arg(&file)
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let s = &v["streams"][0];
    let frames: u64 = s["nb_read_frames"].as_str().unwrap_or("0").parse().unwrap();
    (
        s["codec_name"].as_str().unwrap_or("").to_string(),
        s["width"].as_u64().unwrap_or(0),
        s["height"].as_u64().unwrap_or(0),
        frames as f64 / 30.0,
    )
}

#[tokio::test]
async fn an_api_bot_asks_for_a_5_second_clip_and_it_plays_in_its_chat() {
    let env = setup().await;
    let Some(()) = install(&env) else { return };
    let (root, seen) = fake_model().await;
    let (s, space) = call(&env.app, "POST", "/api/spaces", Some(json!({"name": "Video", "icon": "🎬", "this_machine_enabled": false}))).await;
    assert_eq!(s, StatusCode::CREATED, "{space}");
    let space = space["id"].as_str().unwrap().to_string();
    let (s, acct) = call(
        &env.app,
        "POST",
        &format!("/api/profiles?space={space}"),
        Some(json!({"engine": "custom", "kind": "custom_api", "name": "Fake OpenAI", "protocol": "openai-chat", "base_url": format!("{root}/v1"), "api_key": KEY, "model": "gpt-video"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{acct}");
    let (s, bot) = call(
        &env.app,
        "POST",
        &format!("/api/kwants?space={space}"),
        Some(json!({"name": "Director", "title": "Video maker", "persona_prompt": "", "avatar_sprite": "s", "driver_type": "api", "preferred_model": "custom"})),
    )
    .await;
    assert!(s.is_success(), "{s} {bot}");
    let kid = bot["id"].as_str().unwrap().to_string();

    let started = std::time::Instant::now();
    turn(&env, &kid, "make a 5 second clip that says kwant made this").await;
    eprintln!("turn took {:.1} s", started.elapsed().as_secs_f64());

    let saved = env.state.db.list_messages(&kid, 20).await.unwrap();
    let reply = saved.iter().rev().find(|m| m.sender_role == "kwant" && m.text.starts_with("Done:")).map(|m| m.text.clone());
    let reply = reply.unwrap_or_else(|| panic!("no reply: {:?}", saved.iter().map(|m| &m.text).collect::<Vec<_>>()));
    assert!(reply.starts_with("Done: Made kwant clip.webm (5 s, 1280x720,"), "{reply}");

    // The clip is in the chat as a file the chat plays inline
    let card = saved
        .iter()
        .find(|m| m.meta.as_deref().is_some_and(|x| x.contains("video/webm")))
        .unwrap_or_else(|| panic!("no video in the chat: {:?}", saved.iter().map(|m| (&m.text, &m.meta)).collect::<Vec<_>>()));
    let meta: Value = serde_json::from_str(card.meta.as_deref().unwrap()).unwrap();
    assert_eq!(meta["attachments"][0]["mime"], "video/webm");
    assert_eq!(meta["attachments"][0]["name"], "kwant clip.webm");
    let id = meta["attachments"][0]["id"].as_str().unwrap();
    let (s, disposition, bytes) = content(&env, id).await;
    assert_eq!(s, StatusCode::OK);
    assert!(disposition.starts_with("inline;"), "{disposition}");
    assert_eq!(&bytes[..4], b"\x1a\x45\xdf\xa3", "a Matroska/WebM file");
    let (codec, w, h, secs) = probe(&bytes);
    assert_eq!((codec.as_str(), w, h), ("vp9", 1280, 720));
    assert!((secs - 5.0).abs() < 0.05, "{secs} s");
    eprintln!("video: {} bytes, {codec} {w}x{h}, {secs:.2} s", bytes.len());

    // The bot got back what it made: on an API engine, the storyboard's words (its sheets are images,
    // which kwant's API driver passes on as a placeholder)
    let seen = seen.lock().unwrap();
    let result = seen.iter().flat_map(|b| b["messages"].as_array().cloned().unwrap_or_default()).find(|m| m["role"] == "tool").expect("a tool result");
    let text = result["content"].as_str().unwrap();
    assert!(text.contains("check it before you tell the person it's done"), "{text}");
    assert!(text.contains("Duration 0:05.0 · 1280×720 · vp9") && text.contains("Storyboard:"), "{text}");
    assert!(text.contains("[image: image/jpeg]"), "{text}");
}

#[tokio::test]
async fn a_cli_turn_gets_the_storyboard_as_images_and_a_page_with_an_address_is_refused_before_any_render() {
    let env = setup().await;
    let Some(()) = install(&env) else { return };
    env.state.self_tools.lock().await.insert(
        "tok-video".into(),
        SelfScope {
            kwant_id: env.a.clone(),
            kwant_name: "K".into(),
            origin: Some(TurnOrigin { direct_kwant_id: Some(env.a.clone()), ..Default::default() }),
            ..Default::default()
        },
    );
    let self_call = |args: Value| {
        let app = env.app.clone();
        async move {
            let (s, v) = call_with(
                &app,
                "POST",
                "/api/mcp/self",
                Some(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "make_video", "arguments": args}})),
                &[("authorization", "Bearer tok-video")],
            )
            .await;
            assert_eq!(s, StatusCode::OK);
            v["result"].clone()
        }
    };

    let page = CLIP.replace("</body>", r#"<img src="https://example.com/x.png"></body>"#);
    let r = self_call(json!({"html": page, "name": "x"})).await;
    assert_eq!(r["isError"], true, "{r}");
    assert!(r["content"][0]["text"].as_str().unwrap().contains("outside address (https://example.com/x.png…)"), "{r}");
    assert!(messages(&env, &env.a).await.iter().all(|m| !m.meta.as_deref().unwrap_or("").contains("video/")), "nothing posted");

    let short = CLIP.replace(r#"data-duration="5" data-width="1280" data-height="720" data-fps="30""#, r#"data-duration="2" data-width="640" data-height="360" data-fps="24""#);
    let r = self_call(json!({"html": short, "name": "short"})).await;
    assert_eq!(r["isError"], false, "{r}");
    let blocks = r["content"].as_array().unwrap();
    let head = blocks[0]["text"].as_str().unwrap();
    assert!(head.starts_with("Made short.webm (2 s, 640x360,"), "{head}");
    assert!(blocks.iter().any(|b| b["type"] == "text" && b["text"].as_str().unwrap_or("").contains("Duration 0:02.0 · 640×360 · vp9")), "{r}");
    let images: Vec<&Value> = blocks.iter().filter(|b| b["type"] == "image").collect();
    assert!(!images.is_empty(), "the bot sees frames: {r}");
    assert!(images.iter().all(|b| b["mimeType"] == "image/jpeg" && b["data"].as_str().is_some_and(|d| d.len() > 1000)));
}
