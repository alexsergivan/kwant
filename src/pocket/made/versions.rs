//! pa12 L5: versions of a bot-made app and the app document (plan.md section 4,
//! security-review.md sections 3 and 5, L5/brief.md).
//!
//! A version is a `made/1` spec plus, per surface (`phone`, `screen`), the bot's body markup, one
//! stylesheet and one script. When a draft is made, each surface becomes one whole document
//! ([`document`]): kwant's prelude, kwant's pocket.css, the app's style, the app's markup and the
//! app's script, all inline. The CSP hashes are taken over exactly those strings at that moment and
//! stored with the version, and the guest port serves the stored document byte for byte, so the
//! hashes always match the bytes served (a later kwant with another prelude or pocket.css changes
//! only versions made after it).
//!
//! States: `draft` → `checking` → `passed` | `failed`; only `passed` goes live, under the pocket's
//! lock, and the live one before it becomes `retired`. Rollback makes the newest earlier version
//! that passed live again; the rolled-back one becomes `failed` ("Rolled back by the person."), so
//! no later rollback picks it, and its document answers 404 like any version that isn't live. A
//! draft remembers the live version it was made from (`based_on`); a passed check makes it live by
//! itself only while that one is still live ([`go_live_if_unchanged`]), so a check never undoes a
//! rollback or replaces a newer live version. A
//! pocket keeps at most [`MAX_APP_VERSIONS`]: failed and draft ones go first, and the newest one a
//! rollback could pick is never dropped.
//!
//! The additive rule: once a pocket has guests, a version may add collections and fields, but not
//! remove a collection that has rows, remove or change the type of one of its fields, or change who
//! may read it ("start a new pocket for that"). Every change of the live version runs it, going
//! live and rolling back alike (QA F1): a rollback that would show rows to people they were hidden
//! from is refused. Rows left in the state under a name the live spec doesn't declare stay hidden
//! for good: no later version may declare that name again (QA F2).

use super::super::kits::{self, Kit};
use super::super::{snapshot, PResult, PocketError};
use super::{collections, Made};
use crate::db::pocket::{AppVersionInfo, NewAppVersion, ENDED};
pub use crate::db::pocket::{MAX_APP_VERSIONS, MAX_QUEUED_DRAFTS};
use crate::server::AppState;
use axum::http::StatusCode;
use base64::Engine;
use chrono::Utc;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Version states, as stored.
pub const DRAFT: &str = "draft";
pub const CHECKING: &str = "checking";
pub const PASSED: &str = "passed";
pub const FAILED: &str = "failed";
pub const LIVE: &str = "live";
pub const RETIRED: &str = "retired";

/// The report a rolled-back version gets (its state becomes `failed`).
pub const ROLLED_BACK: &str = "Rolled back by the person.";

/// The app's html, css and js together, per surface (plan.md section 5).
pub const MAX_SCREEN_BYTES: usize = 120 * 1024;

/// kwant's pocket.css (Mira's style guide section 2), copied byte for byte from the mockup kit's
/// build (13,240 bytes). Never edit it by hand: rebuild it there and repin [`POCKET_CSS_SHA256`].
pub const POCKET_CSS: &str = include_str!("pocket.css");
/// The pin for [`POCKET_CSS`] (CSP form of sha256 c1160680…0487).
pub const POCKET_CSS_SHA256: &str = "wRYGgOsZBVhyqVo9OvtlSLECNiMk7CQ4NF1fPNzeBIc=";

