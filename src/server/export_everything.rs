//! kwant Cloud E1: `POST /api/export/everything`, the person's whole kwant as one download.
//!
//! The file is what `kwnt snapshot` writes (`crate::snapshot`), locked with the passphrase in the
//! body, or open when the body says `"no_passphrase": true`. It holds every saved password and key,
//! so it always takes the person's own sign-in, on this computer too.
//!
//! Every file is opened once and the database is copied before the answer starts, so what can go
//! wrong early has a status of its own. After that a failure breaks the download off: a browser
//! then keeps no file, and `kwnt restore` refuses what another program kept.

use super::space_move::ChanWriter;
use super::{auth, mcp_suggest, AppState};
use crate::snapshot::{self, Passphrase, Source};
use axum::{
    body::{Body, Bytes},
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};
use std::{io, path::Path};
use zeroize::Zeroizing;

/// Room that must be left once the database is copied, so kwant itself can go on writing.
pub const ROOM_TO_SPARE: u64 = 256 * 1024 * 1024;

const ONLY_YOU: &str = "Only you can export your whole kwant.";
const BAD_BODY: &str = "Send {\"passphrase\": \"…\"} or {\"no_passphrase\": true}.";
const NEITHER: &str = "Choose a passphrase, or say that you want the file without one.";
const BOTH: &str = "Choose a passphrase or no passphrase, not both.";
const BUSY: &str = "An export is already running. Wait until it is done, or stop that download.";
const NO_ROOM: &str =
    "Not enough free disk space to export: kwant needs room for a copy of its database.";
const FAILED: &str = "The export didn't work, and nothing was changed. kwant's log says why.";

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": message, "code": code }))).into_response()
}

/// A bot may have picked the name, so it is quoted, and what can't be seen in it is spelled out.
fn unreadable(name: &Path) -> String {
    format!("kwant can't read {name:?}, so nothing was exported. Let kwant read it or move it out of kwant's data folder, then try again.")
}

/// How the file is to be locked; `None` is an open file. Read by hand: the usual answer to a bad
/// body repeats what was sent, and that could be the passphrase.
#[allow(clippy::result_large_err)]
fn wanted(body: &[u8]) -> Result<Option<Passphrase>, Response> {
    let bad = |code: &str, message: &str| error(StatusCode::BAD_REQUEST, code, message);
    let Ok(Value::Object(mut fields)) = serde_json::from_slice(body) else {
        return Err(bad("bad_body", BAD_BODY));
    };
    let passphrase = match fields.remove("passphrase") {
        None | Some(Value::Null) => None,
        Some(Value::String(p)) => Some(Zeroizing::new(p)),
        Some(_) => return Err(bad("bad_body", BAD_BODY)),
    };
    let open = match fields.remove("no_passphrase") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => b,
        Some(_) => return Err(bad("bad_body", BAD_BODY)),
    };
    if !fields.is_empty() {
        return Err(bad("bad_body", BAD_BODY));
    }
    match (passphrase, open) {
        (None, false) => Err(bad("passphrase_missing", NEITHER)),
        (Some(_), true) => Err(bad("passphrase_both", BOTH)),
        (None, true) => Ok(None),
        (Some(p), false) => Passphrase::new(&p)
            .map(Some)
            .map_err(|why| bad("passphrase_bad", &why)),
    }
}

