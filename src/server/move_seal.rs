//! Away P1c: saved keys travel sealed to the server a space moves to.
//!
//! The server keeps one long-lived **move key**, an X25519 key pair made on first use. Its private
//! half is `<data_dir>/move-key.json` (mode 0600) and never leaves that file: not in a log, an
//! error, an event or an answer. The signed-in person reads the public half with
//! `GET /api/spaces/move/key` → `{alg, key_id, public_key}`.
//!
//! The sending kwant seals with an ephemeral key pair, a sealed box in the libsodium sense built
//! from standard parts:
//!
//! - `shared = X25519(ephemeral secret, server public)`, refused when it isn't contributory (a
//!   low-order public key);
//! - `key = HKDF-SHA256(salt = ephemeral public || server public, ikm = shared,
//!   info = "kwant.move/1 sealed_keys")`, 32 bytes;
//! - `ciphertext = ChaCha20-Poly1305(key, random 96-bit nonce, plaintext,
//!   aad = format | alg | key_id | count | context)`, where `context` ties the box to one archive
//!   (the source space and its `exported_at`).
//!
//! X25519 comes from `x25519-dalek` (ring's X25519 is ephemeral-only); HKDF, the AEAD and the
//! random bytes come from `ring`. Nothing here is a home-made primitive.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305, NONCE_LEN};
use ring::hkdf::{Salt, HKDF_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, Zeroizing};

/// The construction, by name: what `alg` says on the key and on a box.
pub const ALG: &str = "x25519-hkdf-sha256-chacha20poly1305";
/// The sealed part of a `kwant.move/1` archive.
pub const SEALED_ENTRY: &str = "sealed_keys.json";
pub const SEALED_FORMAT: &str = "kwant.sealed/1";
const KEY_FILE: &str = "move-key.json";
const INFO: &[u8] = b"kwant.move/1 sealed_keys";
/// A box bigger than this isn't one (a space's keys and connection settings are small).
pub const MAX_SEALED_BYTES: u64 = 4 * 1024 * 1024;

/// The public half, as the server hands it out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicMoveKey {
    pub alg: String,
    pub key_id: String,
    /// 32 bytes, base64.
    pub public_key: String,
}

impl PublicMoveKey {
    fn bytes(&self) -> Result<[u8; 32], SealError> {
        if self.alg != ALG {
            return Err(SealError::Alg);
        }
        let raw = B64.decode(self.public_key.trim()).map_err(|_| SealError::BadKey)?;
        let pk: [u8; 32] = raw.try_into().map_err(|_| SealError::BadKey)?;
        if key_id_of(&pk) != self.key_id {
            return Err(SealError::BadKey);
        }
        Ok(pk)
    }

    /// Whether a box can be sealed to it: the method, the id and a key that isn't low-order.
    pub fn usable(&self) -> bool {
        seal(self, "", 0, b"").is_ok()
    }
}

/// The server's key pair. Its `Debug` never shows the secret.
pub struct MoveKey {
    pub key_id: String,
    secret: StaticSecret,
    public: PublicKey,
}

impl std::fmt::Debug for MoveKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MoveKey").field("key_id", &self.key_id).field("secret", &"[hidden]").finish()
    }
}

impl MoveKey {
    pub fn public(&self) -> PublicMoveKey {
        PublicMoveKey { alg: ALG.into(), key_id: self.key_id.clone(), public_key: B64.encode(self.public.as_bytes()) }
    }

    fn from_secret(bytes: [u8; 32]) -> Self {
        let secret = StaticSecret::from(bytes);
        let public = PublicKey::from(&secret);
        Self { key_id: key_id_of(public.as_bytes()), secret, public }
    }

    /// A new random key pair (not saved).
    pub fn generate() -> Result<Self, SealError> {
        let mut b = Zeroizing::new([0u8; 32]);
        SystemRandom::new().fill(b.as_mut()).map_err(|_| SealError::Random)?;
        Ok(Self::from_secret(*b))
    }
}

/// `mk_` and the first 16 hex digits of SHA-256 over the public key.
pub fn key_id_of(public: &[u8; 32]) -> String {
    let d = Sha256::digest(public);
    let hex: String = d.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("mk_{hex}")
}

#[derive(Serialize, Deserialize)]
struct KeyFile {
    alg: String,
    key_id: String,
    secret: String,
    created_at: String,
}

