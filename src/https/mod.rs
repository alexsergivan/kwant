//! `kwnt serve --domain <name>`: HTTPS by itself (cb6). kwant gets a Let's Encrypt certificate
//! over http-01, serves the app on 443 with it, answers port 80 with the challenge or a 301 to
//! https, and renews the certificate in place (no restart, open connections keep going).
//!
//! Without a domain none of this runs: `serve::run` keeps its one plain listener. With one, that
//! plain listener stays too (on `KWNT_HOST:KWNT_PORT`, loopback by default), because bots,
//! `kwnt signin-link` and install.sh reach kwant there.
//!
//! The account key, certificate chain and key live in `<data_dir>/tls/<domain>/` (folder 0700,
//! files 0600) and are never logged.

pub(crate) mod acme;
pub mod der;

use axum::{
    body::Body,
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{header, Request, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use chrono::{DateTime, Utc};
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio_rustls::rustls::{
    self,
    pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use tokio_util::sync::CancellationToken;

pub const LETS_ENCRYPT: &str = "https://acme-v02.api.letsencrypt.org/directory";
const RENEW_BEFORE: Duration = Duration::from_secs(30 * 24 * 3600);
const CHECK_EVERY: Duration = Duration::from_secs(12 * 3600);
const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// What `--domain` mode needs; built once at startup from the domain and the environment.
#[derive(Debug, Clone)]
pub struct Options {
    pub domain: String,
    /// `--host`: where 80 and 443 listen. None = every address (IPv6 and IPv4, or IPv4 alone).
    pub bind: Option<String>,
    pub http_port: u16,
    pub https_port: u16,
    pub directory: String,
    pub ca_file: Option<PathBuf>,
    pub email: Option<String>,
    pub renew_before: Duration,
    pub check_every: Duration,
}

/// A domain kwant can get a certificate for, lowercased: a DNS name with a dot, no scheme, port,
/// path or wildcard, and not an IP address.
pub fn valid_domain(raw: &str) -> Result<String, String> {
    let d = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    let bad = |why: &str| Err(format!("--domain {raw:?} {why}. Use a name like kwant.example.com"));
    if d.is_empty() {
        return bad("is empty");
    }
    if d.contains("://") || d.contains(['/', ':', '@', '*', ' ']) {
        return bad("must be the name alone (no https://, port, path or wildcard)");
    }
    if d.len() > 253 || !d.contains('.') {
        return bad("isn't a full domain name");
    }
    for label in d.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return bad("isn't a valid domain name");
        }
    }
    if d.rsplit('.').next().is_some_and(|tld| tld.bytes().all(|b| b.is_ascii_digit())) {
        return bad("is an IP address; Let's Encrypt needs a domain name");
    }
    Ok(d)
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn env_port(name: &str, default: u16) -> Result<u16, String> {
    match env_nonempty(name) {
        None => Ok(default),
        Some(v) => v.parse().map_err(|_| format!("{name}={v:?} isn't a port number")),
    }
}

fn env_secs(name: &str, default: Duration) -> Result<Duration, String> {
    match env_nonempty(name) {
        None => Ok(default),
        Some(v) => v
            .parse::<u64>()
            .ok()
            .filter(|s| *s > 0)
            .map(Duration::from_secs)
            .ok_or_else(|| format!("{name}={v:?} isn't a number of seconds")),
    }
}

impl Options {
    /// The test-only overrides (`KWNT_HTTP_PORT`, `KWNT_HTTPS_PORT`, `KWNT_ACME_DIRECTORY`,
    /// `KWNT_ACME_CA_FILE`, `KWNT_ACME_RENEW_BEFORE_SECS`, `KWNT_ACME_CHECK_SECS`) are read here and
    /// nowhere else; `KWNT_ACME_EMAIL` is the optional account contact.
    pub fn from_env(domain: &str, bind: Option<String>) -> Result<Self, String> {
        let email = env_nonempty("KWNT_ACME_EMAIL");
        if let Some(e) = &email {
            if !e.contains('@') || e.contains([',', ' ', '\n', ':']) {
                return Err(format!("KWNT_ACME_EMAIL={e:?} isn't an email address"));
            }
        }
        Ok(Self {
            domain: valid_domain(domain)?,
            bind: bind.filter(|b| !b.trim().is_empty()),
            http_port: env_port("KWNT_HTTP_PORT", 80)?,
            https_port: env_port("KWNT_HTTPS_PORT", 443)?,
            directory: env_nonempty("KWNT_ACME_DIRECTORY").unwrap_or_else(|| LETS_ENCRYPT.into()),
            ca_file: env_nonempty("KWNT_ACME_CA_FILE").map(PathBuf::from),
            email,
            renew_before: env_secs("KWNT_ACME_RENEW_BEFORE_SECS", RENEW_BEFORE)?,
            check_every: env_secs("KWNT_ACME_CHECK_SECS", CHECK_EVERY)?,
        })
    }

    /// `https://<domain>`, with the port when it isn't 443.
    pub fn origin(&self) -> String {
        origin(&self.domain, self.https_port)
    }
}

fn origin(domain: &str, https_port: u16) -> String {
    if https_port == 443 {
        format!("https://{domain}")
    } else {
        format!("https://{domain}:{https_port}")
    }
}

/// kwant's own HTTPS address when it runs with a domain (`KWNT_DOMAIN` / `--domain`), for the
/// allowed origins, sign-in links and `kwnt doctor`. None without a (valid) domain.
pub fn public_origin(domain: Option<&str>) -> Option<String> {
    let d = valid_domain(domain?).ok()?;
    Some(origin(&d, env_port("KWNT_HTTPS_PORT", 443).unwrap_or(443)))
}

/// Files in `<data_dir>/tls/<domain>/`: owner-only folder and files.
pub(crate) mod store {
    use std::{io::Write, path::Path};

    pub fn ensure_dir(data_dir: &Path, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for d in [data_dir.join("tls").as_path(), dir] {
                std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))?;
            }
        }
        #[cfg(not(unix))]
        let _ = data_dir;
        Ok(())
    }

    /// Writes `bytes` to a 0600 temp file next to `path`, then renames it over `path`.
    pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let tmp = path.with_extension("tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    }
}

