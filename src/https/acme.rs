//! Getting one certificate over ACME (RFC 8555) with an http-01 check, as a small client on ring:
//! ES256 JWS requests over kwant's own rustls connection (Mozilla's roots from webpki-roots plus,
//! for tests against Pebble, the extra root in `KWNT_ACME_CA_FILE`). No ACME crate: the pure-Rust
//! one on ring (instant-acme) also builds rcgen, time, yasna and pem, and kwant needs none of them.

use super::{der, store, Https};
use axum::{
    body::{Body, Bytes},
    http::{header, HeaderMap, Method, Request, StatusCode, Uri},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ring::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING},
};
use serde_json::{json, Value};
use std::{path::Path, sync::Arc, time::Duration};
use tokio_rustls::rustls::{self, pki_types::ServerName};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const POLL_FOR: Duration = Duration::from_secs(90);
const MAX_BODY: usize = 1 << 20;

/// One HTTPS answer from the certificate service.
struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    fn location(&self) -> Option<String> {
        self.headers.get(header::LOCATION)?.to_str().ok().map(str::to_string)
    }

    /// The RFC 7807 problem: (type, detail).
    fn problem(&self) -> (String, String) {
        let v = self.json();
        let kind = v["type"].as_str().unwrap_or_default().to_string();
        let detail = v["detail"].as_str().map(str::to_string).unwrap_or_else(|| {
            let text = String::from_utf8_lossy(&self.body);
            format!("HTTP {}{}", self.status.as_u16(), if text.trim().is_empty() { String::new() } else { format!(": {}", text.trim()) })
        });
        (kind, detail)
    }
}

/// HTTPS to the certificate service, one connection per call (a certificate takes about ten).
struct Client {
    tls: tokio_rustls::TlsConnector,
}

impl Client {
    fn new(extra_root: Option<&Path>) -> Result<Self, String> {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        if let Some(path) = extra_root {
            use rustls::pki_types::{pem::PemObject, CertificateDer};
            let unreadable = |e: &dyn std::fmt::Display| format!("can't read KWNT_ACME_CA_FILE {}: {e}", path.display());
            let certs: Vec<_> = CertificateDer::pem_file_iter(path)
                .map_err(|e| unreadable(&e))?
                .collect::<Result<_, _>>()
                .map_err(|e| unreadable(&e))?;
            for c in certs {
                roots.add(c).map_err(|e| unreadable(&e))?;
            }
        }
        // rustls 0.23.49 deprecates the ring provider (no post-quantum); moving to a post-quantum provider is a separate item.
        #[allow(deprecated)]
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Self { tls: tokio_rustls::TlsConnector::from(Arc::new(config)) })
    }

    async fn send(&self, method: Method, url: &str, body: Option<Vec<u8>>, accept: Option<&str>) -> Result<Answer, String> {
        let uri: Uri = url.parse().map_err(|_| format!("{url:?} isn't a URL"))?;
        if uri.scheme_str() != Some("https") {
            return Err(format!("the certificate service must use https, not {url}"));
        }
        let host = uri.host().ok_or_else(|| format!("no host in {url}"))?.to_string();
        let port = uri.port_u16().unwrap_or(443);
        let bare = host.trim_matches(['[', ']']).to_string();
        let tcp = tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect((bare.as_str(), port)))
            .await
            .map_err(|_| format!("{host}:{port} didn't answer"))?
            .map_err(|e| format!("{host}:{port}: {e}"))?;
        let name = ServerName::try_from(bare).map_err(|e| e.to_string())?;
        let call = async {
            let tls = self.tls.connect(name, tcp).await.map_err(|e| format!("{host}: {e}"))?;
            let (mut sender, conn) = hyper::client::conn::http1::handshake::<_, Body>(hyper_util::rt::TokioIo::new(tls))
                .await
                .map_err(|e| e.to_string())?;
            tokio::spawn(conn);
            let authority = uri.authority().map(|a| a.as_str().to_string()).unwrap_or(host.clone());
            let path = uri.path_and_query().map(|p| p.as_str()).unwrap_or("/");
            let mut req = Request::builder()
                .method(method)
                .uri(path)
                .header(header::HOST, authority)
                .header(header::USER_AGENT, concat!("kwnt/", env!("CARGO_PKG_VERSION")));
            if let Some(a) = accept {
                req = req.header(header::ACCEPT, a);
            }
            let req = match body {
                Some(b) => req.header(header::CONTENT_TYPE, "application/jose+json").body(Body::from(b)),
                None => req.body(Body::empty()),
            }
            .map_err(|e| e.to_string())?;
            let rsp = sender.send_request(req).await.map_err(|e| e.to_string())?;
            let (parts, incoming) = rsp.into_parts();
            let body = axum::body::to_bytes(Body::new(incoming), MAX_BODY).await.map_err(|e| e.to_string())?;
            Ok::<_, String>(Answer { status: parts.status, headers: parts.headers, body })
        };
        tokio::time::timeout(REQUEST_TIMEOUT, call)
            .await
            .map_err(|_| format!("{host} took too long to answer"))?
            .map_err(|e| format!("can't reach the certificate service ({e})"))
    }
}

