//! kwant Cloud E1: `POST /api/export/everything`, the person's whole kwant as one download.
//!
//! The file is what `kwnt snapshot` writes (`crate::snapshot`), locked with the passphrase in the
//! body, or open when the body says `"no_passphrase": true`. It holds every saved password and key,
//! so it always takes the person's own sign-in, on this computer too.
//!
//! Every file is opened once and the database is copied before the answer starts, so what can go
//! wrong early has a status of its own. After that a failure breaks the download off, and `kwnt
//! restore` refuses what was kept of it. Not every browser tells a page about the break: WebKit on
//! Linux takes a connection closed between two pieces for a normal end. So a page asks for
//! `"end_mark": true` and saves the file only when [`end_mark`] follows it.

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
use std::{
    cell::Cell,
    io::{self, Write},
    panic::{catch_unwind, AssertUnwindSafe},
    path::Path,
    rc::Rc,
};
use zeroize::Zeroizing;

const ONLY_YOU: &str = "Only you can export your whole kwant.";
const BAD_BODY: &str = "Send {\"passphrase\": \"…\"} or {\"no_passphrase\": true}.";
const NEITHER: &str = "Choose a passphrase, or say that you want the file without one.";
const BOTH: &str = "Choose a passphrase or no passphrase, not both.";
const BUSY: &str = "An export is already running. Wait until it is done, or stop that download.";
const FAILED: &str = "The export didn't work, and nothing was changed. kwant's log says why.";

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": message, "code": code }))).into_response()
}

/// A bot may have picked the name, so it is quoted, and what can't be seen in it is spelled out.
fn unreadable(name: &Path) -> String {
    format!("kwant can't read {name:?}, so nothing was exported. Let kwant read it or move it out of kwant's data folder, then try again.")
}

struct Wanted {
    /// How the file is to be locked; `None` is an open file.
    passphrase: Option<Passphrase>,
    /// Whether [`end_mark`] follows the file.
    end_mark: bool,
}

/// Read by hand: the usual answer to a bad body repeats what was sent, and that could be the
/// passphrase.
#[allow(clippy::result_large_err)]
fn wanted(body: &[u8]) -> Result<Wanted, Response> {
    let bad = |code: &str, message: &str| error(StatusCode::BAD_REQUEST, code, message);
    let Ok(Value::Object(mut fields)) = serde_json::from_slice(body) else {
        return Err(bad("bad_body", BAD_BODY));
    };
    let passphrase = match fields.remove("passphrase") {
        None | Some(Value::Null) => None,
        Some(Value::String(p)) => Some(Zeroizing::new(p)),
        Some(_) => return Err(bad("bad_body", BAD_BODY)),
    };
    let mut flag = |name: &str| match fields.remove(name) {
        None | Some(Value::Null) => Some(false),
        Some(Value::Bool(b)) => Some(b),
        Some(_) => None,
    };
    let (Some(open), Some(end_mark)) = (flag("no_passphrase"), flag("end_mark")) else {
        return Err(bad("bad_body", BAD_BODY));
    };
    if !fields.is_empty() {
        return Err(bad("bad_body", BAD_BODY));
    }
    let passphrase = match (passphrase, open) {
        (None, false) => return Err(bad("passphrase_missing", NEITHER)),
        (Some(_), true) => return Err(bad("passphrase_both", BOTH)),
        (None, true) => None,
        (Some(p), false) => Some(Passphrase::new(&p).map_err(|why| bad("passphrase_bad", &why))?),
    };
    Ok(Wanted {
        passphrase,
        end_mark,
    })
}

