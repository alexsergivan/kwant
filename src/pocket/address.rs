//! Where guests open a pocket (pa10a "stable address", pa6 "join from anywhere", plan section 7).
//! In order:
//!
//! 1. **Own https**: the `pocket_public_url` setting, an `https://` address the person already
//!    points at the guest port (their own domain or reverse proxy). Read only; kwant never
//!    changes it.
//! 2. **Tailscale Funnel**: `tailscale funnel status --json` (3 s at most, kept for 60 s) shows a
//!    funnel whose `/` proxies to the guest port. A probe only: kwant never turns Funnel on.
//! 3. **Quick tunnel** (pa6): a Cloudflare quick tunnel the person turned on for this pocket
//!    ([`super::tunnel`]). A new random address each start, so a kit that runs for weeks
//!    ([`super::kits::Kit::stable_address_only`], Secret Santa) is never offered one.
//! 4. **Same Wi-Fi**: `http://<this computer's LAN address>:<guest port>`, only when the guest
//!    listener is reachable from the network (it binds the main `host`, `127.0.0.1` by default).
//!
//! The answer (`join`, on the person's `GET /api/pockets/:code`) is
//! `{mode: "anywhere"|"wifi"|"none", anywhere_url, anywhere_kind: "https"|"funnel"|"quick"|null,
//!   wifi_url, wifi_note, quick_tunnel: bool, tunnel: {state: "off"|"starting"|"on"|"failed", url, note},
//!   telegram_url}`.
//!
//! pocket-telegram: `telegram_url` opens the pocket inside Telegram ([`telegram_url`]): the box's
//! own bot (`pocket_telegram_bot`) when it names one, else kwant's shared bot with a `k1` start
//! param built from the anywhere address ([`shared_start_param`]), else null (Same Wi-Fi only, or
//! `pocket_telegram` off). Never the `#host=` organizer key: only the join code travels.

use crate::server::AppState;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::{json, Value};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The setting with the person's own https address for the guest port.
pub const PUBLIC_URL_SETTING: &str = "pocket_public_url";
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const PROBE_KEEP: Duration = Duration::from_secs(60);
const TAILSCALE_PATHS: &[&str] = &["tailscale", "/Applications/Tailscale.app/Contents/MacOS/Tailscale", "/usr/local/bin/tailscale", "/opt/homebrew/bin/tailscale"];

/// pocket-telegram: the format version every shared-bot start param begins with.
pub const START_PARAM_PREFIX: &str = "k1";
/// pocket-telegram: the longest start param kwant builds. Telegram's docs give no limit for
/// `startapp` (only `start`: 64); tdlib checks the alphabet only since 2023, and the Mini Apps
/// platform docs say 512. A DNS name is at most 253, so every real address fits.
pub const START_PARAM_MAX: usize = 512;
/// pocket-telegram: Telegram's links, `https://t.me/<bot>?startapp=<param>`.
const TELEGRAM_LINK: &str = "https://t.me/";

/// pocket-telegram: `host[:port]` as the launcher at kwant.si/tg/ accepts it: a lowercase DNS
/// name of letters, digits and `-` in dot-separated labels (1-63 each, no `-` at either end, 253
/// at most, a letter somewhere in the last label: no IP address), and a port 1-65535 that isn't
/// 443 (written without it). IDN hosts travel as their punycode (`xn--`), as the address has it.
pub fn launcher_host(host_port: &str) -> bool {
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (host_port, None),
    };
    let port_ok = port.is_none_or(|p| {
        !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()) && !p.starts_with('0') && p.parse::<u32>().is_ok_and(|n| n <= 65535 && n != 443)
    });
    let labels: Vec<&str> = host.split('.').collect();
    let label_ok = |l: &&str| {
        (1..=63).contains(&l.len()) && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    port_ok
        && host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(label_ok)
        && labels.last().is_some_and(|l| l.bytes().any(|b| b.is_ascii_lowercase()))
}

