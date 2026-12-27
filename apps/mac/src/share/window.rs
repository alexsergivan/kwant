//! Sharing's windows and commands: the Share window (share.html), the strip (strip.html) and what
//! [`Hub`] needs from the app.
//!
//! Only those two bundled pages can turn anything on or off. capabilities/share.json grants the
//! commands to local pages in `share-*` and `strip-*` windows alone, each command looks again at
//! the address of the page that called, and which server it is about comes from the window's
//! label, never from the page.

use super::strip::Strip;
use super::{Around, Hub};
use crate::connect::{bundled, bundled_only, error};
use crate::places::Place;
use crate::target::Origin;
use crate::{links, Goto};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{
    AppHandle, LogicalPosition, Manager, Runtime, Url, Webview, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};
use tokio_tungstenite::tungstenite::http::HeaderValue;

/// A server's Share window is `share-<its address in hex>`, its strip `strip-<the same>`.
pub const SHARE_PREFIX: &str = "share-";
pub const STRIP_PREFIX: &str = "strip-";

const SHARE_SIZE: (f64, f64) = (520.0, 600.0);
/// The strip is 440 × 52; the window leaves room round it for its shadow and its slide.
const STRIP_SIZE: (f64, f64) = (460.0, 76.0);
/// Between one strip and the next.
const STRIP_GAP: f64 = 8.0;
const STRIP_EVERY: Duration = Duration::from_millis(250);
/// The page fades out in 120 ms before its window hides.
const STRIP_LEAVES: Duration = Duration::from_millis(160);

/// The app's sharing (the demos have none).
pub struct Sharing(pub Arc<Hub>);

pub(crate) fn label(prefix: &str, origin: &str) -> String {
    format!("{prefix}{}", super::store::hex(origin.as_bytes()))
}

/// The server a window of ours is about, by its label.
fn labelled(window: &str) -> Option<String> {
    let hex = window.strip_prefix(SHARE_PREFIX).or_else(|| window.strip_prefix(STRIP_PREFIX))?;
    if hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16)).collect::<Result<_, _>>();
    String::from_utf8(bytes.ok()?).ok()
}

/// The server with this address, while it is listed.
fn listed<R: Runtime>(app: &AppHandle<R>, origin: &str) -> Option<Origin> {
    crate::current(app).servers.into_iter().find(|o| o.as_str() == origin)
}

struct App<R: Runtime> {
    app: AppHandle<R>,
    poke: mpsc::Sender<()>,
    label: String,
}

impl<R: Runtime> Around for App<R> {
    fn cookie(&self, origin: &str) -> Option<HeaderValue> {
        let origin = listed(&self.app, origin)?;
        crate::read_token(&self.app, &origin)?.cookie_header()
    }

    fn changed(&self) {
        // only a note to the strip's thread: this is called from anywhere and must not block
        let _ = self.poke.send(());
    }

    fn label(&self) -> String {
        self.label.clone()
    }

    fn version(&self) -> String {
        self.app.package_info().version.to_string()
    }
}

/// The Mac's name, as System Settings has it.
fn computer_name() -> String {
    let named = cfg!(target_os = "macos")
        .then(|| std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).output().ok())
        .flatten()
        .filter(|out| out.status.success())
        .map(|out| super::strip::one_line(&String::from_utf8_lossy(&out.stdout), 60))
        .filter(|name| !name.is_empty());
    named.unwrap_or_else(|| "your Mac".to_string())
}

/// Starts sharing: ends what a crash left behind, then starts what was on.
pub fn start<R: Runtime>(app: &AppHandle<R>, data_dir: PathBuf) {
    let Ok(home) = app.path().home_dir() else {
        tracing::warn!("no home folder, so nothing can be shared");
        return;
    };
    let (poke, poked) = mpsc::channel();
    let around = Arc::new(App { app: app.clone(), poke, label: computer_name() });
    let hub = Hub::new(data_dir, home, tauri::async_runtime::handle().inner().clone(), around);
    app.manage(Sharing(hub.clone()));
    hub.start();
    let app = app.clone();
    std::thread::spawn(move || strips(&app, &hub, &poked));
}

/// Ends every shared program (the app is exiting).
pub fn stop<R: Runtime>(app: &AppHandle<R>) {
    if let Some(sharing) = app.try_state::<Sharing>() {
        sharing.0.shutdown();
    }
}

