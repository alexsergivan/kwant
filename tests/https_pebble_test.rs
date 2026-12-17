//! `kwnt serve --domain` against Pebble, Let's Encrypt's test server (cb6 https-by-itself): kwant
//! gets a certificate over http-01, serves the app on https with it, answers http with a 301, and
//! renews the certificate in place (new serial, same process, an open connection keeps working).
//! The near miss: a domain Pebble can't check keeps kwant up, showing why on port 80.
//!
//! Needs Docker and the two Pebble images; CI's docker-tests job runs it
//! (`scripts/ci_docker_tests.sh run`). Everything listens on the host network: Pebble on
//! 14000/15000, its DNS (pebble-challtestsrv, every name → 127.0.0.1) on 8053/8055, and kwnt's
//! "port 80" on 5002 (where Pebble's checker connects) and "443" on 5001.
//!
//!     cargo test --test https_pebble_test -- --ignored --nocapture

use axum::body::Body;
use std::{
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_rustls::rustls::{
    self,
    pki_types::{pem::PemObject, CertificateDer, ServerName},
};

// Pinned by digest; scripts/ci_docker_tests.sh pulls these two from here.
pub const PEBBLE_IMAGE: &str = "ghcr.io/letsencrypt/pebble@sha256:0c81f05db371f436c97fb894bd6d2ab8fc9c8e2ce40f8bef8a8e15941bcd75ef";
pub const CHALLTESTSRV_IMAGE: &str = "ghcr.io/letsencrypt/pebble-challtestsrv@sha256:0152c8cb506e2ecba2900ed47d23932e27e3e6575a7d2c8ef93c7719ee3dea4c";
const DOMAIN: &str = "kwant.example.com";
const WRONG: &str = "wrong.example.com";
const TOKEN: &str = "pebble-test-token-0123456789abcdef";

/// Containers removed when the test ends, passing or not.
struct Containers(Vec<String>);

impl Drop for Containers {
    fn drop(&mut self) {
        for name in &self.0 {
            let _ = Command::new("docker").args(["rm", "-f", name]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    }
}

/// A `kwnt serve` child, killed when dropped.
struct Kwnt {
    child: Child,
    log: PathBuf,
    _data: tempfile::TempDir,
}

impl Kwnt {
    fn alive(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for Kwnt {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn docker(args: &[&str]) -> String {
    let out = Command::new("docker").args(args).output().expect("docker runs");
    assert!(out.status.success(), "docker {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn roots(pem: &[u8]) -> Arc<rustls::RootCertStore> {
    let mut store = rustls::RootCertStore::empty();
    for c in CertificateDer::pem_slice_iter(pem) {
        store.add(c.unwrap()).unwrap();
    }
    Arc::new(store)
}

/// A TLS connection to 127.0.0.1:`port` for `sni`, trusting only `roots`: an HTTP/1.1 sender on it
/// and the leaf certificate the server showed.
async fn connect(
    port: u16,
    sni: &str,
    roots: Arc<rustls::RootCertStore>,
) -> Result<(hyper::client::conn::http1::SendRequest<Body>, CertificateDer<'static>), String> {
    // rustls 0.23.49 deprecates the ring provider (no post-quantum); moving to a post-quantum provider is a separate item.
    #[allow(deprecated)]
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let tcp = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.map_err(|e| e.to_string())?;
    let tls = tokio::time::timeout(
        Duration::from_secs(10),
        tokio_rustls::TlsConnector::from(Arc::new(config)).connect(ServerName::try_from(sni.to_string()).unwrap(), tcp),
    )
    .await
    .map_err(|_| "TLS handshake timed out".to_string())?
    .map_err(|e| e.to_string())?;
    let leaf = tls.get_ref().1.peer_certificates().and_then(|c| c.first()).ok_or("no certificate")?.clone().into_owned();
    let (sender, conn) = hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(tls)).await.map_err(|e| e.to_string())?;
    tokio::spawn(conn);
    Ok((sender, leaf))
}

async fn get(sender: &mut hyper::client::conn::http1::SendRequest<Body>, host: &str, path: &str) -> Result<(u16, String), String> {
    sender.ready().await.map_err(|e| e.to_string())?;
    let req = axum::http::Request::get(path).header("host", host).body(Body::empty()).unwrap();
    let rsp = tokio::time::timeout(Duration::from_secs(15), sender.send_request(req))
        .await
        .map_err(|_| "no answer".to_string())?
        .map_err(|e| e.to_string())?;
    let status = rsp.status().as_u16();
    let body = axum::body::to_bytes(Body::new(rsp.into_body()), 1 << 20).await.map_err(|e| e.to_string())?;
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

/// POSTs JSON `body`: (status, Set-Cookie).
async fn post_json(
    sender: &mut hyper::client::conn::http1::SendRequest<Body>,
    host: &str,
    origin: &str,
    path: &str,
    body: String,
) -> Result<(u16, Option<String>), String> {
    sender.ready().await.map_err(|e| e.to_string())?;
    let req = axum::http::Request::post(path)
        .header("host", host)
        .header("origin", origin)
        .header("content-type", "application/json")
        // A client can't talk the server out of https
        .header("x-forwarded-proto", "http")
        .body(Body::from(body))
        .unwrap();
    let rsp = tokio::time::timeout(Duration::from_secs(15), sender.send_request(req))
        .await
        .map_err(|_| "no answer".to_string())?
        .map_err(|e| e.to_string())?;
    let cookie = rsp.headers().get("set-cookie").and_then(|v| v.to_str().ok()).map(str::to_string);
    Ok((rsp.status().as_u16(), cookie))
}

/// Retries `f` every 500 ms until it gives Some, or panics after `secs` with `what` and kwnt's log.
async fn until<T, F, Fut>(secs: u64, what: &str, log: impl Fn() -> String, mut f: F) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(v) = f().await {
            return v;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}\n--- kwnt output\n{}", log());
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

fn start_kwnt(domain: &str, http_port: u16, https_port: u16, ca_file: &Path, extra: &[(&str, &str)]) -> Kwnt {
    let data = tempfile::tempdir().unwrap();
    let log = data.path().join("serve.log");
    let out = std::fs::File::create(&log).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kwnt"));
    cmd.args(["serve", "--no-laya", "--domain", domain])
        .env("HOME", data.path())
        .env("KWNT_DATA_DIR", data.path().join("kwnt"))
        .env("KWNT_PORT", free_port().to_string())
        .env("KWNT_POCKET_PORT", free_port().to_string())
        .env("KWNT_HTTP_PORT", http_port.to_string())
        .env("KWNT_HTTPS_PORT", https_port.to_string())
        .env("KWNT_ACME_DIRECTORY", "https://localhost:14000/dir")
        .env("KWNT_ACME_CA_FILE", ca_file)
        .env_remove("KWNT_DOMAIN")
        .env_remove("KWNT_HOST")
        .stdin(Stdio::null())
        .stdout(out.try_clone().unwrap())
        .stderr(out);
    for (k, v) in extra {
        cmd.env(k, v);
    }
    Kwnt { child: cmd.spawn().expect("kwnt starts"), log, _data: data }
}

/// Plain http to 127.0.0.1:`port`: (status, Location, body).
async fn plain(port: u16, path: &str) -> Option<(u16, Option<String>, String)> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let rsp = client.get(format!("http://127.0.0.1:{port}{path}")).header("host", "anything.example").send().await.ok()?;
    let status = rsp.status().as_u16();
    let location = rsp.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_string);
    Some((status, location, rsp.text().await.ok()?))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Docker and the Pebble images; run by scripts/ci_docker_tests.sh"]
async fn kwant_gets_serves_and_renews_its_own_certificate() {
    let tag = std::process::id();
    let cts = format!("kwnt-challtestsrv-{tag}");
    let pebble = format!("kwnt-pebble-{tag}");
    let _containers = Containers(vec![cts.clone(), pebble.clone()]);
    // Every name resolves to 127.0.0.1 (no AAAA), and challtestsrv's own challenge servers are off
    // so kwnt has 5001-5003 to itself
    docker(&[
        "run", "-d", "--rm", "--name", &cts, "--network", "host", CHALLTESTSRV_IMAGE,
        "-defaultIPv4", "127.0.0.1", "-defaultIPv6", "", "-http01", "", "-https01", "", "-tlsalpn01", "", "-doh", "",
    ]);
    docker(&[
        "run", "-d", "--rm", "--name", &pebble, "--network", "host",
        "-e", "PEBBLE_VA_NOSLEEP=1", "-e", "PEBBLE_WFE_NONCEREJECT=0",
        PEBBLE_IMAGE, "-config", "/test/config/pebble-config.json", "-dnsserver", "127.0.0.1:8053",
    ]);
    let tmp = tempfile::tempdir().unwrap();
    let ca_file = tmp.path().join("pebble.minica.pem");
    // Pebble's API certificate is from its "minica"; the certificates it issues chain to /roots/0
    let minica = until(30, "Pebble's files", String::new, || async {
        Command::new("docker")
            .args(["cp", &format!("{pebble}:/test/certs/pebble.minica.pem"), ca_file.to_str().unwrap()])
            .status()
            .ok()
            .filter(|s| s.success())
            .and_then(|_| std::fs::read(&ca_file).ok())
    })
    .await;
    let issuing_root = until(30, "Pebble to start", String::new, || async {
        let (mut s, _) = connect(15000, "localhost", roots(&minica)).await.ok()?;
        let (status, body) = get(&mut s, "localhost:15000", "/roots/0").await.ok()?;
        (status == 200 && body.contains("BEGIN CERTIFICATE")).then_some(body)
    })
    .await;
    let issued = roots(issuing_root.as_bytes());

    // Near miss: a domain Pebble can't check (nothing answers on 5002 for it). kwant stays up,
    // serves no certificate, and port 80 says why
    let mut wrong = start_kwnt(WRONG, 5003, 5004, &ca_file, &[]);
    let cause = until(90, "the near miss's cause", || wrong.log(), || async {
        let (status, _, body) = plain(5003, "/").await?;
        (status == 503 && body.contains("couldn't check")).then_some(body)
    })
    .await;
    println!("near miss: {cause}");
    assert!(cause.starts_with(&format!("kwant is getting its certificate for {WRONG}: ")), "{cause}");
    assert!(cause.contains("DNS A/AAAA record"), "{cause}");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(wrong.alive(), "a failed check must not stop kwant\n{}", wrong.log());
    assert!(connect(5004, WRONG, issued.clone()).await.is_err(), "no certificate yet");
    let (status, _, _) = plain(5003, "/api/health").await.expect("port 80 still answers");
    assert_eq!(status, 503, "port 80 never serves the app");
    assert!(wrong.log().contains(&format!("couldn't get its HTTPS certificate for {WRONG}")), "{}", wrong.log());
    drop(wrong);

    // The real one, renewing on every check (every 2 s) because it renews when fewer than 200
    // days are left and Pebble's certificates last 90
    let mut kwnt = start_kwnt(
        DOMAIN,
        5002,
        5001,
        &ca_file,
        &[("KWNT_ACME_RENEW_BEFORE_SECS", "17280000"), ("KWNT_ACME_CHECK_SECS", "2"), ("KWNT_API_TOKEN", TOKEN)],
    );
    let (mut conn, first) = until(120, "the first certificate", || kwnt.log(), || async {
        let (mut s, leaf) = connect(5001, DOMAIN, issued.clone()).await.ok()?;
        let (status, body) = get(&mut s, DOMAIN, "/api/health").await.ok()?;
        (status == 200 && body.contains(r#""app":"kwnt""#)).then_some((s, leaf))
    })
    .await;
    let serial1 = kwnt::https::der::serial_hex(&first).expect("a readable certificate");
    println!("first certificate: serial {serial1}");
    assert!(kwnt.log().contains("listening at https://kwant.example.com:5001"), "{}", kwnt.log());
    assert!(kwnt.log().contains("🔒 HTTPS certificate for kwant.example.com ready"), "{}", kwnt.log());

    // http answers with a 301 to https, path and query kept
    let (status, location, _) = plain(5002, "/some/page?x=1&y=two").await.expect("port 80 answers");
    assert_eq!(status, 301);
    assert_eq!(location.as_deref(), Some("https://kwant.example.com:5001/some/page?x=1&y=two"));

    // From the internet the API needs signing in (the peer is not this machine as far as kwant is
    // concerned: the Host is the domain)
    let (status, _) = get(&mut conn, DOMAIN, "/api/kwants").await.unwrap();
    assert_eq!(status, 401, "the API over https needs the token");

    // Signing in over https sets a Secure cookie, so the browser never sends it to port 80
    let (status, cookie) = post_json(
        &mut conn,
        DOMAIN,
        "https://kwant.example.com:5001",
        "/api/auth/session",
        format!(r#"{{"token":"{TOKEN}"}}"#),
    )
    .await
    .unwrap();
    assert_eq!(status, 204, "sign-in over https");
    let cookie = cookie.expect("a session cookie");
    assert!(cookie.contains("HttpOnly") && cookie.ends_with("; Secure"), "{cookie}");

    // Renewal: a new serial from the same process, and the connection opened before still works
    let pid = kwnt.child.id();
    let serial2 = until(120, "a renewed certificate", || kwnt.log(), || async {
        let (_, leaf) = connect(5001, DOMAIN, issued.clone()).await.ok()?;
        let s = kwnt::https::der::serial_hex(&leaf)?;
        (s != serial1).then_some(s)
    })
    .await;
    println!("renewed certificate: serial {serial2}");
    assert!(kwnt.alive(), "renewing must not stop kwant\n{}", kwnt.log());
    assert_eq!(kwnt.child.id(), pid);
    let (status, body) = get(&mut conn, DOMAIN, "/api/health").await.expect("the open connection still works");
    assert_eq!(status, 200);
    assert!(body.contains(r#""app":"kwnt""#));

    // The keys are owner-only
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = kwnt._data.path().join("kwnt").join("tls").join(DOMAIN);
        for f in ["key.pem", "cert.pem", "account.json"] {
            let mode = std::fs::metadata(dir.join(f)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{f}");
        }
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    }
    // ...and never in the output
    let key = std::fs::read_to_string(kwnt._data.path().join("kwnt/tls").join(DOMAIN).join("key.pem")).unwrap();
    let key_body: String = key.lines().filter(|l| !l.starts_with("-----")).collect();
    assert!(!kwnt.log().contains(&key_body[..40]), "the key must never be printed");
}