/// `POST /api/export/everything`
pub async fn export(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(r) = mcp_suggest::refuse_agent_tokens(&state, &headers, ONLY_YOU).await {
        return r;
    }
    if let Err(r) = auth::require_signed_in(&state, &headers) {
        return r;
    }
    let Wanted {
        passphrase,
        end_mark,
    } = match wanted(&body) {
        Ok(w) => w,
        Err(r) => return r,
    };
    let Ok(turn) = state.exporting.clone().try_lock_owned() else {
        return error(StatusCode::CONFLICT, "export_running", BUSY);
    };
    let dir = state.config.data_dir.clone();
    if !snapshot::has_room(&dir, crate::pocket::wall::disk_free(&state)) {
        return error(StatusCode::INSUFFICIENT_STORAGE, "disk_low", snapshot::NO_ROOM);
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
    // With the time: a browser renames a second file of the same name, and the command the app shows
    // would then open the older one
    let name = format!(
        "kwant-{}.tar{ending}",
        chrono::Local::now().format("%Y-%m-%d-%H%M%S")
    );
    let mut answer = download(end_mark, move |out| {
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

/// What follows a whole file of `bytes` bytes when the page asked for it. The page takes it off
/// again; without it, or with another number, the file isn't whole.
fn end_mark(bytes: u64) -> String {
    format!("\nkwant-export-complete:{bytes}\n")
}

/// Counts the bytes of the file on their way out.
struct Counted {
    out: ChanWriter,
    bytes: Rc<Cell<u64>>,
}

impl Write for Counted {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.out.write(buf)?;
        self.bytes.set(self.bytes.get() + n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// A body that `write` fills on a thread of its own, with [`end_mark`] after it if `mark` says so.
/// When `write` fails or panics the body ends in an error and has no mark, so the connection breaks
/// off instead of ending like a whole file. When nobody reads the body any more, `write` gets an
/// error at its next piece.
fn download(
    mark: bool,
    write: impl FnOnce(Counted) -> Result<(), String> + Send + 'static,
) -> Body {
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, io::Error>>(4);
    tokio::task::spawn_blocking(move || {
        let bytes = Rc::new(Cell::new(0));
        let out = Counted {
            out: ChanWriter::new(tx.clone()),
            bytes: bytes.clone(),
        };
        // A panic would only drop the sender, and the body would end like a whole one
        let done = catch_unwind(AssertUnwindSafe(|| write(out)))
            .unwrap_or_else(|_| Err("it panicked".into()));
        let Err(e) = done else {
            if mark {
                // Fails only when nobody reads any more
                let _ = tx.blocking_send(Ok(end_mark(bytes.get()).into()));
            }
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
    use futures::StreamExt;

    /// What arrives of a body, and whether it ended without an error.
    async fn arrives(body: Body) -> (Vec<u8>, bool) {
        let (mut got, mut pieces) = (Vec::new(), body.into_data_stream());
        while let Some(piece) = pieces.next().await {
            match piece {
                Ok(p) => got.extend_from_slice(&p),
                Err(_) => return (got, false),
            }
        }
        (got, true)
    }

    #[tokio::test]
    async fn only_a_whole_file_ends_well_and_gets_the_mark_that_was_asked_for() {
        // More than one piece, and not a round number of them
        let file = vec![7; 200_001];
        for mark in [false, true] {
            let sent = file.clone();
            let whole = download(mark, move |mut out| {
                out.write_all(&sent)
                    .and_then(|()| out.flush())
                    .map_err(|e| e.to_string())
            });
            let mut expected = file.clone();
            if mark {
                expected.extend_from_slice(b"\nkwant-export-complete:200001\n");
            }
            assert!(arrives(whole).await == (expected, true), "mark: {mark}");

            // All of the file is out, and only then something goes wrong
            for panics in [false, true] {
                let sent = file.clone();
                let broken = download(mark, move |mut out| {
                    out.write_all(&sent).and_then(|()| out.flush()).unwrap();
                    assert!(!panics, "a panic on purpose");
                    Err("no more".into())
                });
                assert!(
                    arrives(broken).await == (file.clone(), false),
                    "mark: {mark}, panics: {panics}: it must not end like a whole file"
                );
            }
        }
    }

    #[tokio::test]
    async fn a_refused_body_is_never_repeated() {
        for sent in [
            r#"{"passphrase": 4711471147}"#,
            r#"{"passphrase": ["marker-4711471147"]}"#,
            r#"{"marker-4711471147": true}"#,
            r#"{"passphrase": "marker-4711471147", "no_passphrase": true}"#,
            r#"{"passphrase": "marker-4711471147", "end_mark": "true"}"#,
            r#"{"passphrase": "marker-4711471147", "end_mark": 4711471147}"#,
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