/// The account key, as a JWK and its RFC 7638 thumbprint.
pub(crate) struct AccountKey {
    pair: EcdsaKeyPair,
    pkcs8: Vec<u8>,
}

impl AccountKey {
    pub(crate) fn generate() -> Result<Self, String> {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).map_err(|_| "couldn't make an account key")?;
        Self::from_pkcs8(pkcs8.as_ref())
    }

    pub(crate) fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, String> {
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8, &SystemRandom::new())
            .map_err(|_| "the saved account key isn't readable")?;
        Ok(Self { pair, pkcs8: pkcs8.to_vec() })
    }

    /// `{"crv","kty","x","y"}` in this exact order (it is what the thumbprint hashes).
    fn jwk(&self) -> String {
        let point = self.pair.public_key().as_ref(); // 0x04 || x || y
        format!(
            r#"{{"crv":"P-256","kty":"EC","x":"{}","y":"{}"}}"#,
            B64.encode(&point[1..33]),
            B64.encode(&point[33..65])
        )
    }

    pub(crate) fn thumbprint(&self) -> String {
        B64.encode(ring::digest::digest(&ring::digest::SHA256, self.jwk().as_bytes()))
    }

    /// A flattened JWS: `kid` once the account exists, else the key itself.
    fn sign(&self, url: &str, nonce: &str, kid: Option<&str>, payload: Option<&Value>) -> Result<Vec<u8>, String> {
        let mut protected = json!({ "alg": "ES256", "nonce": nonce, "url": url });
        match kid {
            Some(k) => protected["kid"] = json!(k),
            None => protected["jwk"] = serde_json::from_str::<Value>(&self.jwk()).map_err(|e| e.to_string())?,
        }
        let protected = B64.encode(protected.to_string());
        let payload = payload.map(|p| B64.encode(p.to_string())).unwrap_or_default(); // "" = POST-as-GET
        let signing_input = format!("{protected}.{payload}");
        let sig = self.pair.sign(&SystemRandom::new(), signing_input.as_bytes()).map_err(|_| "couldn't sign the request")?;
        Ok(json!({ "protected": protected, "payload": payload, "signature": B64.encode(sig.as_ref()) }).to_string().into_bytes())
    }
}

/// The saved account, for the directory it was made on. The key is what matters: asking for an
/// account with it again returns the same one.
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedAccount {
    directory: String,
    /// PKCS#8, base64url
    key: String,
}

struct Session<'a> {
    client: Client,
    key: AccountKey,
    kid: Option<String>,
    nonce: Option<String>,
    new_nonce: String,
    new_order: String,
    https: &'a Https,
}

impl Session<'_> {
    fn keep_nonce(&mut self, answer: &Answer) {
        if let Some(n) = answer.headers.get("replay-nonce").and_then(|v| v.to_str().ok()) {
            self.nonce = Some(n.to_string());
        }
    }

    async fn nonce(&mut self) -> Result<String, String> {
        if let Some(n) = self.nonce.take() {
            return Ok(n);
        }
        let url = self.new_nonce.clone();
        let a = self.client.send(Method::HEAD, &url, None, None).await?;
        self.keep_nonce(&a);
        self.nonce.take().ok_or_else(|| "the certificate service gave no nonce".to_string())
    }

    /// A signed POST (`payload` None = POST-as-GET). A stale nonce is retried; any other problem
    /// comes back as Err((type, detail)).
    async fn post(&mut self, url: &str, payload: Option<&Value>, accept: Option<&str>) -> Result<Answer, (String, String)> {
        let plain = |e: String| (String::new(), e);
        for attempt in 0..4 {
            let nonce = self.nonce().await.map_err(plain)?;
            let body = self.key.sign(url, &nonce, self.kid.as_deref(), payload).map_err(plain)?;
            let a = self.client.send(Method::POST, url, Some(body), accept).await.map_err(plain)?;
            self.keep_nonce(&a);
            if a.status.is_success() {
                return Ok(a);
            }
            let (kind, detail) = a.problem();
            if kind.ends_with(":badNonce") && attempt < 3 {
                continue;
            }
            return Err((kind, detail));
        }
        Err(plain("the certificate service kept refusing the request".into()))
    }

    async fn get_json(&mut self, url: &str) -> Result<Value, String> {
        self.post(url, None, None).await.map(|a| a.json()).map_err(|(_, d)| d)
    }
}