impl Drop for KeyFile {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

fn key_path(data_dir: &Path) -> PathBuf {
    data_dir.join(KEY_FILE)
}

/// The saved key pair, or `None` when this server has none yet. A file that can't be read as one
/// is an error (never replaced silently: boxes sealed to it would stop opening).
pub fn load(data_dir: &Path) -> std::io::Result<Option<MoveKey>> {
    let raw = match std::fs::read(key_path(data_dir)) {
        Ok(b) => Zeroizing::new(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let bad = || std::io::Error::new(std::io::ErrorKind::InvalidData, "move-key.json isn't a move key");
    let file: KeyFile = serde_json::from_slice(&raw).map_err(|_| bad())?;
    if file.alg != ALG {
        return Err(bad());
    }
    let mut decoded = Zeroizing::new(B64.decode(file.secret.trim()).map_err(|_| bad())?);
    if decoded.len() != 32 {
        return Err(bad());
    }
    let mut bytes = Zeroizing::new([0u8; 32]);
    bytes.copy_from_slice(&decoded);
    decoded.zeroize();
    let key = MoveKey::from_secret(*bytes);
    if key.key_id != file.key_id {
        return Err(bad());
    }
    Ok(Some(key))
}

/// The saved key pair, made and saved (0600, never overwriting) on first use.
pub fn load_or_create(data_dir: &Path) -> std::io::Result<MoveKey> {
    if let Some(k) = load(data_dir)? {
        return Ok(k);
    }
    let key = MoveKey::generate().map_err(std::io::Error::other)?;
    let file = KeyFile {
        alg: ALG.into(),
        key_id: key.key_id.clone(),
        secret: B64.encode(key.secret.as_bytes()),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let text = Zeroizing::new(serde_json::to_string_pretty(&file).map_err(std::io::Error::other)?);
    std::fs::create_dir_all(data_dir)?;
    match create_private(&key_path(data_dir), text.as_bytes()) {
        Ok(()) => Ok(key),
        // Another request made it first: theirs counts
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => load(data_dir)?.ok_or(e),
        Err(e) => Err(e),
    }
}

/// Writes a new file, mode 0600 from the start; fails when one is there.
fn create_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let tmp = path.with_extension(format!("json.{}.tmp", uuid::Uuid::new_v4().simple()));
    let mut f = opts.open(&tmp)?;
    let written = f.write_all(bytes).and_then(|_| f.sync_all());
    drop(f);
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    // A hard link never replaces an existing file, so the first key made stays the key
    let linked = std::fs::hard_link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    linked
}

/// One sealed box, as `sealed_keys.json` carries it. Only `count` (how many keys are inside) is
/// readable without the server's private key; the names are already in `move.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub format: String,
    pub alg: String,
    pub key_id: String,
    pub count: usize,
    /// The sender's ephemeral X25519 public key, base64.
    pub epk: String,
    pub nonce: String,
    pub ciphertext: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SealError {
    #[error("the server's move key isn't one kwant can seal to")]
    BadKey,
    #[error("the server's move key is for another method")]
    Alg,
    #[error("no random bytes")]
    Random,
    #[error("the server's move key can't be used")]
    LowOrder,
    #[error("sealing failed")]
    Seal,
}

/// Why a box didn't open. The words are safe to show; none of them carries a key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    #[error("this server has no move key any more, so it can't open them")]
    NoKey,
    #[error("they were locked with another server's key")]
    OtherKey,
    #[error("they were locked in a way this kwant doesn't know")]
    Unknown,
    #[error("the locked part was changed or damaged on the way")]
    Tampered,
}

fn aad(format: &str, alg: &str, key_id: &str, count: usize, context: &str) -> Vec<u8> {
    format!("{format}|{alg}|{key_id}|{count}|{context}").into_bytes()
}

fn derive(shared: &[u8; 32], epk: &[u8; 32], recipient: &[u8; 32]) -> Result<LessSafeKey, ()> {
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(epk);
    salt[32..].copy_from_slice(recipient);
    let prk = Salt::new(HKDF_SHA256, &salt).extract(shared);
    let okm = prk.expand(&[INFO], &CHACHA20_POLY1305).map_err(|_| ())?;
    Ok(LessSafeKey::new(UnboundKey::from(okm)))
}

/// Seals `plain` to the server's key. `context` names the archive the box belongs to.
pub fn seal(to: &PublicMoveKey, context: &str, count: usize, plain: &[u8]) -> Result<Envelope, SealError> {
    let server = to.bytes()?;
    let rng = SystemRandom::new();
    let mut eb = Zeroizing::new([0u8; 32]);
    rng.fill(eb.as_mut()).map_err(|_| SealError::Random)?;
    let esk = StaticSecret::from(*eb);
    let epk = PublicKey::from(&esk);
    let shared = esk.diffie_hellman(&PublicKey::from(server));
    if !shared.was_contributory() {
        return Err(SealError::LowOrder);
    }
    let key = derive(shared.as_bytes(), epk.as_bytes(), &server).map_err(|_| SealError::Seal)?;
    let mut nonce = [0u8; NONCE_LEN];
    rng.fill(&mut nonce).map_err(|_| SealError::Random)?;
    let mut buf = plain.to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(aad(SEALED_FORMAT, ALG, &to.key_id, count, context)),
        &mut buf,
    )
    .map_err(|_| SealError::Seal)?;
    Ok(Envelope {
        format: SEALED_FORMAT.into(),
        alg: ALG.into(),
        key_id: to.key_id.clone(),
        count,
        epk: B64.encode(epk.as_bytes()),
        nonce: B64.encode(nonce),
        ciphertext: B64.encode(buf),
    })
}

/// Opens a box with the server's key, for the archive `context` names. Anything short of an
/// intact box sealed to this key for this archive is an error, never part of the plaintext.
pub fn open(key: Option<&MoveKey>, env: &Envelope, context: &str) -> Result<Zeroizing<Vec<u8>>, OpenError> {
    if env.format != SEALED_FORMAT || env.alg != ALG {
        return Err(OpenError::Unknown);
    }
    let Some(key) = key else { return Err(OpenError::NoKey) };
    if env.key_id != key.key_id {
        return Err(OpenError::OtherKey);
    }
    let epk: [u8; 32] = B64.decode(env.epk.trim()).ok().and_then(|b| b.try_into().ok()).ok_or(OpenError::Tampered)?;
    let nonce: [u8; NONCE_LEN] = B64.decode(env.nonce.trim()).ok().and_then(|b| b.try_into().ok()).ok_or(OpenError::Tampered)?;
    let mut buf = Zeroizing::new(B64.decode(env.ciphertext.trim()).map_err(|_| OpenError::Tampered)?);
    let shared = key.secret.diffie_hellman(&PublicKey::from(epk));
    if !shared.was_contributory() {
        return Err(OpenError::Tampered);
    }
    let aead = derive(shared.as_bytes(), &epk, key.public.as_bytes()).map_err(|_| OpenError::Tampered)?;
    let n = aead
        .open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(aad(&env.format, &env.alg, &env.key_id, env.count, context)), &mut buf)
        .map_err(|_| OpenError::Tampered)?
        .len();
    buf.truncate(n);
    Ok(buf)
}

