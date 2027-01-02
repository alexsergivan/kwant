//! Which `/api` requests a browser page may make: kwant's own page and the person are answered as
//! before, another site only at the addresses it is meant to open (`Sec-Fetch-Site`).

use crate::common::*;
use axum::{
    body::{to_bytes, Body},
    http::{HeaderMap, Request, StatusCode},
    Router,
};
use kwnt::db::spaces::SpaceId;
use kwnt::server::auth::{ApiToken, Require};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

const TOKEN: &str = "test-api-token-0123456789";

/// How a browser marks a picture, a `no-cors` fetch and a pressed link.
const WAYS: [[(&str, &str); 2]; 3] = [
    [("sec-fetch-dest", "image"), ("sec-fetch-mode", "no-cors")],
    [("sec-fetch-dest", "empty"), ("sec-fetch-mode", "no-cors")],
    [("sec-fetch-dest", "document"), ("sec-fetch-mode", "navigate")],
];

/// How a browser marks a page it loads before anyone asked for it: a prefetch and a prerender.
const AHEAD: [&str; 2] = ["prefetch", "prefetch;prerender"];

async fn server(require: Require) -> Env {
    setup_with(move |state| state.api_token = Arc::new(ApiToken::for_tests(TOKEN, require, state.config.port))).await
}

async fn send(app: &Router, method: &str, uri: &str, headers: &[(&str, &str)]) -> (StatusCode, HeaderMap, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let (parts, body) = resp.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.unwrap();
    (parts.status, parts.headers, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn another_site_gets_no_answer_and_writes_nothing() {
    for require in [Require::Auto, Require::Never] {
        let env = server(require).await;
        let space = SpaceId::default_space();
        let archive = format!("/api/spaces/{}/move/archive", space.as_str());
        let key = env.state.config.data_dir.join("move-key.json");
        // One that only reads, and two that write when asked
        for uri in ["/api/settings", archive.as_str(), "/api/spaces/move/key"] {
            for site in ["cross-site", "same-site"] {
                for way in WAYS {
                    // From this computer, and under another name with no token: refused before the sign-in is asked
                    for host in [None, Some(("host", "kwnt.example.com"))] {
                        let mut sent = way.to_vec();
                        sent.push(("sec-fetch-site", site));
                        sent.extend(host);
                        let (s, _, body) = send(&env.app, "GET", uri, &sent).await;
                        assert_eq!(s, StatusCode::FORBIDDEN, "{require:?} {uri} {sent:?}");
                        assert_eq!(body["code"], "forbidden", "{require:?} {uri} {sent:?}: {body}");
                    }
                }
            }
        }
        // Another website can have a page fetched ahead, which the browser calls `none`
        for uri in ["/api/settings", archive.as_str(), "/api/spaces/move/key"] {
            for purpose in AHEAD {
                let sent = [("sec-fetch-dest", "document"), ("sec-fetch-mode", "navigate"), ("sec-fetch-site", "none"), ("sec-purpose", purpose)];
                let (s, _, body) = send(&env.app, "GET", uri, &sent).await;
                assert_eq!(s, StatusCode::FORBIDDEN, "{require:?} {uri} {sent:?}");
                assert_eq!(body["code"], "forbidden", "{require:?} {uri} {sent:?}: {body}");
            }
        }
        assert!(env.state.db.last_move_out(&space).await.unwrap().is_none(), "{require:?}: no row");
        assert!(!key.exists(), "{require:?}: no key");

        // kwant's own page, a typed address or a bookmark, and a caller that says nothing
        let own_ahead = [("sec-fetch-site", "same-origin"), ("sec-purpose", "prefetch")];
        // Over plain http from another machine, kwant's own page loaded ahead sends no `Sec-Fetch-Site`
        let unsaid_ahead = [("sec-purpose", "prefetch;prerender")];
        for sent in [&[("sec-fetch-site", "same-origin")][..], &own_ahead, &unsaid_ahead, &[("sec-fetch-site", "none")], &[]] {
            for uri in ["/api/settings", archive.as_str(), "/api/spaces/move/key"] {
                let (s, _, _) = send(&env.app, "GET", uri, sent).await;
                assert_eq!(s, StatusCode::OK, "{require:?} {uri} {sent:?}");
            }
        }
        assert!(env.state.db.last_move_out(&space).await.unwrap().is_some(), "{require:?}: the same request writes a row");
        assert!(key.exists(), "{require:?}");
    }
}

#[tokio::test]
async fn an_address_meant_for_another_site_opens_as_a_page_and_no_other_way() {
    for require in [Require::Auto, Require::Never] {
        let env = server(require).await;
        for uri in ["/api/mcp/oauth/callback?code=x&state=y", "/api/auth/cloud?t=x"] {
            let (today, _, _) = send(&env.app, "GET", uri, &[]).await;
            assert_ne!(today, StatusCode::FORBIDDEN, "{require:?} {uri}");
            for site in ["cross-site", "same-site"] {
                let page = [("sec-fetch-dest", "document"), ("sec-fetch-mode", "navigate"), ("sec-fetch-site", site)];
                let (s, _, _) = send(&env.app, "GET", uri, &page).await;
                assert_eq!(s, today, "{require:?} {uri} {site}");
                for way in [WAYS[0], WAYS[1]] {
                    let mut sent = way.to_vec();
                    sent.push(("sec-fetch-site", site));
                    let (s, _, _) = send(&env.app, "GET", uri, &sent).await;
                    assert_eq!(s, StatusCode::FORBIDDEN, "{require:?} {uri} {sent:?}");
                }
            }
            // Nor fetched ahead: the press that follows opens it
            for site in ["none", "cross-site", "same-site"] {
                for purpose in AHEAD {
                    let sent = [("sec-fetch-dest", "document"), ("sec-fetch-mode", "navigate"), ("sec-fetch-site", site), ("sec-purpose", purpose)];
                    let (s, _, _) = send(&env.app, "GET", uri, &sent).await;
                    assert_eq!(s, StatusCode::FORBIDDEN, "{require:?} {uri} {sent:?}");
                }
            }
        }
    }
}

#[tokio::test]
async fn an_allowed_origin_is_answered_as_before() {
    for require in [Require::Auto, Require::Never] {
        let env = server(require).await;
        // The dev page on another port of this computer
        let origin = "http://localhost:5199";
        for site in ["cross-site", "same-site"] {
            let sent = [("origin", origin), ("sec-fetch-site", site), ("sec-fetch-dest", "empty"), ("sec-fetch-mode", "cors")];
            let (s, h, _) = send(&env.app, "GET", "/api/settings", &sent).await;
            assert_eq!(s, StatusCode::OK, "{require:?} {site}");
            assert_eq!(h["access-control-allow-origin"], origin);
            let asks = [("origin", origin), ("sec-fetch-site", site), ("access-control-request-method", "GET")];
            let (s, _, _) = send(&env.app, "OPTIONS", "/api/settings", &asks).await;
            assert_eq!(s, StatusCode::NO_CONTENT, "{require:?} {site}");
        }
        // Another origin is refused by the origin check, as before
        let sent = [("origin", "http://localhost:3000"), ("sec-fetch-site", "same-site")];
        let (s, _, body) = send(&env.app, "GET", "/api/settings", &sent).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{require:?}");
        assert_eq!(body["error"], "origin not allowed", "{require:?}: {body}");
    }
}