/// A server was signed out of, or (`forget`) removed from the app: its sharing ends at once.
pub fn end_server<R: Runtime>(app: &AppHandle<R>, origin: &Origin, forget: bool) {
    let Some(sharing) = app.try_state::<Sharing>() else { return };
    sharing.0.end_server(&origin.as_str(), forget);
    if !forget {
        return;
    }
    for prefix in [SHARE_PREFIX, STRIP_PREFIX] {
        if let Some(window) = app.get_webview_window(&label(prefix, &origin.as_str())) {
            let _ = window.destroy();
        }
    }
}

/// What the menu shows about sharing: a row for each signed-in server, and what it uses now.
pub fn menu<R: Runtime>(app: &AppHandle<R>, signed_in: impl Fn(&Origin) -> bool) -> Vec<crate::menu::Sharing> {
    let Some(sharing) = app.try_state::<Sharing>() else { return Vec::new() };
    let now = Instant::now();
    crate::current(app)
        .servers
        .iter()
        .filter_map(|o| {
            let using = sharing.0.menu_use(&o.as_str(), &o.host(), now);
            (signed_in(o) || using.is_some()).then(|| crate::menu::Sharing {
                origin: o.as_str(),
                host: o.host(),
                using,
            })
        })
        .collect()
}

/// A bundled page's window, which may go nowhere else.
fn page<'a, R: Runtime>(app: &'a AppHandle<R>, label: &str, file: &str) -> WebviewWindowBuilder<'a, R, AppHandle<R>> {
    let own = bundled(file);
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(file.into()))
        .on_navigation(move |url: &Url| links::is_bundled(url) && url.path() == own.path())
}

/// "Share with <host>…" in the menu.
pub fn open<R: Runtime>(app: &AppHandle<R>, origin: &str) {
    let Some(origin) = listed(app, origin) else { return };
    let name = label(SHARE_PREFIX, &origin.as_str());
    if let Some(window) = app.get_webview_window(&name) {
        crate::show(&window);
        return;
    }
    let built = page(app, &name, "share.html")
        .title(format!("Share with {}", origin.host()))
        .inner_size(SHARE_SIZE.0, SHARE_SIZE.1)
        .min_inner_size(420.0, 360.0)
        .center()
        .build();
    match built {
        Ok(window) => crate::show(&window),
        Err(e) => tracing::error!(error = %e, "couldn't open the Share window"),
    }
}

/// Stop, from the menu.
pub fn stop_share<R: Runtime>(app: &AppHandle<R>, origin: &str, share_id: &str) {
    if let Some(sharing) = app.try_state::<Sharing>() {
        sharing.0.stop(origin, share_id);
    }
}

fn build_strip<R: Runtime>(app: &AppHandle<R>, label: &str) -> Option<WebviewWindow<R>> {
    let built = page(app, label, "strip.html")
        .title("In use on this Mac")
        .inner_size(STRIP_SIZE.0, STRIP_SIZE.1)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        // never takes focus, and the first click on Stop works all the same
        .focusable(false)
        .focused(false)
        .accept_first_mouse(true)
        .visible(false)
        .build();
    built.map_err(|e| tracing::error!(error = %e, "couldn't make the strip")).ok()
}

/// Top centre, under the menu bar; `nth` strips down when another server's is up. The page keeps
/// the gap above its strip.
fn place_strip<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, nth: usize) {
    let Ok(Some(monitor)) = app.primary_monitor() else { return };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let at = area.position.to_logical::<f64>(scale);
    let width = area.size.to_logical::<f64>(scale).width;
    let _ = window.set_position(LogicalPosition::new(
        at.x + (width - STRIP_SIZE.0) / 2.0,
        at.y + nth as f64 * (52.0 + STRIP_GAP),
    ));
}