/// kwant's prelude, the first script in every app document (style guide section 3, L5/inputs.md).
/// - It removes WebRTC's constructors before any app code runs (CSP doesn't cover WebRTC).
/// - Opened outside a frame (T15), it hides the page and gives the app no `kwant`.
/// - `kwant.onState(fn)` takes only `{type:"state"}` messages from the parent page. The prelude
///   keeps the last state: `fn` registered after it came is called with it at once, and every
///   listener gets each later state once.
/// - `kwant.act(name, body)` posts `{type:"act", name, body}` to the parent.
/// - A CSP violation posts `{type:"violation", what}`, so the page can drop the frame.
/// - The field guard (security-review.md T8, pa12 should-fix #8): a `MutationObserver` on the whole
///   document removes any field the lint would have refused in the html but the app's script made
///   (an `<input>` whose type isn't one of lint.rs's M3 types, `autocomplete` other than "" or
///   "off", any `contenteditable`) and any `iframe`/`frame`/`object`/`embed` (a fresh realm whose
///   untouched DOM methods would get around the rest), and posts `{type:"violation", what:"input"}`
///   (or `"frame"`; a password field, or an `autocomplete` naming a card or a password, posts
///   `"password"` so the browser check can name it). Text typed anywhere but an allowed input or a textarea (a shadow root, CSS-made
///   editing) posts `"input"` too. `attachShadow`, `setHTMLUnsafe`, `parseHTMLUnsafe`,
///   `document.open`/`write`/`writeln` and `trustedTypes.createPolicy` throw and post their name; `designMode` stays
///   "off". The guard calls only DOM methods it took before any app code ran, so an app that
///   rewrites a prototype can't blind it. If the guard can't be set up, the prelude posts
///   `"guard"` and gives the app no `kwant` (fails closed).
/// - The link guard (made-link-guard, security-review.md section 6 "Prerender request"): a `<link>`
///   made by script can prerender, prefetch or preconnect to any host, so `createElement`,
///   `createElementNS`, `DOMImplementation.createDocument` (a second document's root) and
///   `customElements.define` with `extends` throw and post `"link"` for the local name `link`
///   (trimmed, any case, the part after a `:` too). Each is locked (non-writable,
///   non-configurable) and reads its argument once. The HTML parser can't make one either: the
///   lint refuses `<link>` in markup (M1), Trusted Types (`require-trusted-types-for`, with
///   `createPolicy` off) refuses `innerHTML` and the like, and `setHTML`, `Document.parseHTML` and
///   `execCommand` throw. With none made, there is no link to clone or import.
/// - Its last statement posts `{type:"hello"}` ([`HELLO`]).
///
/// There is no timer and nothing is posted again: the page posts each state once.
pub const PRELUDE: &str = r#"(function(){"use strict";var w=window,P=w.parent,last,has=false,fns=[];
["RTCPeerConnection","webkitRTCPeerConnection","mozRTCPeerConnection","RTCDataChannel","XSLTProcessor"].forEach(function(k){try{delete w[k]}catch(e){}});
if(w.top===w){document.documentElement.hidden=true;return}
function V(what){P.postMessage({type:"violation",what:what},"*")}
w.addEventListener("message",function(e){var d=e.data;if(e.source!==P||!d||d.type!=="state")return;last=d;has=true;
for(var i=0;i<fns.length;i++)fns[i](d)});
w.addEventListener("securitypolicyviolation",function(e){V(String(e.effectiveDirective||""))});
var O=Object;try{var D=document,E=Element.prototype,U=function(f){return Function.prototype.call.bind(f)},G=function(o,k){return U(O.getOwnPropertyDescriptor(o,k).get)},
qa=U(Document.prototype.querySelectorAll),nl=G(NodeList.prototype,"length"),it=U(NodeList.prototype.item),ga=U(E.getAttribute),ha=U(E.hasAttribute),rm=U(E.remove),
ln=G(E,"localName"),ty=G(HTMLInputElement.prototype,"type"),tt=G(HTMLTextAreaElement.prototype,"type"),tg=G(Event.prototype,"target"),pd=U(Event.prototype.preventDefault),lo=U(String.prototype.toLowerCase),tr=U(String.prototype.trim),ix=U(String.prototype.indexOf);
function T(e,f){try{return f(e)}catch(x){return""}}
function okIn(t){return t==="text"||t==="number"||t==="radio"||t==="checkbox"||t==="range"}
function bad(e){var n=ln(e),a=ga(e,"autocomplete"),t=T(e,ty);if(n==="iframe"||n==="frame"||n==="object"||n==="embed")return"frame";if(a!==null)a=lo(tr(a));if(t==="password"||(a!==null&&(ix(a,"cc-")>=0||ix(a,"password")>=0)))return"password";
if(ha(e,"contenteditable")||(a!==null&&a!==""&&a!=="off")||(t!==""&&!okIn(t)))return"input"}
function scan(){var q=qa(D,"input,[contenteditable],[autocomplete],iframe,frame,object,embed"),why,b;for(var i=0;i<nl(q);i++)if((b=bad(it(q,i)))){rm(it(q,i));if(!why||b==="password")why=b}if(why)V(why)}
new MutationObserver(scan).observe(D,{childList:true,subtree:true,attributes:true,attributeFilter:["type","autocomplete","contenteditable"]});
w.addEventListener("beforeinput",function(e){var t=tg(e);if(!okIn(T(t,ty))&&T(t,tt)!=="textarea"){pd(e);V("input")}},true);
function no(o,k){if(o)O.defineProperty(o,k,{value:function(){V(k);throw new TypeError(k+" is off in pocket apps")},writable:false,configurable:false})}
no(E,"attachShadow");no(E,"setHTMLUnsafe");no(w.ShadowRoot&&ShadowRoot.prototype,"setHTMLUnsafe");no(Document,"parseHTMLUnsafe");no(Document.prototype,"open");no(Document.prototype,"write");no(Document.prototype,"writeln");
no(w.TrustedTypePolicyFactory&&TrustedTypePolicyFactory.prototype,"createPolicy");O.defineProperty(Document.prototype,"designMode",{get:function(){return"off"},set:function(){V("designMode")},configurable:false});
no(E,"setHTML");no(w.ShadowRoot&&ShadowRoot.prototype,"setHTML");no(Document,"parseHTML");no(Document.prototype,"execCommand");
var DP=Document.prototype,DI=DOMImplementation.prototype,CR=w.CustomElementRegistry&&CustomElementRegistry.prototype,sl=U(String.prototype.slice),ce=U(DP.createElement),cn=U(DP.createElementNS),cd=U(DI.createDocument),df=CR&&U(CR.define);
function lk(s){s=lo(tr(s));var k=ix(s,":");if((k<0?s:sl(s,k+1))==="link"){V("link");throw new TypeError("link elements are off in pocket apps")}return s}
function lock(o,k,f){O.defineProperty(o,k,{value:f,writable:false,configurable:false})}
lock(DP,"createElement",function createElement(n,o){var s=""+n;lk(s);return ce(this,s,o)});
lock(DP,"createElementNS",function createElementNS(ns,n,o){var s=""+n;lk(s);return cn(this,ns,s,o)});
lock(DI,"createDocument",function createDocument(ns,n,t){var s=n===null?"":""+n;lk(s);return cd(this,ns,s,t)});
if(CR)lock(CR,"define",function define(n,c,o){var e=o==null?undefined:o["extends"];if(e!==undefined){e=""+e;lk(e)}return df(this,n,c,e===undefined?undefined:{"extends":e})})
}catch(x){V("guard");return}
O.defineProperty(w,"kwant",{value:O.freeze({
onState:function(fn){if(typeof fn!=="function")return;fns.push(fn);if(has)fn(last)},
act:function(name,body){P.postMessage({type:"act",name:String(name),body:body===undefined?null:body},"*")}})});
P.postMessage({type:"hello"},"*")})();"#;

