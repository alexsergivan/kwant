//! Popups the bot's page opens, followed by the live view and the bot's browser tools.
//!
//! "Continue with Google" (and most OAuth sign-ins) calls `window.open`: Chrome opens the sign-in
//! in a new page target whose `openerId` is the bot's page. Both the live view and the bot's
//! DevTools connection were bound to the bot's page alone, so the popup loaded where nobody could
//! see or reach it and the click seemed to do nothing. [`Popups`] watches the browser's targets
//! and keeps the chain of pages opened from the bot's page: the newest one still open is the page
//! everything acts on, and when it closes (the sign-in posted back to its opener) the page that
//! opened it is in front again. A page opened by anything else (another bot's tab, the browser's
//! own UI) is never followed.
use serde_json::{json, Value};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::watch;

/// The most popups followed at once, so a page that keeps opening windows can't grow the chain.
pub const MAX_OPEN: usize = 8;

/// The bot's page and the pages opened from it, oldest first.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Chain {
    home: Option<String>,
    open: Vec<String>,
}

impl Chain {
    /// The bot's own page. A different one starts a new chain. `true` when it changed.
    pub fn set_home(&mut self, target: &str) -> bool {
        if self.home.as_deref() == Some(target) {
            return false;
        }
        self.home = Some(target.to_string());
        self.open.clear();
        true
    }

    pub fn home(&self) -> Option<&str> { self.home.as_deref() }

    /// The page in front: the newest popup still open, else the bot's page.
    pub fn active(&self) -> Option<&str> { self.open.last().map(String::as_str).or(self.home.as_deref()) }

    pub fn is_popup(&self, target: &str) -> bool { self.open.iter().any(|t| t == target) }

    /// The popups still open in this chain, oldest first. Chrome never closes them on its own
    /// once their opener navigates or closes: the caller does, with [`Popups::open_targets`].
    pub fn open_targets(&self) -> &[String] { &self.open }

    /// A page `target` opened by `opener`: followed when the bot's page or one of its popups
    /// opened it. `true` when the page in front changed.
    pub fn opened(&mut self, target: &str, opener: &str) -> bool {
        if opener.is_empty() || self.home.as_deref() == Some(target) || self.is_popup(target) {
            return false;
        }
        let ours = self.home.as_deref() == Some(opener) || self.is_popup(opener);
        if !ours || self.open.len() >= MAX_OPEN {
            return false;
        }
        self.open.push(target.to_string());
        true
    }

    /// Every page open when a watch starts, `(page, its opener)`, oldest first: the chain becomes
    /// what it would be had the watch run all along. Popups that closed meanwhile leave it, and
    /// the others are followed from the oldest, each one after the page that opened it, up to
    /// [`MAX_OPEN`] (the newest are the ones left out). `true` when the page in front changed.
    pub fn found_open(&mut self, pages: &[(String, String)]) -> bool {
        let before = self.active().map(str::to_string);
        self.open.retain(|t| pages.iter().any(|(page, _)| page == t));
        while pages.iter().any(|(page, opener)| self.opened(page, opener)) {}
        before.as_deref() != self.active()
    }

    /// A page closed. A popup leaves the chain; the bot's page closing ends it. `true` when the
    /// page in front changed.
    pub fn closed(&mut self, target: &str) -> bool {
        let before = self.active().map(str::to_string);
        if self.home.as_deref() == Some(target) {
            *self = Self::default();
        } else {
            self.open.retain(|t| t != target);
        }
        before.as_deref() != self.active()
    }
}

/// The chain, kept current by a task watching the browser's targets. Every change of the page
/// in front bumps [`Self::changes`].
pub struct Popups {
    chain: std::sync::Mutex<Chain>,
    changed: watch::Sender<u64>,
    watcher: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Default for Popups {
    fn default() -> Self {
        Self { chain: Default::default(), changed: watch::channel(0).0, watcher: Default::default() }
    }
}

impl Drop for Popups {
    fn drop(&mut self) {
        if let Some(task) = self.watcher.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            task.abort();
        }
    }
}