fn str_field(v: &Value, field: &str) -> Result<String, String> {
    v[field].as_str().map(str::to_string).ok_or_else(|| format!("the certificate service's answer has no {field}"))
}

async fn open<'a>(https: &'a Https, dir: &Path) -> Result<Session<'a>, String> {
    let opts = &https.opts;
    let client = Client::new(opts.ca_file.as_deref())?;
    let directory = client.send(Method::GET, &opts.directory, None, None).await?;
    if !directory.status.is_success() {
        return Err(format!("the certificate service at {} answered {}", opts.directory, directory.status));
    }
    let directory = directory.json();
    let new_nonce = str_field(&directory, "newNonce")?;
    let new_account = str_field(&directory, "newAccount")?;
    let new_order = str_field(&directory, "newOrder")?;
    let file = dir.join("account.json");
    let saved = std::fs::read(&file)
        .ok()
        .and_then(|raw| serde_json::from_slice::<SavedAccount>(&raw).ok())
        .filter(|s| s.directory == opts.directory)
        .and_then(|s| B64.decode(s.key).ok())
        .and_then(|k| AccountKey::from_pkcs8(&k).ok());
    let key = match saved {
        Some(k) => k,
        None => {
            let k = AccountKey::generate()?;
            let saved = SavedAccount { directory: opts.directory.clone(), key: B64.encode(&k.pkcs8) };
            store::write_private(&file, &serde_json::to_vec(&saved).map_err(|e| e.to_string())?)
                .map_err(|e| format!("can't save the certificate account in {} ({e})", dir.display()))?;
            k
        }
    };
    let mut s = Session { client, key, kid: None, nonce: None, new_nonce, new_order, https };
    let mut account = json!({ "termsOfServiceAgreed": true });
    if let Some(email) = &opts.email {
        account["contact"] = json!([format!("mailto:{email}")]);
    }
    let a = s.post(&new_account, Some(&account), None).await.map_err(|(_, d)| d)?;
    s.kid = Some(a.location().ok_or("the certificate service made no account")?);
    Ok(s)
}

/// Gets a certificate for the domain: (chain PEM, key PKCS#8 DER). The error is the cause in plain
/// words, for the log and the page on port 80.
pub(super) async fn issue(https: &Https, dir: &Path) -> Result<(String, Vec<u8>), String> {
    let mut s = open(https, dir).await?;
    let mut tokens = Vec::new();
    let result = order(&mut s, &mut tokens).await;
    let mut challenges = https.challenges.lock().unwrap_or_else(|p| p.into_inner());
    for t in tokens {
        challenges.remove(&t);
    }
    result
}

async fn order(s: &mut Session<'_>, tokens: &mut Vec<String>) -> Result<(String, Vec<u8>), String> {
    let domain = s.https.opts.domain.clone();
    let new_order = s.new_order.clone();
    let ids = json!({ "identifiers": [{ "type": "dns", "value": domain }] });
    let created = s.post(&new_order, Some(&ids), None).await.map_err(|(_, d)| d)?;
    let order_url = created.location().ok_or("the certificate service made no order")?;
    let order = created.json();
    let authorizations: Vec<String> =
        order["authorizations"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_string)).collect();
    let thumbprint = s.key.thumbprint();
    for authz_url in &authorizations {
        let authz = s.get_json(authz_url).await?;
        if authz["status"] != "pending" {
            continue;
        }
        let challenge = authz["challenges"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| c["type"] == "http-01")
            .ok_or("the certificate service offered no http-01 check")?;
        let token = str_field(challenge, "token")?;
        if token.is_empty() || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err("the certificate service sent a malformed check".into());
        }
        let url = str_field(challenge, "url")?;
        s.https.add_challenge(&token, &format!("{token}.{thumbprint}"));
        tokens.push(token);
        s.post(&url, Some(&json!({})), None).await.map_err(|(_, d)| check_cause(&domain, &d))?;
    }
    let order = poll(s, &order_url, &["ready", "valid"]).await?;
    if order["status"] != "ready" && order["status"] != "valid" {
        return Err(check_cause(&domain, &failed_check(s, &authorizations).await));
    }
    let (key, csr) = der::key_and_csr(&domain)?;
    let order = if order["status"] == "ready" {
        let finalize = str_field(&order, "finalize")?;
        s.post(&finalize, Some(&json!({ "csr": B64.encode(&csr) })), None).await.map_err(|(_, d)| d)?;
        poll(s, &order_url, &["valid"]).await?
    } else {
        order
    };
    if order["status"] != "valid" {
        return Err(format!("the certificate service didn't issue the certificate (order {})", order["status"]));
    }
    let cert_url = str_field(&order, "certificate")?;
    let chain = s
        .post(&cert_url, None, Some("application/pem-certificate-chain"))
        .await
        .map_err(|(_, d)| d)?;
    let chain = String::from_utf8(chain.body.to_vec()).map_err(|_| "the certificate isn't text")?;
    if !chain.contains("-----BEGIN CERTIFICATE-----") {
        return Err("the certificate service sent no certificate".into());
    }
    Ok((chain, key))
}