/// Puts the strips up and takes them down. A strip the person dragged stays where they put it
/// until it goes away.
fn strips<R: Runtime>(app: &AppHandle<R>, hub: &Arc<Hub>, poked: &mpsc::Receiver<()>) {
    let mut up: Vec<String> = Vec::new();
    let mut leaving: HashMap<String, Instant> = HashMap::new();
    let mut in_menu = String::new();
    loop {
        match poked.recv_timeout(STRIP_EVERY) {
            Ok(()) => while poked.try_recv().is_ok() {},
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let now = Instant::now();
        let mut shown: Vec<String> = Vec::new();
        let mut using = String::new();
        for origin in hub.origins() {
            let Some(listed) = listed(app, &origin) else { continue };
            if let Some(used) = hub.menu_use(&origin, &listed.host(), now) {
                using.push_str(&format!("{origin} {used:?}\n"));
            }
            if hub.strip(&origin, &listed.host(), now).is_some() {
                shown.push(origin);
            }
        }
        // the menu looks again as soon as its rows would read differently
        if using != in_menu {
            in_menu = using;
            crate::wake(app);
        }
        for origin in &shown {
            leaving.remove(origin);
            if up.contains(origin) {
                continue;
            }
            let name = label(STRIP_PREFIX, origin);
            let Some(window) = app.get_webview_window(&name).or_else(|| build_strip(app, &name)) else { continue };
            place_strip(app, &window, up.len());
            let _ = window.show();
            up.push(origin.clone());
        }
        up.retain(|origin| {
            if shown.contains(origin) {
                return true;
            }
            let since = *leaving.entry(origin.clone()).or_insert(now);
            if now.duration_since(since) < STRIP_LEAVES {
                return true;
            }
            leaving.remove(origin);
            if let Some(window) = app.get_webview_window(&label(STRIP_PREFIX, origin)) {
                let _ = window.hide();
            }
            false
        });
    }
}

/// The hub and the server of the window that asks, for one of our two pages.
fn asked<R: Runtime>(app: &AppHandle<R>, webview: &Webview<R>, prefix: &str) -> Result<(Arc<Hub>, Origin), Value> {
    bundled_only(webview)?;
    let origin = webview
        .label()
        .starts_with(prefix)
        .then(|| labelled(webview.label()))
        .flatten()
        .and_then(|o| listed(app, &o))
        .ok_or_else(|| error("not_allowed", "Only the app's own pages can do this.", None))?;
    let sharing = app.try_state::<Sharing>().ok_or_else(|| error("off", "Sharing isn’t available here.", None))?;
    Ok((sharing.0.clone(), origin))
}

/// Runs `work` off the async threads: it reads config files, and the sign-in from the webview.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, Value> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|_| error("failed", "kwant couldn’t do that.", None))
}

fn state_of(hub: &Hub, origin: &Origin) -> Value {
    hub.window_state(&origin.as_str(), &origin.host())
}

#[tauri::command]
pub async fn share_state<R: Runtime>(app: AppHandle<R>, webview: Webview<R>) -> Result<Value, Value> {
    let (hub, origin) = asked(&app, &webview, SHARE_PREFIX)?;
    blocking(move || state_of(&hub, &origin)).await
}

/// A switch. `id` is the row's; `shown`, needed to turn on, the stamp of the command it showed.
#[tauri::command]
pub async fn share_set<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    id: String,
    on: bool,
    shown: Option<String>,
) -> Result<Value, Value> {
    let (hub, origin) = asked(&app, &webview, SHARE_PREFIX)?;
    blocking(move || {
        if on {
            // the page always sends what it showed; no stamp matches an empty one
            let shown = shown.unwrap_or_default();
            hub.switch_on(&origin.as_str(), &id, Some(&shown)).map_err(|e| error("not_shared", e, None))?;
        } else {
            hub.switch_off(&origin.as_str(), &id);
        }
        Ok(state_of(&hub, &origin))
    })
    .await?
}

/// "Which space gets it?" then Share.
#[tauri::command]
pub async fn share_space<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    id: String,
    space: String,
) -> Result<Value, Value> {
    let (hub, origin) = asked(&app, &webview, SHARE_PREFIX)?;
    blocking(move || {
        hub.give_to_space(&origin.as_str(), &id, &space);
        state_of(&hub, &origin)
    })
    .await
}

/// "Add by command". The error says which field is empty.
#[tauri::command]
pub async fn share_add<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    name: String,
    command: String,
) -> Result<Value, Value> {
    let (hub, origin) = asked(&app, &webview, SHARE_PREFIX)?;
    blocking(move || {
        hub.add(&name, &command).map_err(|e| error("not_added", e, None))?;
        Ok(state_of(&hub, &origin))
    })
    .await?
}