/// What the prelude posts last, before any app code runs (pa12 should-fix #7, made-frame-guards):
/// one per document, so the page can tell a document the frame navigated to from the first one,
/// and an app that never says it is a document that didn't load. Versions made before it never
/// say it: their `view.app` has `"no_hello": true` (`crate::pocket::app_json`).
pub const HELLO: &str = r#"P.postMessage({type:"hello"},"*")"#;

/// How far into a stored document `pocket_app_live_surfaces` looks for [`HELLO`] (its `no_hello`).
/// The hello ends the prelude, so this must cover the document's head plus the whole [`PRELUDE`]
/// (4142 bytes with the link guard, over the 4096 #1644 started with); the tests hold that.
pub const HELLO_WITHIN: usize = 8192;

/// Where an app document is shown: a guest's phone or the big screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Phone,
    Screen,
}

impl Surface {
    pub fn parse(s: &str) -> Option<Surface> {
        match s {
            "phone" => Some(Surface::Phone),
            "screen" => Some(Surface::Screen),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Surface::Phone => "phone",
            Surface::Screen => "screen",
        }
    }
}

/// What the bot wrote for one surface.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Screen {
    pub html: String,
    pub css: String,
    pub js: String,
}

/// A new version: the spec and the screens (a surface with none has no document).
#[derive(Debug, Clone, Default)]
pub struct Draft {
    pub spec: Value,
    pub phone: Option<Screen>,
    pub screen: Option<Screen>,
    /// The bot that made it (its kwant id), for the person's list.
    pub made_by: Option<String>,
}

/// The CSP form of a string's sha256 (base64, no prefix).
pub fn sha256_b64(s: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(Sha256::digest(s.as_bytes()))
}

/// The four hashes of one surface's document, in document order.
#[derive(Debug, Clone, PartialEq)]
pub struct Hashes {
    pub prelude: String,
    pub pocket_css: String,
    pub app_css: String,
    pub app_js: String,
}

impl Hashes {
    pub fn to_json(&self) -> Value {
        json!({ "script": [self.prelude, self.app_js], "style": [self.pocket_css, self.app_css] })
    }

    pub fn from_json(v: &Value) -> Option<Hashes> {
        let s = |k: &str, i: usize| v[k][i].as_str().map(str::to_string);
        Some(Hashes { prelude: s("script", 0)?, app_js: s("script", 1)?, pocket_css: s("style", 0)?, app_css: s("style", 1)? })
    }
}

fn contains_ci(hay: &str, needle: &str) -> bool {
    hay.to_ascii_lowercase().contains(needle)
}

/// The text a browser hashes for an inline body: the HTML parser turns CRLF and a lone CR into LF
/// before the CSP check, so the hash is taken (and the body stored) after the same change (QA F3).
fn as_parsed(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// The app document for one surface and the hashes of its inline script and style bodies, taken
/// over exactly the strings put in (line ends made `\n` first, as a browser does). `Err` is one
/// plain sentence for the bot: a part that would end its element early (or start another), or
/// that a browser would hash differently (a NUL), is refused, so each inline body is exactly the
/// string hashed. Everything else in the code is K2's lint.
pub fn document(surface: Surface, s: &Screen) -> Result<(String, Hashes), String> {
    let name = surface.as_str();
    if s.html.len() + s.css.len() + s.js.len() > MAX_SCREEN_BYTES {
        return Err(format!("The {name} screen is bigger than 120 KB of html, css and js together."));
    }
    if contains_ci(&s.html, "<script") || contains_ci(&s.html, "<style") {
        return Err(format!("The {name} screen's html can't have a <script> or <style>: put them in js and css."));
    }
    if contains_ci(&s.css, "</style") {
        return Err(format!("The {name} screen's css can't contain \"</style\"."));
    }
    if contains_ci(&s.js, "</script") || s.js.contains("<!--") {
        return Err(format!("The {name} screen's js can't contain \"</script\" or \"<!--\"."));
    }
    if s.css.contains('\0') || s.js.contains('\0') {
        return Err(format!("The {name} screen's css and js can't contain a NUL character."));
    }
    let (css, js) = (as_parsed(&s.css), as_parsed(&s.js));
    let doc = format!(
        "<!doctype html><html data-surface=\"{name}\"><head><meta charset=\"utf-8\"><script>{PRELUDE}</script><style>{POCKET_CSS}</style><style>{css}</style></head><body>{}<script>{js}</script></body></html>",
        s.html
    );
    let hashes = Hashes { prelude: sha256_b64(PRELUDE), pocket_css: sha256_b64(POCKET_CSS), app_css: sha256_b64(&css), app_js: sha256_b64(&js) };
    Ok((doc, hashes))
}

/// security-review.md section 3's Content-Security-Policy for a document with these hashes. No
/// `'self'` anywhere: in an opaque-origin document engines differ on what it matches.
pub fn csp(h: &Hashes) -> String {
    format!(
        "sandbox allow-scripts; default-src 'none'; script-src 'sha256-{}' 'sha256-{}'; style-src 'sha256-{}' 'sha256-{}'; \
         img-src data: blob:; font-src data:; connect-src 'none'; media-src 'none'; frame-src 'none'; worker-src 'none'; \
         object-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'; require-trusted-types-for 'script'",
        h.prelude, h.app_js, h.pocket_css, h.app_css
    )
}

/// security-review.md section 3's Permissions-Policy.
pub const PERMISSIONS_POLICY: &str = "camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), bluetooth=(), hid=(), \
     publickey-credentials-get=(), publickey-credentials-create=(), clipboard-read=(), clipboard-write=(), display-capture=(), screen-wake-lock=(), \
     web-share=(), fullscreen=()";

/// The additive rule (plan.md section 4). `live` is the pocket's spec now, `next` the version about
/// to be made or go live (a rollback's target too), `state` the kit state; `has_guests` once
/// anyone has joined. `Err` is one sentence.
pub fn additive(live: &Value, next: &Value, state: &Value, has_guests: bool) -> Result<(), String> {
    if !has_guests {
        return Ok(());
    }
    for old in collections::all(live) {
        if collections::rows(state, old.name).is_empty() {
            continue;
        }
        let refuse = |what: &str| Err(format!("\"{}\" has rows, so a new version can't {what} while guests are in: start a new pocket for that.", old.name));
        let Some(new) = collections::find(next, old.name) else { return refuse("remove it") };
        if new.read != old.read {
            return refuse("change who can read it");
        }
        let empty = serde_json::Map::new();
        let new_fields = new.fields.unwrap_or(&empty);
        for (field, def) in old.fields.unwrap_or(&empty) {
            let same = new_fields.get(field).is_some_and(|d| d["type"] == def["type"] && same_of(def, d));
            if !same {
                return refuse(&format!("remove or retype its field \"{field}\""));
            }
        }
    }
    // Rows under a name the live spec doesn't declare were written under some earlier rule; the
    // live spec can't say what it was, so no version may declare that name again (fails closed)
    for (name, rows) in state["rows"].as_object().into_iter().flatten() {
        let has_rows = rows.as_array().is_some_and(|r| !r.is_empty());
        if has_rows && collections::find(live, name).is_none() && collections::find(next, name).is_some() {
            return Err(format!("\"{name}\" has rows from an earlier version, so a new version can't use that name while guests are in: start a new pocket for that."));
        }
    }
    Ok(())
}

/// A row field points at the same collection; a choice keeps every option it had (it may add some).
fn same_of(old: &Value, new: &Value) -> bool {
    match (old["of"].as_array(), new["of"].as_array()) {
        (Some(was), Some(now)) => was.iter().all(|o| now.contains(o)),
        _ => old["of"] == new["of"],
    }
}

fn bad_screen(m: String) -> PocketError {
    PocketError::new(StatusCode::BAD_REQUEST, "bad_screen", m)
}

fn not_additive(m: String) -> PocketError {
    PocketError::new(StatusCode::CONFLICT, "not_additive", m)
}

fn no_such_version() -> PocketError {
    PocketError::new(StatusCode::NOT_FOUND, "no_such_version", "That version isn't in this pocket.")
}

/// pa12 DS8 (made-draft-flood): 429 `drafts_waiting`, a sentence the bot can act on as it is.
fn drafts_waiting(waiting: &[i64]) -> PocketError {
    let names = match waiting {
        [] => String::new(),
        [one] => format!(" (version {one})"),
        [rest @ .., last] => format!(" (versions {} and {last})", rest.iter().map(i64::to_string).collect::<Vec<_>>().join(", ")),
    };
    PocketError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "drafts_waiting",
        format!(
            "This app already has {MAX_QUEUED_DRAFTS} drafts waiting for their check{names}. Check one of them, or wait for its check to \
             finish, then draft again."
        ),
    )
}