/// The order until its status is one of `done`, or "invalid", or `POLL_FOR` runs out.
async fn poll(s: &mut Session<'_>, url: &str, done: &[&str]) -> Result<Value, String> {
    let until = tokio::time::Instant::now() + POLL_FOR;
    let mut delay = Duration::from_millis(500);
    loop {
        let order = s.get_json(url).await?;
        let status = order["status"].as_str().unwrap_or_default();
        if done.contains(&status) || status == "invalid" || tokio::time::Instant::now() >= until {
            return Ok(order);
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(Duration::from_secs(5));
    }
}

/// Why the check failed: the challenge's own error from the service.
async fn failed_check(s: &mut Session<'_>, authorizations: &[String]) -> String {
    for url in authorizations {
        if let Ok(authz) = s.get_json(url).await {
            for c in authz["challenges"].as_array().into_iter().flatten() {
                if let Some(detail) = c["error"]["detail"].as_str() {
                    return detail.to_string();
                }
            }
            if authz["status"] == "pending" {
                return "the check didn't finish in time".into();
            }
        }
    }
    "the check failed".into()
}

fn check_cause(domain: &str, detail: &str) -> String {
    format!(
        "the certificate service couldn't check {domain} ({detail}). Point {domain}'s DNS A/AAAA record at this server and open port 80"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_FIXED};

    #[test]
    fn requests_are_es256_jws_the_service_can_check() {
        let key = AccountKey::generate().unwrap();
        let body = key.sign("https://ca.example/new-order", "n0nce", Some("https://ca.example/acct/1"), Some(&json!({"a": 1}))).unwrap();
        let v: Value = serde_json::from_slice(&body).unwrap();
        let protected: Value = serde_json::from_slice(&B64.decode(v["protected"].as_str().unwrap()).unwrap()).unwrap();
        assert_eq!(protected, json!({"alg": "ES256", "nonce": "n0nce", "url": "https://ca.example/new-order", "kid": "https://ca.example/acct/1"}));
        assert_eq!(B64.decode(v["payload"].as_str().unwrap()).unwrap(), br#"{"a":1}"#);
        let input = format!("{}.{}", v["protected"].as_str().unwrap(), v["payload"].as_str().unwrap());
        let sig = B64.decode(v["signature"].as_str().unwrap()).unwrap();
        assert_eq!(sig.len(), 64, "ES256 signatures are r || s");
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, key.pair.public_key().as_ref()).verify(input.as_bytes(), &sig).unwrap();
        // Before the account exists the key itself goes along; POST-as-GET has an empty payload
        let first: Value = serde_json::from_slice(&key.sign("u", "n", None, None).unwrap()).unwrap();
        let protected: Value = serde_json::from_slice(&B64.decode(first["protected"].as_str().unwrap()).unwrap()).unwrap();
        assert_eq!(protected["jwk"]["kty"], "EC");
        assert_eq!(first["payload"], "");
    }

    #[test]
    fn the_thumbprint_follows_rfc_7638() {
        let key = AccountKey::generate().unwrap();
        let jwk = key.jwk();
        assert!(jwk.starts_with(r#"{"crv":"P-256","kty":"EC","x":""#), "{jwk}");
        assert_eq!(key.thumbprint(), B64.encode(ring::digest::digest(&ring::digest::SHA256, jwk.as_bytes())));
        assert_eq!(key.thumbprint().len(), 43);
        // The saved key is the same account
        let again = AccountKey::from_pkcs8(&key.pkcs8).unwrap();
        assert_eq!(again.thumbprint(), key.thumbprint());
    }

    #[test]
    fn problems_read_as_their_detail() {
        let a = Answer {
            status: StatusCode::FORBIDDEN,
            headers: HeaderMap::new(),
            body: Bytes::from_static(br#"{"type":"urn:ietf:params:acme:error:unauthorized","detail":"Invalid response from http://x/"}"#),
        };
        assert_eq!(a.problem(), ("urn:ietf:params:acme:error:unauthorized".into(), "Invalid response from http://x/".into()));
        let bare = Answer { status: StatusCode::BAD_GATEWAY, headers: HeaderMap::new(), body: Bytes::new() };
        assert_eq!(bare.problem().1, "HTTP 502");
    }
}