/// What ties a box to one archive: the source space and when the archive was made.
pub fn archive_context(source_space_id: &str, exported_at: &str) -> String {
    format!("{source_space_id}|{exported_at}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_opens_only_with_its_key_and_its_archive() {
        let k = MoveKey::generate().unwrap();
        let pk = k.public();
        let env = seal(&pk, "spc_a|t1", 2, b"two keys").unwrap();
        assert_eq!(&open(Some(&k), &env, "spc_a|t1").unwrap()[..], b"two keys");
        assert!(!env.ciphertext.contains("two keys"));
        // Another archive, another key, no key, a changed count or byte
        assert_eq!(open(Some(&k), &env, "spc_a|t2").unwrap_err(), OpenError::Tampered);
        let other = MoveKey::generate().unwrap();
        assert_eq!(open(Some(&other), &env, "spc_a|t1").unwrap_err(), OpenError::OtherKey);
        let mut forged = env.clone();
        forged.key_id = other.key_id.clone();
        assert_eq!(open(Some(&other), &forged, "spc_a|t1").unwrap_err(), OpenError::Tampered);
        assert_eq!(open(None, &env, "spc_a|t1").unwrap_err(), OpenError::NoKey);
        let mut more = env.clone();
        more.count = 3;
        assert_eq!(open(Some(&k), &more, "spc_a|t1").unwrap_err(), OpenError::Tampered);
        let mut flipped = env.clone();
        let mut ct = B64.decode(&flipped.ciphertext).unwrap();
        ct[0] ^= 1;
        flipped.ciphertext = B64.encode(ct);
        assert_eq!(open(Some(&k), &flipped, "spc_a|t1").unwrap_err(), OpenError::Tampered);
        let mut alg = env;
        alg.alg = "rot13".into();
        assert_eq!(open(Some(&k), &alg, "spc_a|t1").unwrap_err(), OpenError::Unknown);
    }

    /// Back-compat vector (R3, the RustCrypto bump): a box sealed outside kwnt (Python
    /// `cryptography`: X25519, HKDF-SHA256, ChaCha20-Poly1305) to a fixed key saved the way
    /// x25519-dalek 2 builds wrote it. A newer x25519-dalek or sha2 must still load that key
    /// and open the box, or archives made before the bump would stop opening.
    #[test]
    fn a_box_sealed_before_the_crypto_bump_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let file = serde_json::json!({
            "alg": ALG,
            "key_id": "mk_aaa8fff703b50b22",
            "secret": "AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA=",
            "created_at": "2026-12-16T00:00:00Z",
        });
        std::fs::write(dir.path().join(KEY_FILE), file.to_string()).unwrap();
        let k = load(dir.path()).unwrap().unwrap();
        assert_eq!(k.public().public_key, "B6N8vBQgk8i3VdwbEOhstCY3StFqqFPtC9/AsrhtHHw=");
        assert_eq!(key_id_of(k.public.as_bytes()), "mk_aaa8fff703b50b22");
        let env = Envelope {
            format: SEALED_FORMAT.into(),
            alg: ALG.into(),
            key_id: "mk_aaa8fff703b50b22".into(),
            count: 2,
            epk: "VxR2nRFr92Q2rnS8eT0sMK0ZA8WaxSc4BcfiaYtBDDY=".into(),
            nonce: "yMnKy8zNzs/Q0dLT".into(),
            ciphertext: "C0Y0NdvHfX+8YrSc0lrC+tHJ5/Z3s/anjiQkUhkXMnXjPNPeQsi8Wb7AvTFIU1hGAxSrkBRY37bZ2vyExQ==".into(),
        };
        let plain = open(Some(&k), &env, "spc_kat|2026-12-16T00:00:00Z").unwrap();
        assert_eq!(&plain[..], br#"{"DUMMY_KEY_A":"kat-1","DUMMY_KEY_B":"kat-2"}"#);
        assert_eq!(open(Some(&k), &env, "spc_kat|other").unwrap_err(), OpenError::Tampered);
    }

    #[test]
    fn a_public_key_must_match_its_id_and_not_be_low_order() {
        let k = MoveKey::generate().unwrap();
        let mut pk = k.public();
        pk.key_id = "mk_0000000000000000".into();
        assert!(matches!(seal(&pk, "c", 0, b""), Err(SealError::BadKey)));
        let zero = [0u8; 32];
        let low = PublicMoveKey { alg: ALG.into(), key_id: key_id_of(&zero), public_key: B64.encode(zero) };
        assert!(matches!(seal(&low, "c", 0, b""), Err(SealError::LowOrder)));
    }

    #[test]
    fn the_key_file_is_private_made_once_and_never_in_debug() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).unwrap().is_none());
        let a = load_or_create(dir.path()).unwrap();
        let b = load_or_create(dir.path()).unwrap();
        assert_eq!(a.public(), b.public());
        let raw = std::fs::read_to_string(dir.path().join(KEY_FILE)).unwrap();
        let secret = serde_json::from_str::<serde_json::Value>(&raw).unwrap()["secret"].as_str().unwrap().to_string();
        assert!(!format!("{a:?}").contains(&secret));
        assert!(!serde_json::to_string(&a.public()).unwrap().contains(&secret));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(dir.path().join(KEY_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // No leftovers from the write
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        std::fs::write(dir.path().join(KEY_FILE), "{}").unwrap();
        assert!(load_or_create(dir.path()).is_err(), "a broken key file is never replaced silently");
    }
}