fn ended() -> PocketError {
    PocketError::new(StatusCode::GONE, "ended", "This pocket app has ended.")
}

/// The pocket, if it's a `made` one (anything else is a missing code).
async fn made_pocket(state: &AppState, code: &str) -> PResult<std::sync::Arc<super::super::Snapshot>> {
    let s = snapshot(state, code).await?.ok_or_else(PocketError::not_found)?;
    if s.row.kit != kits::MADE_ID {
        return Err(PocketError::not_found());
    }
    Ok(s)
}

/// Makes a draft version: checks the spec and the additive rule against the pocket now, builds
/// each surface's document and hashes, stores them, and drops the oldest versions past the cap.
/// Returns the new version number. Guests stay on the live version.
///
/// pa12 DS8 (made-draft-flood): at most [`MAX_QUEUED_DRAFTS`] versions of one pocket wait for
/// their check (`draft` or `checking`); the next one is a 429 `drafts_waiting` until a check ends
/// (passed or failed don't count). Counted under the pocket's lock, so two drafts at once can't
/// both slip under the cap.
pub async fn draft(state: &AppState, code: &str, d: Draft) -> PResult<i64> {
    let lock = state.pocket.lock_for(code);
    let _g = lock.lock().await;
    let s = made_pocket(state, code).await?;
    if s.row.state == ENDED {
        return Err(ended());
    }
    let mut waiting: Vec<i64> =
        state.db.pocket_app_versions(code).await?.into_iter().filter(|v| v.state == DRAFT || v.state == CHECKING).map(|v| v.version).collect();
    if waiting.len() >= MAX_QUEUED_DRAFTS {
        waiting.sort_unstable();
        return Err(drafts_waiting(&waiting));
    }
    Made.validate_spec(&d.spec).map_err(|m| PocketError::new(StatusCode::BAD_REQUEST, "bad_spec", m))?;
    additive(&s.spec, &d.spec, &s.kit_state, !s.rows.is_empty()).map_err(not_additive)?;
    let mut docs: [Option<String>; 2] = [None, None];
    let mut hashes = serde_json::Map::new();
    for (i, (surface, screen)) in [(Surface::Phone, &d.phone), (Surface::Screen, &d.screen)].into_iter().enumerate() {
        if let Some(screen) = screen {
            let (doc, h) = document(surface, screen).map_err(bad_screen)?;
            docs[i] = Some(doc);
            hashes.insert(surface.as_str().into(), h.to_json());
        }
    }
    let spec_text = serde_json::to_string(&d.spec).unwrap_or_default();
    let hashes_text = Value::Object(hashes).to_string();
    // Read under the lock rollback and go-live take, so it's the live version this draft edits
    let based_on = state.db.pocket_app_live_version(code).await?;
    let version = state
        .db
        .pocket_app_version_insert(NewAppVersion {
            code,
            spec: &spec_text,
            phone_doc: docs[0].as_deref(),
            screen_doc: docs[1].as_deref(),
            hashes: &hashes_text,
            made_by: d.made_by.as_deref(),
            now: Utc::now(),
            based_on,
        })
        .await?;
    Ok(version)
}