impl Popups {
    fn with<T>(&self, f: impl FnOnce(&mut Chain) -> T) -> T {
        f(&mut self.chain.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn chain(&self) -> Chain { self.with(|c| c.clone()) }

    /// The popups still open in this chain (not the home page), oldest first.
    pub fn open_targets(&self) -> Vec<String> { self.with(|c| c.open_targets().to_vec()) }

    /// Bumped each time the page in front changes.
    pub fn changes(&self) -> watch::Receiver<u64> { self.changed.subscribe() }

    pub fn generation(&self) -> u64 { *self.changed.borrow() }

    fn bump(&self) { self.changed.send_modify(|g| *g += 1); }

    pub fn set_home(&self, target: &str) {
        if self.with(|c| c.set_home(target)) {
            self.bump();
        }
    }

    fn opened(&self, target: &str, opener: &str) {
        if self.with(|c| c.opened(target, opener)) {
            tracing::info!(target, opener, "following a popup the bot's page opened");
            self.bump();
        }
    }

    fn found_open(&self, pages: &[(String, String)]) {
        if self.with(|c| c.found_open(pages)) {
            tracing::info!(front = self.chain().active(), "following the popups already open");
            self.bump();
        }
    }

    fn closed(&self, target: &str) {
        if self.with(|c| c.closed(target)) {
            tracing::info!(target, "a followed popup closed; back to the page that opened it");
            self.bump();
        }
    }

    /// Whether a watch is running (it ends with its browser connection).
    pub fn is_watching(&self) -> bool {
        self.watcher.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|task| !task.is_finished())
    }

    /// Starts watching the browser at `browser_ws` unless a watch is running, and waits briefly
    /// until it has seen the pages already open. `newest_first`: the page ids of the browser's
    /// `/json/list`, read just before (see [`oldest_first`]).
    pub async fn watch(self: &Arc<Self>, browser_ws: String, newest_first: Vec<String>) {
        let ready = {
            let mut slot = self.watcher.lock().unwrap_or_else(|e| e.into_inner());
            if slot.as_ref().is_some_and(|task| !task.is_finished()) {
                return;
            }
            let (tx, rx) = tokio::sync::oneshot::channel();
            *slot = Some(tokio::spawn(run(Arc::downgrade(self), browser_ws, newest_first, tx)));
            rx
        };
        let _ = tokio::time::timeout(Duration::from_secs(3), ready).await;
    }
}

/// Puts the pages a new connection was told about in the order they were opened. Chrome names them
/// sorted by their random ids, which says nothing; its `/json/list` has the page opened or brought
/// to the front last first. A page missing there was opened after that list was read, so it is the
/// newest. Without a list the pages stay as Chrome named them.
fn oldest_first(pages: &mut [(String, String)], newest_first: &[String]) {
    pages.sort_by_key(|(page, _)| std::cmp::Reverse(newest_first.iter().position(|id| id == page).map_or(0, |at| at + 1)));
}

/// Follows `Target.targetCreated`/`targetInfoChanged`/`targetDestroyed` on a browser-level
/// connection. Ends when the connection or the [`Popups`] goes away; the next connect restarts it.
async fn run(popups: Weak<Popups>, browser_ws: String, newest_first: Vec<String>, ready: tokio::sync::oneshot::Sender<()>) {
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let Ok(mut ws) = super::browser::connect_cdp(&browser_ws).await else {
        tracing::debug!("popups: couldn't connect to the browser");
        return;
    };
    let discover = json!({"id": 1, "method": "Target.setDiscoverTargets", "params": {"discover": true}});
    if ws.send(Message::Text(discover.to_string())).await.is_err() {
        return;
    }
    let mut ready = Some(ready);
    // the pages already open, `(page, its opener)`: Chrome announces them all before its reply,
    // often a popup before the page that opened it
    let mut found: Vec<(String, String)> = Vec::new();
    while let Some(Ok(message)) = ws.next().await {
        let Message::Text(text) = message else { continue };
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        let Some(popups) = popups.upgrade() else { return };
        if value["id"] == 1 {
            if let Some(ready) = ready.take() {
                oldest_first(&mut found, &newest_first);
                popups.found_open(&found);
                let _ = ready.send(());
            }
            continue;
        }
        let params = &value["params"];
        match value["method"].as_str().unwrap_or_default() {
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                let info = &params["targetInfo"];
                if info["type"] == "page" {
                    let (page, opener) = (info["targetId"].as_str().unwrap_or_default(), info["openerId"].as_str().unwrap_or_default());
                    if ready.is_none() {
                        popups.opened(page, opener);
                    } else if !found.iter().any(|(known, _)| known == page) {
                        found.push((page.to_string(), opener.to_string()));
                    }
                }
            }
            "Target.targetDestroyed" | "Target.targetCrashed" => {
                let page = params["targetId"].as_str().unwrap_or_default();
                found.retain(|(known, _)| known != page);
                popups.closed(page);
            }
            _ => {}
        }
    }
}

