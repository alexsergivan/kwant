//! Fetching a calendar or contacts link (Life spec §2.1, §2.2): https only (`webcal://` becomes
//! `https://`), every hop checked with [`crate::mcp::fetch_risk::public_only`] and fetched from the
//! addresses just checked (no second lookup, so no DNS rebinding), at most 3 redirects, 5 MB, 20 s.
//! The link is a secret: it is never logged or put in an error.

use std::net::SocketAddr;
use std::time::Duration;

/// The largest body read.
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
pub const TIMEOUT_SECS: u64 = 20;
pub const MAX_REDIRECTS: usize = 3;
/// The longest link taken.
pub const MAX_URL_CHARS: usize = 2_048;
pub const USER_AGENT: &str = concat!("kwnt/", env!("CARGO_PKG_VERSION"), " (+https://kwant.si)");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetched {
    /// 304: nothing changed since the saved ETag.
    NotModified,
    Body { text: String, etag: Option<String> },
}

/// The link as kwant fetches it, or why it is refused: `https://` only, `webcal://` (and
/// `webcals://`) rewritten to `https://`, no user name or password in it.
pub fn normalize(raw: &str) -> Result<url::Url, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("Paste the calendar's link.".into());
    }
    if raw.chars().count() > MAX_URL_CHARS {
        return Err("This link is too long.".into());
    }
    let rewritten = match raw.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("webcal") || scheme.eq_ignore_ascii_case("webcals") => format!("https://{rest}"),
        _ => raw.to_string(),
    };
    let url = url::Url::parse(&rewritten).map_err(|_| "kwant can't read this link.".to_string())?;
    if url.scheme() != "https" {
        return Err("Only https:// and webcal:// links can be added.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("A link with a user name or password in it can't be added.".into());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("kwant can't tell where this link goes.".into());
    }
    Ok(url)
}

/// [`normalize`], then [`crate::mcp::fetch_risk::public_only`]: a link to this computer or a
/// private network is refused. Looks the name up, so it runs off the async threads.
pub async fn check(raw: &str) -> Result<(url::Url, String, Vec<SocketAddr>), String> {
    let url = normalize(raw)?;
    let text = url.to_string();
    let (name, addrs) = tokio::task::spawn_blocking(move || crate::mcp::fetch_risk::public_only(&text))
        .await
        .map_err(|_| "kwant couldn't check this link.".to_string())?
        .map_err(|why| format!("kwant won't fetch this link: {why}."))?;
    Ok((url, name, addrs))
}

/// GETs `raw` with `If-None-Match: etag`. Each redirect is checked again before it is followed.
pub async fn fetch(raw: &str, etag: Option<&str>) -> Result<Fetched, String> {
    let (mut url, mut name, mut addrs) = check(raw).await?;
    for hop in 0..=MAX_REDIRECTS {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(TIMEOUT_SECS))
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(&name, &addrs)
            .build()
            .map_err(|_| "kwant couldn't start the download.".to_string())?;
        let mut req = client.get(url.clone()).header(reqwest::header::ACCEPT, "text/calendar, text/vcard, text/plain;q=0.5, */*;q=0.1");
        if let Some(tag) = etag.filter(|t| !t.is_empty() && t.len() <= 200 && t.is_ascii()) {
            req = req.header(reqwest::header::IF_NONE_MATCH, tag);
        }
        let mut resp = req.send().await.map_err(|e| {
            if e.is_timeout() {
                "The calendar didn't answer in 20 seconds.".to_string()
            } else {
                "kwant couldn't reach the calendar.".to_string()
            }
        })?;
        let status = resp.status();
        if status == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(Fetched::NotModified);
        }
        if status.is_redirection() {
            if hop == MAX_REDIRECTS {
                return Err("The calendar link redirects too many times.".into());
            }
            let next = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|l| l.to_str().ok())
                .and_then(|l| url.join(l).ok())
                .ok_or_else(|| "The calendar link redirects nowhere.".to_string())?;
            (url, name, addrs) = check(next.as_str()).await?;
            continue;
        }
        if !status.is_success() {
            return Err(match status.as_u16() {
                401 | 403 => "The calendar refused the link: it may have been reset. Copy it again.".to_string(),
                404 | 410 => "The calendar link no longer works. Copy it again.".to_string(),
                s => format!("The calendar answered {s}."),
            });
        }
        if resp.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
            return Err("The calendar is larger than 5 MB.".into());
        }
        let etag = resp.headers().get(reqwest::header::ETAG).and_then(|v| v.to_str().ok()).filter(|t| t.len() <= 200).map(str::to_string);
        let mut body = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|_| "The calendar stopped answering.".to_string())? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_BYTES {
                return Err("The calendar is larger than 5 MB.".into());
            }
        }
        return Ok(Fetched::Body { text: String::from_utf8_lossy(&body).into_owned(), etag });
    }
    Err("The calendar link redirects too many times.".into())
}

/// "…a3f9": the last 4 letters or digits of the link's most token-like part (the path segment
/// with the most digits), so the person can tell two links apart without the secret being shown.
pub fn hint(url: &str) -> String {
    let path = url::Url::parse(url).map(|u| u.path().to_string()).unwrap_or_default();
    let segment = path
        .split('/')
        .filter(|s| !s.is_empty())
        .max_by_key(|s| s.chars().filter(char::is_ascii_digit).count())
        .unwrap_or_default();
    let tail: Vec<char> = segment.chars().rev().filter(char::is_ascii_alphanumeric).take(4).collect();
    format!("…{}", tail.into_iter().rev().collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webcal_becomes_https_and_http_is_refused() {
        assert_eq!(normalize("webcal://p01-caldav.icloud.com/published/2/abc").unwrap().as_str(), "https://p01-caldav.icloud.com/published/2/abc");
        assert!(normalize("http://calendar.google.com/x.ics").is_err());
        assert!(normalize("file:///etc/passwd").is_err());
        assert!(normalize("https://me:pw@calendar.google.com/x.ics").is_err());
        assert!(normalize("").is_err());
    }

    #[test]
    fn the_hint_shows_only_the_last_four() {
        assert_eq!(hint("https://calendar.google.com/calendar/ical/x/private-0123a3f9/basic.ics"), "…a3f9");
    }
}