/// pocket-telegram: the shared bot's start param for a guest link `https://host[:port]/p/<code>`:
/// `k1` + base64url(`host[:port]/<code>`) without padding (Telegram's `startapp` alphabet is
/// `A-Za-z0-9_-`). `None` for anything else: http, an IP address, a path other than `/p/<code>`,
/// a query or fragment (the `#host=` organizer key above all), user info, or a param over
/// [`START_PARAM_MAX`].
pub fn shared_start_param(guest_url: &str) -> Option<String> {
    let rest = guest_url.strip_prefix("https://")?;
    let (host_port, path) = rest.split_once('/')?;
    let code = path.strip_prefix("p/")?;
    if !super::keys::valid_code(code) {
        return None;
    }
    let host_port = host_port.strip_suffix(":443").unwrap_or(host_port);
    if !launcher_host(host_port) {
        return None;
    }
    let param = format!("{START_PARAM_PREFIX}{}", URL_SAFE_NO_PAD.encode(format!("{host_port}/{code}")));
    (param.len() <= START_PARAM_MAX).then_some(param)
}

/// pocket-telegram: what the launcher reads back from a start param, `(host[:port], code)`,
/// with the same checks [`shared_start_param`] makes. The launcher (site/tg/) does the same in JS;
/// this is its reference and the round-trip test's other half.
pub fn read_start_param(param: &str) -> Option<(String, String)> {
    if param.len() > START_PARAM_MAX {
        return None;
    }
    let b = param.strip_prefix(START_PARAM_PREFIX)?;
    let text = String::from_utf8(URL_SAFE_NO_PAD.decode(b).ok()?).ok()?;
    let (host_port, code) = text.rsplit_once('/')?;
    (launcher_host(host_port) && super::keys::valid_code(code)).then(|| (host_port.to_string(), code.to_string()))
}

/// pocket-telegram: the link that opens pocket `code` in Telegram. The box's own bot wins
/// (`t.me/<bot>?startapp=<code>`, tg-mini-app); else, with `pocket_telegram` on and a guest link
/// that works from anywhere (`https`), kwant's shared bot with a `k1` param; else `None`.
pub fn telegram_url(code: &str, own_bot: Option<&str>, on: bool, anywhere_url: Option<&str>) -> Option<String> {
    if let Some(bot) = own_bot {
        return super::keys::valid_code(code).then(|| format!("{TELEGRAM_LINK}{bot}?startapp={code}"));
    }
    if !on {
        return None;
    }
    let param = shared_start_param(anywhere_url?)?;
    Some(format!("{TELEGRAM_LINK}{}?startapp={param}", super::SHARED_TELEGRAM_BOT))
}

/// pocket-telegram: [`telegram_url`] for a guest link, with the box's settings read now.
pub async fn telegram_url_now(db: &crate::db::Database, code: &str, anywhere_url: Option<&str>) -> Option<String> {
    let own = super::telegram_bot(db).await;
    telegram_url(code, own.as_deref(), super::telegram_on(db).await, anywhere_url)
}

/// A stable `https://host[:port]` (no path, query or user info), or `None`.
pub fn clean_public_url(raw: &str) -> Option<String> {
    let t = raw.trim().trim_end_matches('/');
    let rest = t.strip_prefix("https://")?;
    let ok = !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c)) && !rest.starts_with(['.', '-', ':']);
    ok.then(|| format!("https://{}", rest.to_ascii_lowercase()))
}