/// `ws_url` (a page's DevTools address) pointed at another page of the same browser.
pub fn page_ws_url(ws_url: &str, target: &str) -> String {
    match ws_url.rsplit_once("/devtools/page/") {
        Some((base, _)) => format!("{base}/devtools/page/{target}"),
        None => ws_url.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain() -> Chain {
        let mut c = Chain::default();
        c.set_home("bot");
        c
    }

    #[test]
    fn a_popup_the_bots_page_opens_comes_to_the_front_and_its_close_goes_back() {
        let mut c = chain();
        assert_eq!(c.active(), Some("bot"));
        assert!(c.opened("google", "bot"));
        assert_eq!(c.active(), Some("google"));
        assert!(!c.opened("google", "bot"), "announced again (info changed): nothing new");
        assert!(c.closed("google"));
        assert_eq!(c.active(), Some("bot"));
    }

    #[test]
    fn pages_opened_by_anything_else_are_never_followed() {
        let mut c = chain();
        assert!(!c.opened("other-bots-tab", "other-bot"));
        assert!(!c.opened("new-tab", ""), "a tab nobody opened (the browser's own, a bot's new tab)");
        assert_eq!(c.active(), Some("bot"));
        assert!(!c.closed("other-bots-tab"), "its close changes nothing");
    }

    #[test]
    fn a_popup_of_a_popup_is_followed_and_closing_the_middle_one_keeps_the_newest() {
        let mut c = chain();
        assert!(c.opened("sign-in", "bot"));
        assert!(c.opened("consent", "sign-in"));
        assert_eq!(c.active(), Some("consent"));
        assert!(!c.closed("sign-in"), "the newest is still in front");
        assert!(c.closed("consent"));
        assert_eq!(c.active(), Some("bot"));
    }

    #[test]
    fn the_bots_page_closing_or_changing_ends_the_chain() {
        let mut c = chain();
        c.opened("sign-in", "bot");
        assert!(c.closed("bot"));
        assert_eq!(c.active(), None);
        let mut c = chain();
        c.opened("sign-in", "bot");
        assert!(c.set_home("another"));
        assert_eq!(c.active(), Some("another"));
        assert!(!c.set_home("another"));
    }

    #[test]
    fn a_page_that_keeps_opening_windows_is_followed_only_so_far() {
        let mut c = chain();
        for i in 0..MAX_OPEN {
            assert!(c.opened(&format!("w{i}"), "bot"));
        }
        assert!(!c.opened("one-too-many", "bot"));
        assert_eq!(c.active(), Some(format!("w{}", MAX_OPEN - 1).as_str()));
    }

    fn pages(named: &[(&str, &str)]) -> Vec<(String, String)> {
        named.iter().map(|(page, opener)| (page.to_string(), opener.to_string())).collect()
    }

    fn ids(newest_first: &[&str]) -> Vec<String> { newest_first.iter().map(|id| id.to_string()).collect() }

    /// Every order `of` can be named in.
    fn orders(of: &[(String, String)]) -> Vec<Vec<(String, String)>> {
        if of.is_empty() { return vec![vec![]]; }
        (0..of.len()).flat_map(|i| {
            let mut rest = of.to_vec();
            let first = rest.remove(i);
            orders(&rest).into_iter().map(move |mut order| { order.insert(0, first.clone()); order })
        }).collect()
    }

    /// The chain a new watch makes of the pages Chrome names, with its list of them.
    fn found(named: &[(String, String)], newest_first: &[String]) -> Chain {
        let mut named = named.to_vec();
        oldest_first(&mut named, newest_first);
        let mut c = chain();
        c.found_open(&named);
        c
    }

    #[test]
    fn the_windows_already_open_are_followed_in_whatever_order_chrome_names_them() {
        let shapes: [&[(&str, &str)]; 6] = [
            &[("one", "bot"), ("two", "one")],
            &[("one", "bot"), ("two", "one"), ("three", "two")],
            &[("one", "bot"), ("two", "bot")],
            &[("one", "bot"), ("two", "bot"), ("three", "bot")],
            &[("one", "bot"), ("two", "bot"), ("three", "one")],
            &[("one", "bot"), ("two", "bot"), ("three", "two")],
        ];
        for shape in shapes {
            let mut there_all_along = chain();
            for (page, opener) in shape { there_all_along.opened(page, opener); }
            let newest_first: Vec<&str> = shape.iter().rev().map(|(page, _)| *page).chain(["bot"]).collect();
            let mut open = pages(shape);
            open.push(("bot".into(), String::new()));
            for named in orders(&open) {
                assert_eq!(found(&named, &ids(&newest_first)), there_all_along, "named {named:?}");
            }
        }
    }

    #[test]
    fn a_window_brought_to_the_front_again_is_in_front_but_never_before_the_one_it_opened() {
        let side_by_side = pages(&[("older", "bot"), ("newer", "bot"), ("bot", "")]);
        let nested = pages(&[("outer", "bot"), ("inner", "outer"), ("bot", "")]);
        for named in orders(&side_by_side) {
            assert_eq!(found(&named, &ids(&["older", "newer", "bot"])).active(), Some("older"));
        }
        for named in orders(&nested) {
            assert_eq!(found(&named, &ids(&["outer", "inner", "bot"])).active(), Some("inner"));
        }
    }

    #[test]
    fn without_a_list_openers_still_come_first_and_the_rest_stays_as_named() {
        let nested = pages(&[("three", "two"), ("two", "one"), ("one", "bot")]);
        assert_eq!(found(&nested, &[]).open_targets(), ["one", "two", "three"]);
        let side_by_side = pages(&[("b", "bot"), ("a", "bot")]);
        assert_eq!(found(&side_by_side, &[]).open_targets(), ["b", "a"]);
    }

    #[test]
    fn a_window_the_list_does_not_have_yet_is_the_newest() {
        let named = pages(&[("just-opened", "bot"), ("two", "bot"), ("one", "bot")]);
        assert_eq!(found(&named, &ids(&["two", "one", "bot"])).open_targets(), ["one", "two", "just-opened"]);
    }

    #[test]
    fn a_new_watch_forgets_the_windows_that_closed_meanwhile() {
        let mut c = chain();
        c.opened("one", "bot");
        c.opened("two", "one");
        assert!(c.found_open(&pages(&[("bot", ""), ("one", "bot")])), "the page in front changed");
        assert_eq!(c.active(), Some("one"));
        assert!(!c.found_open(&pages(&[("bot", ""), ("one", "bot")])), "nothing new");
        assert!(c.found_open(&pages(&[("bot", ""), ("one", "bot"), ("three", "one")])));
        assert_eq!(c.open_targets(), ["one", "three"]);
    }

    #[test]
    fn of_too_many_windows_already_open_the_newest_are_left_out() {
        let names: Vec<String> = (0..MAX_OPEN + 2).map(|i| format!("w{i}")).collect();
        let named: Vec<(String, String)> = names.iter().rev().map(|w| (w.clone(), "bot".to_string())).collect();
        let newest_first: Vec<String> = names.iter().rev().cloned().collect();
        assert_eq!(found(&named, &newest_first).open_targets(), &names[..MAX_OPEN]);
    }

    #[test]
    fn windows_of_other_pages_already_open_are_never_followed() {
        let named = pages(&[("theirs-too", "theirs"), ("theirs", "other-bot"), ("other-bot", ""), ("bot", ""), ("new-tab", "")]);
        let c = found(&named, &ids(&["theirs-too", "theirs", "new-tab", "other-bot", "bot"]));
        assert_eq!(c.active(), Some("bot"));
        assert!(c.open_targets().is_empty());
    }

    /// A browser that names the inner window before the one that opened it, and says one of its
    /// windows closed, before it answers the watch.
    #[tokio::test]
    async fn a_new_watch_has_the_window_in_front_once_it_is_ready() {
        use futures::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("ws://{}/devtools/browser/x", listener.local_addr().unwrap());
        let browser = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            ws.next().await.unwrap().unwrap();
            let created = |page: &str, opener: &str| json!({"method": "Target.targetCreated", "params": {"targetInfo": {"type": "page", "targetId": page, "openerId": opener}}});
            for message in [
                created("closing", "inner"),
                created("inner", "outer"),
                created("bot", ""),
                created("outer", "bot"),
                json!({"method": "Target.targetDestroyed", "params": {"targetId": "closing"}}),
                json!({"id": 1, "result": {}}),
            ] {
                ws.send(Message::Text(message.to_string())).await.unwrap();
            }
            // held open: the watch ends with its connection
            while let Some(Ok(_)) = ws.next().await {}
        });
        let popups = Arc::new(Popups::default());
        popups.set_home("bot");
        popups.watch(address, ids(&["closing", "inner", "outer", "bot"])).await;
        assert_eq!(popups.open_targets(), ["outer", "inner"]);
        assert_eq!(popups.chain().active(), Some("inner"));
        assert!(popups.is_watching());
        browser.abort();
    }

    #[test]
    fn a_page_address_is_pointed_at_another_page() {
        assert_eq!(page_ws_url("ws://localhost:9222/devtools/page/AAA", "BBB"), "ws://localhost:9222/devtools/page/BBB");
        assert_eq!(page_ws_url("ws://localhost:9222/devtools/browser/x", "BBB"), "ws://localhost:9222/devtools/browser/x");
    }

    #[tokio::test]
    async fn every_change_of_the_page_in_front_is_announced() {
        let p = Popups::default();
        let mut changes = p.changes();
        p.set_home("bot");
        p.opened("google", "bot");
        p.opened("elsewhere", "someone");
        p.closed("google");
        assert_eq!(p.generation(), 3);
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        p.closed("not-ours");
        assert!(!changes.has_changed().unwrap());
    }
}