#[tauri::command]
pub async fn share_remove<R: Runtime>(app: AppHandle<R>, webview: Webview<R>, id: String) -> Result<Value, Value> {
    let (hub, origin) = asked(&app, &webview, SHARE_PREFIX)?;
    blocking(move || {
        hub.remove_added(&origin.as_str(), &id);
        state_of(&hub, &origin)
    })
    .await
}

#[tauri::command]
pub async fn share_use_new<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    id: String,
    shown: String,
) -> Result<Value, Value> {
    let (hub, origin) = asked(&app, &webview, SHARE_PREFIX)?;
    blocking(move || {
        hub.use_new(&origin.as_str(), &id, &shown).map_err(|e| error("not_changed", e, None))?;
        Ok(state_of(&hub, &origin))
    })
    .await?
}

/// What a server that didn't start printed last.
#[tauri::command]
pub async fn share_details<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    id: String,
) -> Result<Option<String>, Value> {
    let (hub, origin) = asked(&app, &webview, SHARE_PREFIX)?;
    Ok(hub.details(&origin.as_str(), &id))
}

/// "Choose bots": the server's window, at this server in Plugins & MCPs.
#[tauri::command]
pub async fn share_choose_bots<R: Runtime>(app: AppHandle<R>, webview: Webview<R>, id: String) -> Result<(), Value> {
    let (hub, origin) = asked(&app, &webview, SHARE_PREFIX)?;
    let mut url = origin.page("/");
    if let Some(server) = hub.server_id(&origin.as_str(), &id) {
        url.query_pairs_mut().append_pair("plugins", &server);
    }
    crate::open_place(&app, &Place::Server(origin), Goto::Url(url));
    Ok(())
}

/// "Sign in": the server's own window shows its sign-in page.
#[tauri::command]
pub async fn share_sign_in<R: Runtime>(app: AppHandle<R>, webview: Webview<R>) -> Result<(), Value> {
    let (_, origin) = asked(&app, &webview, SHARE_PREFIX)?;
    crate::open_place(&app, &Place::Server(origin), Goto::Path("/".into()));
    Ok(())
}

/// "Update", when this app is too old for the server.
#[tauri::command]
pub async fn share_update<R: Runtime>(app: AppHandle<R>, webview: Webview<R>) -> Result<(), Value> {
    asked(&app, &webview, SHARE_PREFIX)?;
    if let Err(e) = kwnt::app_update::UpdateHub::shared().install() {
        tracing::info!(reason = e.message(), "update from the Share window not started");
    }
    crate::show_last(&app);
    Ok(())
}

#[tauri::command]
pub async fn strip_state<R: Runtime>(app: AppHandle<R>, webview: Webview<R>) -> Result<Option<Strip>, Value> {
    let (hub, origin) = asked(&app, &webview, STRIP_PREFIX)?;
    Ok(hub.strip(&origin.as_str(), &origin.host(), Instant::now()))
}

/// Stop: what the strip named when it was pressed.
#[tauri::command]
pub async fn strip_stop<R: Runtime>(app: AppHandle<R>, webview: Webview<R>, shares: Vec<String>) -> Result<(), Value> {
    let (hub, origin) = asked(&app, &webview, STRIP_PREFIX)?;
    blocking(move || {
        for share_id in shares {
            hub.stop(&origin.as_str(), &share_id);
        }
    })
    .await
}

/// "Turn back on", after Stop.
#[tauri::command]
pub async fn strip_resume<R: Runtime>(app: AppHandle<R>, webview: Webview<R>) -> Result<(), Value> {
    let (hub, origin) = asked(&app, &webview, STRIP_PREFIX)?;
    blocking(move || hub.resume(&origin.as_str())).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_s_label_names_its_server_and_nothing_else_does() {
        let origin = "https://kwant.example.com:8443";
        assert_eq!(labelled(&label(SHARE_PREFIX, origin)).as_deref(), Some(origin));
        assert_eq!(labelled(&label(STRIP_PREFIX, origin)).as_deref(), Some(origin));
        for other in ["main", "connect", "server-6874", "share-", "share-zz", "share-687", "share-+6"] {
            assert!(labelled(other).filter(|o| !o.is_empty()).is_none(), "{other}");
        }
    }
}