/// The funnel address that reaches `port` on this computer, from `tailscale funnel status --json`
/// (the same shape as `tailscale serve status --json`): a `Web` entry `host:port` whose `/`
/// handler proxies to `127.0.0.1:<port>` or `localhost:<port>`, and `AllowFunnel[host:port]`.
pub fn funnel_url(status: &Value, port: u16) -> Option<String> {
    let web = status.get("Web")?.as_object()?;
    let allow = status.get("AllowFunnel").and_then(Value::as_object);
    let mut found: Vec<String> = web
        .iter()
        .filter(|(hp, _)| allow.and_then(|a| a.get(*hp)).and_then(Value::as_bool) == Some(true))
        .filter(|(_, w)| {
            let proxy = w.pointer("/Handlers/~1/Proxy").and_then(Value::as_str).unwrap_or("");
            let target = proxy.trim_end_matches('/').trim_start_matches("http://");
            target == format!("127.0.0.1:{port}") || target == format!("localhost:{port}") || target == port.to_string()
        })
        .filter_map(|(hp, _)| {
            let (host, p) = hp.rsplit_once(':')?;
            if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)) {
                return None;
            }
            Some(if p == "443" { format!("https://{host}") } else { format!("https://{host}:{p}") })
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

/// The Same Wi-Fi address, or why there is none. `bound` is where the guest listener listens.
pub fn wifi(bound: Option<SocketAddr>, lan_ip: Option<IpAddr>) -> (Option<String>, Option<&'static str>) {
    let Some(addr) = bound else {
        return (None, Some("listener_off"));
    };
    let ip = if addr.ip().is_unspecified() {
        match lan_ip {
            Some(ip) => ip,
            None => return (None, Some("no_network")),
        }
    } else if addr.ip().is_loopback() {
        return (None, Some("this_computer_only"));
    } else {
        addr.ip()
    };
    let host = match ip {
        IpAddr::V6(v6) => format!("[{v6}]"),
        IpAddr::V4(v4) => v4.to_string(),
    };
    (Some(format!("http://{host}:{}", addr.port())), None)
}

/// The anywhere address in order of preference: own https, then Funnel, then a quick tunnel.
/// `quick_tunnel` and `tunnel` are added by [`join`].
pub fn choose(code: &str, own: Option<&str>, funnel: Option<&str>, quick: Option<&str>, wifi_base: Option<&str>, wifi_note: Option<&str>) -> Value {
    let (anywhere, kind) = match (own, funnel, quick) {
        (Some(u), _, _) => (Some(u), Some("https")),
        (None, Some(u), _) => (Some(u), Some("funnel")),
        (None, None, Some(u)) => (Some(u), Some("quick")),
        _ => (None, None),
    };
    let link = |base: &str| format!("{base}/p/{code}");
    json!({
        "mode": if anywhere.is_some() { "anywhere" } else if wifi_base.is_some() { "wifi" } else { "none" },
        "anywhere_url": anywhere.map(link),
        "anywhere_kind": kind,
        "wifi_url": wifi_base.map(link),
        "wifi_note": wifi_note,
    })
}

/// This computer's address on the local network: the source address the system would use to
/// reach a public address (a UDP "connect" sends nothing).
fn lan_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:80").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

static FUNNEL: Mutex<Option<(Instant, u16, Option<String>)>> = Mutex::new(None);
static FUNNEL_PROBING: AtomicBool = AtomicBool::new(false);

/// The last Funnel probe for `port` while it is still fresh, without probing.
fn funnel_cached(port: u16) -> Option<Option<String>> {
    FUNNEL.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|(at, p, _)| *p == port && at.elapsed() < PROBE_KEEP).map(|(_, _, u)| u.clone())
}

async fn probe_funnel(port: u16) -> Option<String> {
    if let Some((at, p, url)) = FUNNEL.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if *p == port && at.elapsed() < PROBE_KEEP {
            return url.clone();
        }
    }
    let mut url = None;
    for bin in TAILSCALE_PATHS {
        let run = tokio::process::Command::new(bin).args(["funnel", "status", "--json"]).kill_on_drop(true).output();
        match tokio::time::timeout(PROBE_TIMEOUT, run).await {
            Ok(Ok(out)) if out.status.success() => {
                url = serde_json::from_slice::<Value>(&out.stdout).ok().and_then(|v| funnel_url(&v, port));
                break;
            }
            Ok(Ok(_)) => break,
            Ok(Err(_)) => continue,
            Err(_) => break,
        }
    }
    *FUNNEL.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), port, url.clone()));
    url
}

/// The `join` block for one pocket.
pub async fn join(state: &AppState, s: &super::Snapshot) -> Value {
    let code = s.row.code.as_str();
    let offered = super::tunnel::refusal(s).is_none();
    let quick = if offered { state.pocket.tunnel.url_for(code) } else { None };
    let tunnel = if offered { state.pocket.tunnel.view(code) } else { json!({ "state": "off", "url": null, "note": null }) };
    let own = state.db.get_setting(PUBLIC_URL_SETTING).await.ok().flatten().and_then(|u| clean_public_url(&u));
    let funnel = match (own.is_none(), super::pocket_port(&state.config)) {
        (true, Some(port)) => probe_funnel(port).await,
        _ => None,
    };
    let (wifi_base, note) = wifi(state.pocket.listener.addr(), tokio::task::spawn_blocking(lan_ip).await.ok().flatten());
    let mut j = choose(code, own.as_deref(), funnel.as_deref(), quick.as_deref(), wifi_base.as_deref(), note);
    j["quick_tunnel"] = json!(offered);
    j["tunnel"] = tunnel;
    j["telegram_url"] = json!(telegram_url_now(&state.db, code, j["anywhere_url"].as_str()).await);
    j
}