/// The certificate being served, with what kwant needs to know about it.
#[derive(Clone)]
struct Served {
    key: Arc<CertifiedKey>,
    not_after: DateTime<Utc>,
    serial: String,
}

/// Shared by the port 80 handler, the TLS acceptor (as its certificate resolver) and the renewer.
pub struct Https {
    pub opts: Options,
    /// http-01 token → key authorization, only while an order is open
    challenges: Mutex<HashMap<String, String>>,
    cert: RwLock<Option<Served>>,
    /// Why there is no certificate yet, for the page on port 80
    waiting: Mutex<String>,
}

impl std::fmt::Debug for Https {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Https").field("domain", &self.opts.domain).finish_non_exhaustive()
    }
}

impl ResolvesServerCert for Https {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.cert.read().unwrap_or_else(|p| p.into_inner()).as_ref().map(|s| s.key.clone())
    }
}

impl Https {
    pub fn new(opts: Options) -> Arc<Self> {
        Arc::new(Self {
            opts,
            challenges: Mutex::new(HashMap::new()),
            cert: RwLock::new(None),
            waiting: Mutex::new("asking Let's Encrypt now; this takes about a minute".into()),
        })
    }

    pub fn dir(&self, data_dir: &Path) -> PathBuf {
        data_dir.join("tls").join(&self.opts.domain)
    }