/// pa12 DS8: what a version shows when kwant restarted while its check ran.
pub const INTERRUPTED: &str = "The check stopped before it finished (kwant restarted). Draft it again and check it.";

/// pa12 DS8: at server start no check is running, so a version still `checking` was cut off by a
/// restart; it becomes `failed` with [`INTERRUPTED`] instead of staying `checking` for ever.
/// Returns how many were moved.
pub async fn fail_interrupted(state: &AppState) -> u64 {
    match state.db.pocket_app_versions_fail_checking(INTERRUPTED).await {
        Ok(n) => {
            if n > 0 {
                tracing::info!("pocket apps: {n} version check(s) cut off by a restart marked failed");
            }
            n
        }
        Err(e) => {
            tracing::warn!("pocket apps: couldn't mark interrupted version checks failed: {e}");
            0
        }
    }
}

/// The check's progress on a draft: `checking`, then `passed` or `failed` with its report.
/// 409 `version_moved_on` for a version that is already passed, failed, live or retired.
pub async fn set_check(state: &AppState, code: &str, version: i64, to: &str, report: Option<&str>) -> PResult<()> {
    if ![CHECKING, PASSED, FAILED].contains(&to) {
        return Err(PocketError::new(StatusCode::BAD_REQUEST, "bad_version_state", "A check sets checking, passed or failed."));
    }
    let lock = state.pocket.lock_for(code);
    let _g = lock.lock().await;
    made_pocket(state, code).await?;
    state.db.pocket_app_version(code, version).await?.ok_or_else(no_such_version)?;
    if !state.db.pocket_app_version_set_state(code, version, to, report).await? {
        return Err(PocketError::new(StatusCode::CONFLICT, "version_moved_on", "That version's check is over."));
    }
    Ok(())
}

/// Makes `version` live if `from` allows its state; checks the additive rule against the pocket now
/// (for go-live, guests may have joined since the draft; for a rollback, the target is checked
/// against the newer state, QA F1). Caller holds the lock.
async fn make_live(state: &AppState, s: &super::super::Snapshot, version: i64, from: &[&str], old: (&str, Option<&str>)) -> PResult<()> {
    let code = &s.row.code;
    let row = state.db.pocket_app_version(code, version).await?.ok_or_else(no_such_version)?;
    if !from.contains(&row.state.as_str()) {
        return Err(PocketError::new(StatusCode::CONFLICT, "not_passed", "Only a version that passed its check can go live."));
    }
    let spec: Value = serde_json::from_str(&row.spec).unwrap_or(Value::Null);
    additive(&s.spec, &spec, &s.kit_state, !s.rows.is_empty()).map_err(not_additive)?;
    let title = Made.title(&spec);
    if !state.db.pocket_app_make_live(code, version, from, old, &row.spec, &title).await? {
        return Err(PocketError::new(StatusCode::CONFLICT, "not_passed", "Only a version that passed its check can go live."));
    }
    super::super::changed(state, code).await
}

/// Makes a version that passed its check the live one. Guests' views name it as `app.version`
/// from their next state; the version before it answers 404 from then on.
pub async fn go_live(state: &AppState, code: &str, version: i64) -> PResult<()> {
    let lock = state.pocket.lock_for(code);
    let _g = lock.lock().await;
    let s = made_pocket(state, code).await?;
    if s.row.state == ENDED {
        return Err(ended());
    }
    make_live(state, &s, version, &[PASSED], (RETIRED, None)).await
}

/// What a passed check did about going live by itself ([`go_live_if_unchanged`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoLive {
    /// Nothing is live yet: going live is the bot's explicit publish.
    NothingLive,
    /// It went live in place of this version.
    Replaced(i64),
    /// The live version isn't the one it was drafted from (a rollback or a newer version went
    /// live since), so it stayed `passed`. Holds the live version now.
    LiveMoved(i64),
}

/// After a passed check (plan.md section 7): `version` goes live by itself only while the live
/// version is still the one it was drafted from (`based_on`). A row with no `based_on` (drafted
/// while nothing was live, or before the column) keeps the old rule only when it's newer than the
/// live one. The comparison and the go-live happen under the same lock as rollback, so a rollback
/// in between can't be undone. `publish` ([`go_live`]) is the explicit path and doesn't ask.
pub async fn go_live_if_unchanged(state: &AppState, code: &str, version: i64) -> PResult<AutoLive> {
    let lock = state.pocket.lock_for(code);
    let _g = lock.lock().await;
    let s = made_pocket(state, code).await?;
    if s.row.state == ENDED {
        return Err(ended());
    }
    let row = state.db.pocket_app_version(code, version).await?.ok_or_else(no_such_version)?;
    let Some(live) = state.db.pocket_app_live_version(code).await? else { return Ok(AutoLive::NothingLive) };
    let unchanged = match row.based_on {
        Some(base) => base == live,
        None => version > live,
    };
    if !unchanged {
        return Ok(AutoLive::LiveMoved(live));
    }
    make_live(state, &s, version, &[PASSED], (RETIRED, None)).await?;
    Ok(AutoLive::Replaced(live))
}