/// pocket-telegram: the anywhere guest link the way [`join`] picks it, for a guest's `/info`:
/// it never waits on a Funnel probe (it takes the last one while fresh, and starts a new one in
/// the background when there is none), so a guest page never loads slower.
pub async fn anywhere_now(state: &AppState, s: &super::Snapshot) -> Option<String> {
    let code = s.row.code.as_str();
    let quick = if super::tunnel::refusal(s).is_none() { state.pocket.tunnel.url_for(code) } else { None };
    let own = state.db.get_setting(PUBLIC_URL_SETTING).await.ok().flatten().and_then(|u| clean_public_url(&u));
    let funnel = match (own.is_none(), super::pocket_port(&state.config)) {
        (true, Some(port)) => funnel_cached(port).unwrap_or_else(|| {
            // one probe at a time, however many guests open the page
            if !FUNNEL_PROBING.swap(true, Ordering::SeqCst) {
                tokio::spawn(async move {
                    probe_funnel(port).await;
                    FUNNEL_PROBING.store(false, Ordering::SeqCst);
                });
            }
            None
        }),
        _ => None,
    };
    choose(code, own.as_deref(), funnel.as_deref(), quick.as_deref(), None, None)["anywhere_url"].as_str().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// pocket-telegram: a guest link turns into `k1` + base64url(host[:port]/code) and back, for a
    /// plain host, a port, an IDN host (punycode, as the address holds it), a Funnel host and the
    /// longest quick-tunnel and DNS names; 443 is left out; the alphabet is Telegram's.
    #[test]
    fn a_guest_link_round_trips_through_the_start_param() {
        let long_quick = format!("{}end.trycloudflare.com", "word-".repeat(12));
        let label = "x".repeat(63);
        let longest = format!("{label}.{label}.{label}.{}.com", "y".repeat(57));
        assert_eq!(longest.len(), 253);
        for (url, host) in [
            ("https://santa.example.com/p/abcdef", "santa.example.com"),
            ("https://box.example.com:8443/p/k2m9qz", "box.example.com:8443"),
            ("https://box.example.com:443/p/k2m9qz", "box.example.com"),
            ("https://xn--bcher-kva.example/p/abcdef", "xn--bcher-kva.example"),
            ("https://mac.tail1234.ts.net/p/abcdef", "mac.tail1234.ts.net"),
            ("https://bowl-cited-than-amplifier.trycloudflare.com/p/abcdef", "bowl-cited-than-amplifier.trycloudflare.com"),
            (&format!("https://{long_quick}/p/abcdef") as &str, long_quick.as_str()),
            (&format!("https://{longest}:65535/p/abcdef") as &str, &format!("{longest}:65535") as &str),
        ] {
            let p = shared_start_param(url).unwrap_or_else(|| panic!("{url}"));
            assert!(p.starts_with("k1") && p.len() <= START_PARAM_MAX, "{url}: {p}");
            assert!(p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'), "Telegram's startapp alphabet: {p}");
            let code = &url[url.len() - 6..];
            assert_eq!(read_start_param(&p), Some((host.to_string(), code.to_string())), "{url}");
        }
        // The everyday quick tunnel is past the bot `start` limit (64) but far under 512
        let p = shared_start_param("https://bowl-cited-than-amplifier.trycloudflare.com/p/abcdef").unwrap();
        assert_eq!(p.len(), 69, "{p}");
        assert_eq!(shared_start_param("https://a.example/p/abcdef").as_deref(), Some("k1YS5leGFtcGxlL2FiY2RlZg"));
    }

    /// pocket-telegram: only a guest link the launcher would open becomes a start param: never the
    /// organizer key, a query, http, an IP address, user info, an odd path or a bad code.
    #[test]
    fn only_a_plain_https_guest_link_becomes_a_start_param() {
        for bad in [
            "https://santa.example.com/p/abcdef#host=ph_secretsecretsecr",
            "https://santa.example.com/p/abcdef?x=1",
            "https://santa.example.com/p/abcdef/",
            "https://santa.example.com/p/ABCDEF",
            "https://santa.example.com/p/abcde",
            "https://santa.example.com/p/abcdei",
            "https://santa.example.com/q/abcdef",
            "https://santa.example.com/x/p/abcdef",
            "http://santa.example.com/p/abcdef",
            "http://192.168.1.20:8788/p/abcdef",
            "https://192.168.1.20/p/abcdef",
            "https://[::1]:8443/p/abcdef",
            "https://user@santa.example.com/p/abcdef",
            "https://Santa.Example.com/p/abcdef",
            "https://localhost/p/abcdef",
            "https://-x.example.com/p/abcdef",
            "https://x-.example.com/p/abcdef",
            "https://x..example.com/p/abcdef",
            "https://x.example.com:0/p/abcdef",
            "https://x.example.com:65536/p/abcdef",
            "https://x.example.com:08443/p/abcdef",
            "https://x.example.com:/p/abcdef",
            "https://x_y.example.com/p/abcdef",
            "",
        ] {
            assert_eq!(shared_start_param(bad), None, "{bad}");
        }
        let too_long = format!("https://{}.{}.{}.{}.com/p/abcdef", "x".repeat(63), "x".repeat(63), "x".repeat(63), "y".repeat(58));
        assert_eq!(shared_start_param(&too_long), None, "254 characters is past DNS");
        // What the launcher refuses to read
        for bad in ["", "k1", "k2YS5leGFtcGxlL2FiY2RlZg", "YS5leGFtcGxlL2FiY2RlZg", "k1YS5leGFtcGxlL2FiY2RlZg==", "k1!!!", &format!("k1{}", "A".repeat(600))] {
            assert_eq!(read_start_param(bad), None, "{bad}");
        }
        let evil = format!("k1{}", URL_SAFE_NO_PAD.encode("evil.example/abcdef#x"));
        assert_eq!(read_start_param(&evil), None);
        let script = format!("k1{}", URL_SAFE_NO_PAD.encode("<script>.example/abcdef"));
        assert_eq!(read_start_param(&script), None);
    }

    /// pocket-telegram: the box's own bot wins; else the shared bot, only while the switch is on and
    /// there is an anywhere link; Same Wi-Fi (http) never.
    #[test]
    fn the_telegram_link_prefers_the_own_bot_then_the_shared_one() {
        let any = "https://santa.example.com/p/abcdef";
        assert_eq!(telegram_url("abcdef", Some("kwantSantaBot"), false, None).as_deref(), Some("https://t.me/kwantSantaBot?startapp=abcdef"));
        assert_eq!(telegram_url("abcdef", Some("kwantSantaBot"), true, Some(any)).as_deref(), Some("https://t.me/kwantSantaBot?startapp=abcdef"));
        let shared = format!("https://t.me/kwantAppsBot?startapp={}", shared_start_param(any).unwrap());
        assert_eq!(telegram_url("abcdef", None, true, Some(any)), Some(shared));
        assert_eq!(telegram_url("abcdef", None, false, Some(any)), None, "switched off");
        assert_eq!(telegram_url("abcdef", None, true, None), None, "no anywhere link");
        assert_eq!(telegram_url("abcdef", None, true, Some("http://192.168.1.20:8788/p/abcdef")), None, "Same Wi-Fi");
        assert_eq!(telegram_url("abc", Some("kwantSantaBot"), true, Some(any)), None, "not a join code");
        assert_eq!(crate::pocket::SHARED_TELEGRAM_BOT, "kwantAppsBot");
    }

    #[test]
    fn own_https_only() {
        assert_eq!(clean_public_url(" https://Santa.Example.com/ ").as_deref(), Some("https://santa.example.com"));
        assert_eq!(clean_public_url("https://box.example.com:8443").as_deref(), Some("https://box.example.com:8443"));
        for bad in ["http://x.com", "https://", "https://x.com/path", "https://user@x.com", "https://x.com?a=1", "ftp://x", "https://.x"] {
            assert_eq!(clean_public_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn funnel_status_is_read_not_changed() {
        let status = json!({
            "TCP": { "443": { "HTTPS": true } },
            "Web": {
                "mac.tail1234.ts.net:443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:8788" } } },
                "mac.tail1234.ts.net:8443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:9999" } } }
            },
            "AllowFunnel": { "mac.tail1234.ts.net:443": true, "mac.tail1234.ts.net:8443": true }
        });
        assert_eq!(funnel_url(&status, 8788).as_deref(), Some("https://mac.tail1234.ts.net"));
        assert_eq!(funnel_url(&status, 9999).as_deref(), Some("https://mac.tail1234.ts.net:8443"));
        assert_eq!(funnel_url(&status, 1234), None, "a funnel to another port isn't ours");
        // Served on the tailnet but not funnelled: not "anywhere"
        let tailnet_only = json!({ "Web": { "mac.ts.net:443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:8788" } } } }, "AllowFunnel": {} });
        assert_eq!(funnel_url(&tailnet_only, 8788), None);
        // A path handler isn't the guest page's root
        let path = json!({ "Web": { "mac.ts.net:443": { "Handlers": { "/santa": { "Proxy": "http://127.0.0.1:8788" } } } }, "AllowFunnel": { "mac.ts.net:443": true } });
        assert_eq!(funnel_url(&path, 8788), None);
        assert_eq!(funnel_url(&json!({}), 8788), None);
        assert_eq!(funnel_url(&json!("garbage"), 8788), None);
    }

    #[test]
    fn same_wifi_needs_a_reachable_listener() {
        let lan: IpAddr = "192.168.1.20".parse().unwrap();
        assert_eq!(wifi(Some("0.0.0.0:8788".parse().unwrap()), Some(lan)), (Some("http://192.168.1.20:8788".into()), None));
        assert_eq!(wifi(Some("127.0.0.1:8788".parse().unwrap()), Some(lan)), (None, Some("this_computer_only")));
        assert_eq!(wifi(Some("10.0.0.5:8788".parse().unwrap()), Some(lan)), (Some("http://10.0.0.5:8788".into()), None));
        assert_eq!(wifi(Some("0.0.0.0:8788".parse().unwrap()), None), (None, Some("no_network")));
        assert_eq!(wifi(None, Some(lan)), (None, Some("listener_off")));
    }

    #[test]
    fn own_https_beats_funnel_beats_a_quick_tunnel_beats_wifi() {
        let quick = Some("https://bowl-cited-than-amplifier.trycloudflare.com");
        let j = choose("abcdef", Some("https://santa.example.com"), Some("https://mac.ts.net"), quick, Some("http://192.168.1.20:8788"), None);
        assert_eq!((j["mode"].as_str(), j["anywhere_kind"].as_str()), (Some("anywhere"), Some("https")));
        assert_eq!(j["anywhere_url"], "https://santa.example.com/p/abcdef");
        assert_eq!(j["wifi_url"], "http://192.168.1.20:8788/p/abcdef");
        let j = choose("abcdef", None, Some("https://mac.ts.net"), quick, None, Some("this_computer_only"));
        assert_eq!((j["anywhere_kind"].as_str(), j["anywhere_url"].as_str()), (Some("funnel"), Some("https://mac.ts.net/p/abcdef")));
        let j = choose("abcdef", None, None, quick, Some("http://192.168.1.20:8788"), None);
        assert_eq!((j["mode"].as_str(), j["anywhere_kind"].as_str()), (Some("anywhere"), Some("quick")));
        assert_eq!(j["anywhere_url"], "https://bowl-cited-than-amplifier.trycloudflare.com/p/abcdef");
        assert_eq!(j["wifi_url"], "http://192.168.1.20:8788/p/abcdef", "Same Wi-Fi is still offered beside it");
        let j = choose("abcdef", None, None, None, Some("http://192.168.1.20:8788"), None);
        assert_eq!((j["mode"].as_str(), j["anywhere_url"].is_null(), j["anywhere_kind"].is_null()), (Some("wifi"), true, true));
        let j = choose("abcdef", None, None, None, None, Some("this_computer_only"));
        assert_eq!((j["mode"].as_str(), j["wifi_note"].as_str()), (Some("none"), Some("this_computer_only")));
    }
}