    fn served(&self) -> Option<Served> {
        self.cert.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn has_certificate(&self) -> bool {
        self.served().is_some()
    }

    /// The serial of the certificate being served (hex), if any.
    pub fn serial(&self) -> Option<String> {
        self.served().map(|s| s.serial)
    }

    fn set_waiting(&self, cause: &str) {
        *self.waiting.lock().unwrap_or_else(|p| p.into_inner()) = cause.to_string();
    }

    /// For tests: answer an http-01 token.
    pub fn add_challenge(&self, token: &str, key_authorization: &str) {
        self.challenges
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(token.into(), key_authorization.into());
    }

    fn install(&self, served: Served) {
        *self.cert.write().unwrap_or_else(|p| p.into_inner()) = Some(served);
    }
}

/// Builds the served certificate from a PEM chain and a PKCS#8 key, refusing a key that isn't the
/// leaf's (a crash between the two file writes must not serve a broken pair).
fn certified(chain_pem: &[u8], key_der: &[u8]) -> Result<Served, String> {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(chain_pem)
        .collect::<Result<_, _>>()
        .map_err(|e| format!("the certificate isn't readable ({e})"))?;
    let leaf = chain.first().ok_or("the certificate file is empty")?;
    let rng = ring::rand::SystemRandom::new();
    let pair = ring::signature::EcdsaKeyPair::from_pkcs8(&ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING, key_der, &rng)
        .map_err(|_| "the certificate key isn't readable")?;
    use ring::signature::KeyPair;
    let public = pair.public_key().as_ref();
    if !leaf.as_ref().windows(public.len()).any(|w| w == public) {
        return Err("the certificate and its key don't match".into());
    }
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_der.to_vec()));
    let signing = rustls::crypto::ring::sign::any_supported_type(&key).map_err(|e| e.to_string())?;
    let not_after = der::not_after(leaf).ok_or("the certificate has no readable expiry")?;
    let serial = der::serial_hex(leaf).unwrap_or_default();
    Ok(Served { key: Arc::new(CertifiedKey::new(chain, signing)), not_after, serial })
}

/// The saved certificate, if both files are there, match and haven't expired.
fn load(dir: &Path) -> Option<Served> {
    let chain = std::fs::read(dir.join("cert.pem")).ok()?;
    let key_pem = std::fs::read(dir.join("key.pem")).ok()?;
    let key = PrivatePkcs8KeyDer::from_pem_slice(&key_pem).ok()?;
    match certified(&chain, key.secret_pkcs8_der()) {
        Ok(s) if s.not_after > Utc::now() => Some(s),
        Ok(_) => None,
        Err(e) => {
            tracing::warn!(error = %e, "the saved HTTPS certificate can't be used; getting a new one");
            None
        }
    }
}

fn save(data_dir: &Path, dir: &Path, chain: &str, key_der: &[u8]) -> std::io::Result<()> {
    store::ensure_dir(data_dir, dir)?;
    store::write_private(&dir.join("key.pem"), der::pem("PRIVATE KEY", key_der).as_bytes())?;
    store::write_private(&dir.join("cert.pem"), chain.as_bytes())
}

/// How long to wait after `failures` failed tries in a row. Far inside Let's Encrypt's limit of 5
/// failed validations per domain per hour: at most 4 tries in any hour, and after the third
/// failure never more than one try per 30 minutes.
pub fn backoff(failures: u32) -> Duration {
    const MIN: u64 = 60;
    Duration::from_secs(match failures {
        0 => 0,
        1 => MIN,
        2 => 10 * MIN,
        n => ((30 * MIN) << (n - 3).min(4)).min(6 * 60 * MIN),
    })
}