/// One tap on the card: the newest version older than the live one that passed its check (and
/// may have been live since, `retired`) becomes live; the live one becomes `failed`. Returns its
/// number; 409 `nothing_to_roll_back` when there's none, 409 `not_additive` when the target can't
/// show the rows guests wrote since under the same rules (the additive rule, QA F1), and 409
/// `live_changed` when `from` is given and isn't the live version (a double tap or a retry rolls
/// back once, QA F5).
pub async fn rollback(state: &AppState, code: &str, from: Option<i64>) -> PResult<i64> {
    let lock = state.pocket.lock_for(code);
    let _g = lock.lock().await;
    let s = made_pocket(state, code).await?;
    if s.row.state == ENDED {
        return Err(ended());
    }
    let nothing = || PocketError::new(StatusCode::CONFLICT, "nothing_to_roll_back", "There's no earlier version that passed its check.");
    let live = state.db.pocket_app_live_version(code).await?;
    if from.is_some_and(|n| live != Some(n)) {
        return Err(PocketError::new(StatusCode::CONFLICT, "live_changed", "The live version has changed since: look at the list again."));
    }
    let live = live.ok_or_else(nothing)?;
    let target = state
        .db
        .pocket_app_versions(code)
        .await?
        .into_iter()
        .find(|v| v.version < live && (v.state == PASSED || v.state == RETIRED))
        .ok_or_else(nothing)?;
    // The one rolled back is the person's "no": it never goes live again, nor back to by a later rollback
    make_live(state, &s, target.version, &[PASSED, RETIRED], (FAILED, Some(ROLLED_BACK))).await?;
    Ok(target.version)
}

/// The person's list, newest first, and the live version's number.
pub async fn list(state: &AppState, code: &str) -> PResult<(Vec<AppVersionInfo>, Option<i64>)> {
    made_pocket(state, code).await?;
    let versions = state.db.pocket_app_versions(code).await?;
    let live = versions.iter().find(|v| v.state == LIVE).map(|v| v.version);
    Ok((versions, live))
}