/// `POST /api/export/everything`
pub async fn export(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(r) = mcp_suggest::refuse_agent_tokens(&state, &headers, ONLY_YOU).await {
        return r;
    }
    if let Err(r) = auth::require_signed_in(&state, &headers) {
        return r;
    }
    let passphrase = match wanted(&body) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let Ok(turn) = state.exporting.clone().try_lock_owned() else {
        return error(StatusCode::CONFLICT, "export_running", BUSY);
    };
    let dir = state.config.data_dir.clone();
    let need = snapshot::copy_bytes(&dir).saturating_add(ROOM_TO_SPARE);
    if crate::pocket::wall::disk_free(&state).is_some_and(|free| free < need) {
        return error(StatusCode::INSUFFICIENT_STORAGE, "disk_low", NO_ROOM);
    }
    // Off the threads that answer requests: a big database takes a while. The turn goes along, so
    // when the person leaves meanwhile, the copy is gone before another export can start
    let run = tokio::runtime::Handle::current();
    let copied = tokio::task::spawn_blocking(move || {
        // Found later, a file kwant can't read could only break the download off
        if let Err(stopped) = snapshot::check_readable(&dir) {
            tracing::warn!(error = %stopped.why, "export everything: a file can't be read");
            let sentence = unreadable(&stopped.name);
            return Err(("file_unreadable", sentence));
        }
        match run.block_on(Source::take_here(&dir)) {
            Ok(source) => Ok((source, turn)),
            Err(e) => {
                tracing::warn!(error = %e, "export everything: the database could not be copied");
                Err(("export_failed", FAILED.to_string()))
            }
        }
    })
    .await;
    let (source, turn) = match copied {
        Ok(Ok(c)) => c,
        Ok(Err((code, why))) => return error(StatusCode::INTERNAL_SERVER_ERROR, code, &why),
        Err(e) => {
            tracing::error!(error = %e, "export everything: the copy stopped");
            return error(StatusCode::INTERNAL_SERVER_ERROR, "export_failed", FAILED);
        }
    };
    let (ending, kind) = if passphrase.is_some() {
        (".age", "application/octet-stream")
    } else {
        ("", "application/x-tar")
    };
    let name = format!(
        "kwant-{}.tar{ending}",
        chrono::Local::now().format("%Y-%m-%d")
    );
    let mut answer = download(move |out| {
        let done = source.write(passphrase.as_ref(), Box::new(out));
        drop(turn);
        done
    })
    .into_response();
    let h = answer.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    answer
}

/// A body that `write` fills on a thread of its own. When it fails the body ends in an error, so
/// the connection breaks off instead of ending like a whole file. When nobody reads the body any
/// more, `write` gets an error at its next piece.
fn download(write: impl FnOnce(ChanWriter) -> Result<(), String> + Send + 'static) -> Body {
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, io::Error>>(4);
    tokio::task::spawn_blocking(move || {
        let Err(e) = write(ChanWriter::new(tx.clone())) else {
            return;
        };
        if tx.is_closed() {
            tracing::info!("export everything: the download was stopped");
            return;
        }
        tracing::warn!(error = %e, "export everything: failed, so the download was broken off");
        let _ = tx.blocking_send(Err(io::Error::other("the export failed")));
    });
    Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use std::io::Write;

    #[tokio::test]
    async fn a_failure_halfway_breaks_the_download_off() {
        let whole = download(|mut out| {
            out.write_all(&[7; 100_000])
                .and_then(|()| out.flush())
                .map_err(|e| e.to_string())
        });
        assert_eq!(to_bytes(whole, usize::MAX).await.unwrap().len(), 100_000);
        let broken = download(|mut out| {
            out.write_all(&[7; 100_000]).unwrap();
            Err("no more".into())
        });
        assert!(
            to_bytes(broken, usize::MAX).await.is_err(),
            "it must not end like a whole file"
        );
    }

    #[tokio::test]
    async fn a_refused_body_is_never_repeated() {
        for sent in [
            r#"{"passphrase": 4711471147}"#,
            r#"{"passphrase": ["marker-4711471147"]}"#,
            r#"{"marker-4711471147": true}"#,
            r#"{"passphrase": "marker-4711471147", "no_passphrase": true}"#,
            r#"{"passphrase": "marker\n4711471147"}"#,
            r#""marker-4711471147""#,
            r#"{"passphrase": "marker-4711471147"#,
        ] {
            let refused = wanted(sent.as_bytes()).err().expect(sent);
            assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "{sent}");
            let body = to_bytes(refused.into_body(), usize::MAX).await.unwrap();
            assert!(
                !String::from_utf8_lossy(&body).contains("4711471147"),
                "{sent}"
            );
        }
    }
}