/// Gets a certificate when there is none or it is due, and renews it before it runs out, until
/// `cancel`. Never stops on a failure: it says why and tries again later.
pub async fn keep_certificate(https: Arc<Https>, data_dir: PathBuf, cancel: CancellationToken) {
    let dir = https.dir(&data_dir);
    let mut failures = 0u32;
    loop {
        let due = https
            .served()
            .is_none_or(|s| s.not_after - chrono::Duration::from_std(https.opts.renew_before).unwrap_or_default() <= Utc::now());
        let wait = if !due {
            https.opts.check_every
        } else {
            let got = match acme::issue(&https, &dir).await {
                Ok((chain, key)) => certified(chain.as_bytes(), &key).and_then(|served| {
                    save(&data_dir, &dir, &chain, &key)
                        .map_err(|e| format!("can't save the certificate in {} ({e})", dir.display()))?;
                    Ok(served)
                }),
                Err(cause) => Err(cause),
            };
            match got {
                Ok(served) => {
                    failures = 0;
                    println!(
                        "🔒 HTTPS certificate for {} ready (serial {}, valid until {})",
                        https.opts.domain,
                        served.serial,
                        served.not_after.format("%Y-%m-%d")
                    );
                    https.install(served);
                    https.opts.check_every
                }
                Err(cause) => {
                    failures += 1;
                    let wait = backoff(failures);
                    https.set_waiting(&cause);
                    let still = if https.has_certificate() { " (the current one keeps working)" } else { "" };
                    println!(
                        "⚠️  kwant couldn't get its HTTPS certificate for {}{still}: {cause}. Trying again in {} min.",
                        https.opts.domain,
                        wait.as_secs().div_ceil(60)
                    );
                    tracing::warn!(domain = %https.opts.domain, failures, %cause, "couldn't get the HTTPS certificate");
                    wait
                }
            }
        };
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

/// Port 80: the http-01 challenge path, and nothing else of kwant's. Every other request is a 301
/// to `https://<domain>` with the same path and query once there is a certificate, and the plain
/// "getting its certificate" page until then. The `Host` header is never used, so this can't
/// redirect anywhere else.
pub fn http_router(https: Arc<Https>) -> Router {
    Router::new()
        .route("/.well-known/acme-challenge/:token", get(challenge))
        .fallback(not_a_challenge)
        .with_state(https)
}

async fn challenge(State(https): State<Arc<Https>>, UrlPath(token): UrlPath<String>) -> Response {
    let answer = https.challenges.lock().unwrap_or_else(|p| p.into_inner()).get(&token).cloned();
    match answer {
        Some(key_auth) => ([(header::CONTENT_TYPE, "application/octet-stream")], key_auth).into_response(),
        None => (StatusCode::NOT_FOUND, "no such check\n").into_response(),
    }
}

/// `https://<domain>[:port]` + the request's path and query.
pub fn redirect_target(opts: &Options, uri: &Uri) -> String {
    let pq = uri.path_and_query().map(|p| p.as_str()).filter(|p| p.starts_with('/')).unwrap_or("/");
    format!("{}{pq}", opts.origin())
}

async fn not_a_challenge(State(https): State<Arc<Https>>, uri: Uri) -> Response {
    if https.has_certificate() {
        return (StatusCode::MOVED_PERMANENTLY, [(header::LOCATION, redirect_target(&https.opts, &uri))]).into_response();
    }
    let cause = https.waiting.lock().unwrap_or_else(|p| p.into_inner()).clone();
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::RETRY_AFTER, "60")],
        format!("kwant is getting its certificate for {}: {cause}\n", https.opts.domain),
    )
        .into_response()
}

/// Binds `port` on the chosen address, or on every address: IPv6 (which also takes IPv4 on most
/// systems) and, where that isn't possible, IPv4. A refused bind on a low port says the fix.
pub async fn bind(bind: Option<&str>, port: u16) -> Result<tokio::net::TcpListener, String> {
    let tries: Vec<String> = match bind {
        Some(h) if h.contains(':') && !h.starts_with('[') => vec![format!("[{h}]:{port}")],
        Some(h) => vec![format!("{h}:{port}")],
        None => vec![format!("[::]:{port}"), format!("0.0.0.0:{port}")],
    };
    let mut last = String::new();
    for addr in &tries {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(l) => return Ok(l),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "kwnt".into());
                return Err(format!(
                    "kwant isn't allowed to use port {port}. Run this once, then start kwant again: sudo setcap cap_net_bind_service=+ep {exe}"
                ));
            }
            Err(e) => last = format!("can't listen on {addr}: {e}"),
        }
    }
    Err(last)
}