/// The stored document and its CSP, only for the live version and a surface it has.
pub async fn live_document(state: &AppState, code: &str, version: i64, surface: Surface) -> PResult<Option<(String, String)>> {
    let Some(row) = state.db.pocket_app_version(code, version).await? else { return Ok(None) };
    if row.state != LIVE {
        return Ok(None);
    }
    let doc = match surface {
        Surface::Phone => row.phone_doc,
        Surface::Screen => row.screen_doc,
    };
    let hashes: Value = serde_json::from_str(&row.hashes).unwrap_or(Value::Null);
    Ok(doc.zip(Hashes::from_json(&hashes[surface.as_str()])).map(|(doc, h)| (doc, csp(&h))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pocket_css_is_the_pinned_build() {
        assert_eq!(POCKET_CSS.len(), 13_240);
        assert_eq!(sha256_b64(POCKET_CSS), POCKET_CSS_SHA256);
        assert!(!contains_ci(POCKET_CSS, "</style"));
    }

    #[test]
    fn the_prelude_buffers_has_no_timer_and_ends_no_element() {
        for banned in ["setTimeout", "setInterval", "requestAnimationFrame", "</script", "<!--", "fetch", "XMLHttpRequest", "WebSocket"] {
            assert!(!PRELUDE.contains(banned), "{banned}");
        }
        // (a) a late listener is called with the held state at once; (b) each state reaches every listener once
        assert!(PRELUDE.contains("fns.push(fn);if(has)fn(last)"));
        assert!(PRELUDE.contains("last=d;has=true;\nfor(var i=0;i<fns.length;i++)fns[i](d)"));
        assert!(PRELUDE.contains("d.type!==\"state\"") && PRELUDE.contains("e.source!==P"));
        assert!(PRELUDE.contains("{type:\"act\",name:String(name)"));
        assert!(PRELUDE.contains("delete w[k]") && PRELUDE.contains("\"RTCPeerConnection\""));
        // (c) the hello is the prelude's last statement, so it comes before anything the app's own script posts
        assert!(PRELUDE.ends_with(&format!("{HELLO}}})();")), "{PRELUDE}");
        // (d) the live-version query looks for it in the first HELLO_WITHIN characters of a document
        assert!(PRELUDE.len() + 120 < HELLO_WITHIN);
    }

    #[test]
    fn the_prelude_guards_fields_made_by_script() {
        // pa12 should-fix #8 (T8): the observer watches the whole document before any app code runs
        let guard = PRELUDE.find("new MutationObserver(scan).observe(D,{childList:true,subtree:true,attributes:true,attributeFilter:[\"type\",\"autocomplete\",\"contenteditable\"]})").expect("observer");
        assert!(guard < PRELUDE.find("O.defineProperty(w,\"kwant\"").unwrap(), "the guard is up before the app gets kwant");
        // M3's input types, word for word
        assert!(PRELUDE.contains("t===\"text\"||t===\"number\"||t===\"radio\"||t===\"checkbox\"||t===\"range\""));
        assert!(PRELUDE.contains("a!==\"off\"") && PRELUDE.contains("ha(e,\"contenteditable\")"));
        // a fresh realm, a shadow root or string-built html would get around it
        assert!(PRELUDE.contains("n===\"iframe\"||n===\"frame\"||n===\"object\"||n===\"embed\""));
        for k in ["no(E,\"attachShadow\")", "no(E,\"setHTMLUnsafe\")", "no(Document,\"parseHTMLUnsafe\")", "no(Document.prototype,\"open\")", "no(Document.prototype,\"write\")", "no(Document.prototype,\"writeln\")", "\"createPolicy\")", "\"designMode\",{get:function(){return\"off\"}"] {
            assert!(PRELUDE.contains(k), "{k}");
        }
        assert!(PRELUDE.contains("writable:false,configurable:false"));
        // removed and reported as a violation, which the page turns into dropping the frame
        assert!(PRELUDE.contains("rm(it(q,i));if(!why||b===\"password\")why=b}if(why)V(why)"));
        // a password or payment-card field is named as such, so the browser check can say so (#1627 CI)
        assert!(PRELUDE.contains("if(t===\"password\"||(a!==null&&(ix(a,\"cc-\")>=0||ix(a,\"password\")>=0)))return\"password\""));
        assert!(PRELUDE.contains("function V(what){P.postMessage({type:\"violation\",what:what},\"*\")}"));
        // typing outside an allowed input or a textarea is reported too, and it fails closed
        assert!(PRELUDE.contains("w.addEventListener(\"beforeinput\""));
        assert!(PRELUDE.contains("}catch(x){V(\"guard\");return}"));
        // only DOM methods taken before app code: no live `el.remove()`/`.type` calls in the guard
        let g = &PRELUDE[PRELUDE.find("try{var D=document").unwrap()..PRELUDE.find("}catch(x){V(\"guard\")").unwrap()];
        for live in [".remove(", ".type", ".getAttribute(", ".hasAttribute(", ".querySelectorAll(", ".localName", ".target", ".length", ".item(", ".toLowerCase(", ".trim(", ".indexOf("] {
            assert!(!g.contains(live), "{live}");
        }
    }

    #[test]
    fn the_prelude_refuses_link_elements_made_by_script() {
        // made-link-guard (security-review.md section 6 "Prerender request"): every way a script gets
        // a <link> element throws before the app runs, and can't be put back
        let g = &PRELUDE[PRELUDE.find("try{var D=document").unwrap()..PRELUDE.find("}catch(x){V(\"guard\")").unwrap()];
        assert!(g.contains("function lk(s){s=lo(tr(s));var k=ix(s,\":\");if((k<0?s:sl(s,k+1))===\"link\"){V(\"link\");throw new TypeError("));
        assert!(g.contains("function lock(o,k,f){O.defineProperty(o,k,{value:f,writable:false,configurable:false})}"));
        for k in [
            "lock(DP,\"createElement\",function createElement(n,o){var s=\"\"+n;lk(s);return ce(this,s,o)})",
            "lock(DP,\"createElementNS\",function createElementNS(ns,n,o){var s=\"\"+n;lk(s);return cn(this,ns,s,o)})",
            "lock(DI,\"createDocument\",function createDocument(ns,n,t){var s=n===null?\"\":\"\"+n;lk(s);return cd(this,ns,s,t)})",
            "if(CR)lock(CR,\"define\",function define(n,c,o){var e=o==null?undefined:o[\"extends\"];if(e!==undefined){e=\"\"+e;lk(e)}",
            // the originals are taken before app code, and called without Function.prototype.call/apply
            "ce=U(DP.createElement),cn=U(DP.createElementNS),cd=U(DI.createDocument),df=CR&&U(CR.define)",
            // the parser routes Trusted Types doesn't cover (Chrome 156 kept a sanitizer-allowed <link>)
            "no(E,\"setHTML\")",
            "no(w.ShadowRoot&&ShadowRoot.prototype,\"setHTML\")",
            "no(Document,\"parseHTML\")",
            "no(Document.prototype,\"execCommand\")",
        ] {
            assert!(g.contains(k), "{k}");
        }
        assert!(!g.contains(".apply(") && !g.contains(".call(") && !g.contains(".slice("));
        // the CSP that makes innerHTML and friends refuse plain strings, which the guard leans on
        let h = Hashes { prelude: "p".into(), pocket_css: "c".into(), app_css: "a".into(), app_js: "j".into() };
        assert!(csp(&h).ends_with("require-trusted-types-for 'script'"));
    }

    fn screen() -> Screen {
        Screen { html: "<main class=\"stack\"><h1>Hi</h1></main>".into(), css: ".x{color:red}".into(), js: "kwant.onState(function(s){})".into() }
    }

    #[test]
    fn the_document_is_in_order_and_hashed_over_the_exact_strings() {
        let (doc, h) = document(Surface::Screen, &screen()).unwrap();
        assert!(doc.starts_with("<!doctype html><html data-surface=\"screen\"><head><meta charset=\"utf-8\"><script>"));
        let at = |part: &str| doc.find(part).unwrap();
        // The db reads the hello from the first HELLO_WITHIN characters (pocket_app_live_surfaces' no_hello).
        assert!(at(HELLO) + HELLO.len() <= HELLO_WITHIN);
        assert!(at(PRELUDE) < at(POCKET_CSS) && at(POCKET_CSS) < at(".x{color:red}") && at(".x{color:red}") < at("<main") && at("<main") < at("kwant.onState(function(s)"));
        assert_eq!(h.app_js, sha256_b64("kwant.onState(function(s){})"));
        assert_eq!(h.pocket_css, POCKET_CSS_SHA256);
        let c = csp(&h);
        assert_eq!(c.matches("'self'").count(), 1, "only frame-ancestors names 'self': {c}");
        assert!(c.contains("frame-ancestors 'self'") && !c.contains("font-src 'self'"));
        assert!(c.starts_with("sandbox allow-scripts; default-src 'none'; script-src 'sha256-"));
    }

    #[test]
    fn a_part_that_would_end_its_element_or_is_too_big_is_refused() {
        for (html, css, js) in [
            ("<SCRIPT>x</SCRIPT>", "", ""),
            ("<style>x</style>", "", ""),
            ("", "a{}</Style><script>x</script>", ""),
            ("", "", "var a='</script><script>x';"),
            ("", "", "<!--"),
        ] {
            let s = Screen { html: html.into(), css: css.into(), js: js.into() };
            assert!(document(Surface::Phone, &s).is_err(), "{html} {css} {js}");
        }
        let big = Screen { html: "a".repeat(MAX_SCREEN_BYTES), css: "b".into(), js: String::new() };
        assert!(document(Surface::Phone, &big).unwrap_err().contains("120 KB"));
    }

    #[test]
    fn line_ends_are_made_lf_before_hashing_and_a_nul_is_refused() {
        // A browser hashes the parsed text, where CRLF and a lone CR are LF (QA F3)
        let s = Screen { html: "<p>\r\n</p>".into(), css: "a{}\r\nb{}\rc{}".into(), js: "a();\r\nb();\rc();".into() };
        let (doc, h) = document(Surface::Phone, &s).unwrap();
        assert_eq!(h.app_js, sha256_b64("a();\nb();\nc();"));
        assert_eq!(h.app_css, sha256_b64("a{}\nb{}\nc{}"));
        assert!(doc.contains("<script>a();\nb();\nc();</script>") && doc.contains("<style>a{}\nb{}\nc{}</style>"));
        for (css, js) in [("a{}\0", ""), ("", "x=1;\0")] {
            let s = Screen { html: String::new(), css: css.into(), js: js.into() };
            assert_eq!(document(Surface::Screen, &s).unwrap_err(), "The screen screen's css and js can't contain a NUL character.");
        }
    }

    #[test]
    fn a_rollback_target_and_orphaned_rows_get_the_same_rule() {
        let rows = json!({ "rows": { "shelf": [{ "id": "r_1", "owner": "a", "values": { "title": "Emma" } }] } });
        let spec = |read: &str| json!({ "collections": { "shelf": { "read": read, "write": "guest_many", "fields": { "title": { "type": "text" } } } } });
        // QA F1: v1 everyone → v2 mine is fine while empty; back to v1 once rows exist is refused
        assert_eq!(additive(&spec("everyone"), &spec("mine"), &json!({ "rows": {} }), true), Ok(()));
        let m = additive(&spec("mine"), &spec("everyone"), &rows, true).unwrap_err();
        assert!(m.contains("change who can read it"), "{m}");
        // QA F2: rows under a name the live spec lacks can't be declared again, under any rule
        let live = json!({ "collections": { "other": { "read": "everyone", "write": "guest_one", "fields": { "t": { "type": "text" } } } } });
        let mut next = live.clone();
        next["collections"]["shelf"] = spec("everyone")["collections"]["shelf"].clone();
        let m = additive(&live, &next, &rows, true).unwrap_err();
        assert_eq!(m, "\"shelf\" has rows from an earlier version, so a new version can't use that name while guests are in: start a new pocket for that.");
        next["collections"]["shelf"]["read"] = json!("host");
        assert!(additive(&live, &next, &rows, true).is_err(), "not even a stricter rule");
        assert_eq!(additive(&live, &live, &rows, true), Ok(()), "leaving it out is fine: the rows stay hidden");
        assert_eq!(additive(&live, &next, &json!({ "rows": { "shelf": [] } }), true), Ok(()), "no rows, no orphan");
    }

    #[test]
    fn the_additive_rule_guards_collections_with_rows_once_guests_are_in() {
        let live = json!({ "collections": {
            "shelf": { "read": "everyone", "write": "guest_many", "fields": { "title": { "type": "text" }, "book": { "type": "row", "of": "shelf" }, "genre": { "type": "choice", "of": ["novel", "poetry"] } } },
            "empty": { "read": "mine", "write": "guest_one", "fields": { "t": { "type": "text" } } }
        } });
        let state = json!({ "rows": { "shelf": [{ "id": "r_1", "owner": "a", "values": { "title": "Emma" } }] } });
        let ok = json!({ "collections": {
            "shelf": { "read": "everyone", "write": "guest_one", "fields": { "title": { "type": "text", "max": 9 }, "book": { "type": "row", "of": "shelf" }, "genre": { "type": "choice", "of": ["poetry", "novel"] }, "new": { "type": "int" } } },
            "more": { "read": "mine", "write": "guest_one", "fields": { "t": { "type": "text" } } }
        } });
        assert_eq!(additive(&live, &ok, &state, true), Ok(()), "adding, and dropping an empty collection, is fine");
        let mut gone = ok.clone();
        gone["collections"].as_object_mut().unwrap().remove("shelf");
        let mut retyped = ok.clone();
        retyped["collections"]["shelf"]["fields"]["title"]["type"] = json!("int");
        let mut repointed = ok.clone();
        repointed["collections"]["shelf"]["fields"]["book"]["of"] = json!("more");
        let mut no_field = ok.clone();
        no_field["collections"]["shelf"]["fields"].as_object_mut().unwrap().remove("title");
        let mut fewer = ok.clone();
        fewer["collections"]["shelf"]["fields"]["genre"] = json!({ "type": "choice", "of": ["novel"] });
        let mut more = ok.clone();
        more["collections"]["shelf"]["fields"]["genre"] = json!({ "type": "choice", "of": ["novel", "poetry", "essay"] });
        assert_eq!(additive(&live, &more, &state, true), Ok(()), "a choice may gain options");
        let mut wider = ok.clone();
        wider["collections"]["shelf"]["read"] = json!("host");
        for next in [&gone, &retyped, &repointed, &no_field, &fewer, &wider] {
            let m = additive(&live, next, &state, true).unwrap_err();
            assert!(m.starts_with("\"shelf\" has rows") && m.ends_with("start a new pocket for that."), "{m}");
            assert_eq!(additive(&live, next, &state, false), Ok(()), "before any guest anything goes");
        }
    }
}