/// Serves `app` over TLS on `listener` with the certificate `https` holds, until `cancel`. Each
/// connection carries its peer address the way `into_make_service_with_connect_info` would, so the
/// sign-in rules see the real client (never loopback).
pub async fn serve_tls(listener: tokio::net::TcpListener, https: Arc<Https>, app: Router, cancel: CancellationToken) {
    // rustls 0.23.49 deprecates the ring provider (no post-quantum); moving to a post-quantum provider is a separate item.
    #[allow(deprecated)]
    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("ring supports the default TLS versions")
        .with_no_client_auth()
        .with_cert_resolver(https);
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    loop {
        let (tcp, peer) = tokio::select! {
            _ = cancel.cancelled() => return,
            accepted = listener.accept() => match accepted {
                Ok(a) => a,
                Err(e) => {
                    tracing::debug!(error = %e, "https accept failed");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            },
        };
        let acceptor = acceptor.clone();
        let app = app.clone();
        tokio::spawn(async move {
            let Ok(Ok(tls)) = tokio::time::timeout(TLS_HANDSHAKE_TIMEOUT, acceptor.accept(tcp)).await else {
                return;
            };
            let svc = hyper::service::service_fn(move |req: Request<hyper::body::Incoming>| {
                let req = from_tls(req, peer);
                let app = app.clone();
                async move { tower::ServiceExt::oneshot(app, req.map(Body::new)).await }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .timer(hyper_util::rt::TokioTimer::new())
                .header_read_timeout(Duration::from_secs(30))
                .serve_connection(hyper_util::rt::TokioIo::new(tls), svc)
                .with_upgrades()
                .await;
        });
    }
}

/// What the app needs to know about a request that came in on 443: who sent it (so a remote peer
/// is never "this machine") and that it is https, as `X-Forwarded-Proto: https`, so the session
/// cookie gets `Secure` and a browser never sends it to port 80 in clear. `insert` replaces any
/// value the client sent.
pub(crate) fn from_tls<B>(mut req: Request<B>, peer: SocketAddr) -> Request<B> {
    req.extensions_mut().insert(ConnectInfo::<SocketAddr>(peer));
    req.headers_mut().insert("x-forwarded-proto", header::HeaderValue::from_static("https"));
    req
}

/// A `--domain` problem kwant can't start with, said in one plain line (`kwnt serve` prints it as
/// is and exits 1): a bad domain or test knob, or a refused port with its setcap fix.
#[derive(Debug)]
pub struct StartError(pub String);

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StartError {}

/// Ports 80 and 443, bound before anything else starts so a refused port stops kwant at once.
pub struct Listeners {
    http: tokio::net::TcpListener,
    https: tokio::net::TcpListener,
}

pub async fn bind_public(opts: &Options) -> Result<Listeners, StartError> {
    let http = bind(opts.bind.as_deref(), opts.http_port).await.map_err(StartError)?;
    let https = bind(opts.bind.as_deref(), opts.https_port).await.map_err(StartError)?;
    Ok(Listeners { http, https })
}

/// Starts `--domain` mode next to the plain listener: loads a saved certificate, and spawns the
/// port 80 server, the TLS server and the renewer, all stopping on `cancel`.
pub fn start(opts: Options, listeners: Listeners, data_dir: &Path, app: Router, cancel: CancellationToken) -> Result<Arc<Https>, StartError> {
    let https = Https::new(opts);
    let dir = https.dir(data_dir);
    store::ensure_dir(data_dir, &dir).map_err(|e| StartError(format!("kwant can't make {} ({e})", dir.display())))?;
    if let Some(saved) = load(&dir) {
        https.install(saved);
    }
    let port80 = http_router(https.clone());
    let c = cancel.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listeners.http, port80).with_graceful_shutdown(c.cancelled_owned()).await;
    });
    tokio::spawn(serve_tls(listeners.https, https.clone(), app, cancel.clone()));
    tokio::spawn(keep_certificate(https.clone(), data_dir.to_path_buf(), cancel));
    Ok(https)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    fn opts(https_port: u16) -> Options {
        Options {
            domain: "kwant.example.com".into(),
            bind: None,
            http_port: 80,
            https_port,
            directory: LETS_ENCRYPT.into(),
            ca_file: None,
            email: None,
            renew_before: RENEW_BEFORE,
            check_every: CHECK_EVERY,
        }
    }

    #[test]
    fn a_request_over_tls_is_https_from_its_peer_whatever_it_claims() {
        let peer: SocketAddr = "203.0.113.7:50000".parse().unwrap();
        let req = Request::builder()
            .uri("/api/auth/session")
            .header("x-forwarded-proto", "http")
            .header("x-forwarded-proto", "ftp")
            .body(())
            .unwrap();
        let req = from_tls(req, peer);
        let protos: Vec<_> = req.headers().get_all("x-forwarded-proto").iter().collect();
        assert_eq!(protos, ["https"], "one value, ours");
        assert_eq!(req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0), Some(peer));
    }

    async fn get(app: Router, uri: &str, host: &str) -> (StatusCode, Option<String>, String) {
        let req = Request::builder().uri(uri).header(header::HOST, host).body(Body::empty()).unwrap();
        let rsp = app.oneshot(req).await.unwrap();
        let status = rsp.status();
        let location = rsp.headers().get(header::LOCATION).map(|v| v.to_str().unwrap().to_string());
        let body = axum::body::to_bytes(rsp.into_body(), 1 << 16).await.unwrap();
        (status, location, String::from_utf8_lossy(&body).into_owned())
    }

    /// A served certificate (any key will do: the port 80 handler only asks whether there is one).
    fn with_certificate(https: &Https) {
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::EcdsaKeyPair::generate_pkcs8(&ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8.as_ref().to_vec()));
        let signing = rustls::crypto::ring::sign::any_supported_type(&key).unwrap();
        https.install(Served {
            key: Arc::new(CertifiedKey::new(vec![CertificateDer::from(vec![0x30, 0])], signing)),
            not_after: Utc::now() + chrono::Duration::days(60),
            serial: "01".into(),
        });
    }

    #[tokio::test]
    async fn the_redirect_keeps_path_and_query_and_ignores_the_host_header() {
        let https = Https::new(opts(443));
        with_certificate(&https);
        let app = http_router(https);
        let (status, location, _) = get(app.clone(), "/api/health?x=1&y=%20z", "evil.example").await;
        assert_eq!(status, StatusCode::MOVED_PERMANENTLY);
        assert_eq!(location.as_deref(), Some("https://kwant.example.com/api/health?x=1&y=%20z"));
        let (_, root, _) = get(app.clone(), "/", "kwant.example.com").await;
        assert_eq!(root.as_deref(), Some("https://kwant.example.com/"));
        // An absolute-form request target can't steer the redirect either
        let (_, abs, _) = get(app, "http://evil.example/p?q", "evil.example").await;
        assert_eq!(abs.as_deref(), Some("https://kwant.example.com/p?q"));
        // A test port is kept
        let other = Https::new(opts(5001));
        with_certificate(&other);
        let (_, with_port, _) = get(http_router(other), "/a", "x").await;
        assert_eq!(with_port.as_deref(), Some("https://kwant.example.com:5001/a"));
    }

    #[tokio::test]
    async fn port_80_serves_the_challenge_path_and_nothing_else() {
        let https = Https::new(opts(443));
        https.add_challenge("tok-1", "tok-1.thumb");
        let app = http_router(https.clone());
        let (status, _, body) = get(app.clone(), "/.well-known/acme-challenge/tok-1", "kwant.example.com").await;
        assert_eq!((status, body.as_str()), (StatusCode::OK, "tok-1.thumb"));
        let (status, _, _) = get(app.clone(), "/.well-known/acme-challenge/other", "kwant.example.com").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        // No certificate yet: the app is not served, the page says why
        for path in ["/", "/api/health", "/api/kwants", "/.well-known/acme-challenge/"] {
            let (status, location, body) = get(app.clone(), path, "kwant.example.com").await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
            assert_eq!(location, None);
            assert!(body.starts_with("kwant is getting its certificate for kwant.example.com: "), "{body}");
            assert!(!body.contains("\"app\""), "{body}");
        }
        https.set_waiting("DNS problem: NXDOMAIN");
        let (_, _, body) = get(app.clone(), "/", "x").await;
        assert_eq!(body, "kwant is getting its certificate for kwant.example.com: DNS problem: NXDOMAIN\n");
        with_certificate(&https);
        let (status, _, _) = get(app.clone(), "/api/kwants", "x").await;
        assert_eq!(status, StatusCode::MOVED_PERMANENTLY);
        let (status, _, body) = get(app, "/.well-known/acme-challenge/tok-1", "x").await;
        assert_eq!((status, body.as_str()), (StatusCode::OK, "tok-1.thumb"));
    }

    #[cfg(unix)]
    #[test]
    fn key_files_are_0600_in_a_0700_folder() {
        use std::os::unix::fs::PermissionsExt;
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("tls").join("kwant.example.com");
        // A file that was there before with wider rights is replaced, not reused
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("key.pem"), "old").unwrap();
        std::fs::set_permissions(dir.join("key.pem"), std::fs::Permissions::from_mode(0o644)).unwrap();
        save(data.path(), &dir, "-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n", &[1, 2, 3]).unwrap();
        store::write_private(&dir.join("account.json"), b"{}").unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        for f in ["key.pem", "cert.pem", "account.json"] {
            assert_eq!(mode(&dir.join(f)), 0o600, "{f}");
        }
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&data.path().join("tls")), 0o700);
        assert!(!dir.join("key.tmp").exists());
    }

    #[test]
    fn a_saved_pair_loads_only_when_the_key_is_the_leafs() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("tls").join("kwant.example.com");
        // Nothing saved: nothing loads
        assert!(load(&dir).is_none());
        let (key, _csr) = der::key_and_csr("kwant.example.com").unwrap();
        save(data.path(), &dir, "-----BEGIN CERTIFICATE-----\nMAA=\n-----END CERTIFICATE-----\n", &key).unwrap();
        // A certificate that doesn't hold this key's public half is refused
        assert!(load(&dir).is_none());
        assert_eq!(
            certified(b"-----BEGIN CERTIFICATE-----\nMAA=\n-----END CERTIFICATE-----\n", &key).err().as_deref(),
            Some("the certificate and its key don't match")
        );
    }

    #[test]
    fn domains_are_checked() {
        assert_eq!(valid_domain(" Kwant.Example.COM. ").unwrap(), "kwant.example.com");
        for bad in ["", "localhost", "https://kwant.example.com", "kwant.example.com:443", "kwant.example.com/x", "*.example.com", "1.2.3.4", "-a.example.com", "a..b", "a b.com"] {
            assert!(valid_domain(bad).is_err(), "{bad}");
        }
        assert_eq!(public_origin(Some("kwant.example.com")).as_deref(), Some("https://kwant.example.com"));
        assert_eq!(public_origin(None), None);
        assert_eq!(public_origin(Some("not a domain")), None);
    }

    #[test]
    fn retries_stay_far_inside_lets_encrypts_limits() {
        assert_eq!(backoff(1), Duration::from_secs(60));
        // After 3 failures: never more often than once per 10 minutes, and capped at 6 h
        for n in 3..40 {
            assert!(backoff(n) >= Duration::from_secs(600), "{n}");
            assert!(backoff(n) <= Duration::from_secs(6 * 3600), "{n}");
        }
        // At most 5 tries in any hour of failures in a row (Let's Encrypt allows 5 failed validations per hour)
        let mut at = vec![0u64];
        for n in 1..20 {
            at.push(at.last().unwrap() + backoff(n).as_secs());
        }
        for (i, start) in at.iter().enumerate() {
            let in_hour = at[i..].iter().take_while(|t| **t < start + 3600).count();
            assert!(in_hour <= 4, "{in_hour} tries in the hour from {start}");
        }
    }
}
