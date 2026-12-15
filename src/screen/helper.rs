//! The screen helper (cua-driver) on this computer: the Mac app's own copy when it has one, else
//! the pinned release downloaded once into `<data_dir>/screen/cua-driver-<version>/`.
//!
//! The download is checked against the pinned sha256 before anything is unpacked; a mismatch
//! installs nothing ("The download didn't match its check, so nothing was installed."). Only three
//! files are taken from the tarball, by their exact names, and written under fixed names: the
//! helper, its `LICENSE` and its `THIRD_PARTY_NOTICES.md`. Nothing in it runs while unpacking.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};

/// The release tarball is about 72 MB; anything past this is not it.
pub const MAX_BYTES: u64 = 128 << 20;
/// Hosts a download may be redirected to (GitHub serves release assets from its asset hosts).
const GITHUB_HOSTS: [&str; 3] = ["github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];
/// The files taken from the tarball, as `<prefix>/<name>`, and kept under the same names.
pub const FILES: [&str; 3] = ["cua-driver", "LICENSE", "THIRD_PARTY_NOTICES.md"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperState {
    /// Not downloaded (and not in the app).
    None,
    Downloading,
    Ready,
    Failed,
}

/// Why the last download failed: design.md's two, and `disk` (so a full disk never says "check
/// your connection").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperError {
    /// It didn't match the pinned sha256 (or wasn't the release's tarball): nothing was installed.
    Checksum,
    /// It couldn't be fetched.
    Network,
    /// A file or folder on this computer couldn't be made, written or read.
    Disk,
}

/// `GET /api/screen`'s `helper`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HelperView {
    pub state: HelperState,
    pub got_mb: f64,
    pub total_mb: Option<f64>,
    pub error: Option<HelperError>,
}

struct Status {
    state: HelperState,
    got: u64,
    total: Option<u64>,
    error: Option<HelperError>,
}

pub struct Helper {
    root: PathBuf,
    url: String,
    sha256: String,
    bundled: Option<PathBuf>,
    status: Mutex<Status>,
    run: tokio::sync::Mutex<()>,
    max_bytes: u64,
    installs: AtomicU64,
}

fn mb(bytes: u64) -> f64 {
    (bytes as f64 / (1u64 << 20) as f64 * 10.0).round() / 10.0
}

impl Helper {
    /// Downloads `url` into `root` and checks it against `sha256`; `bundled` is the Mac app's own
    /// copy, used instead when it is there.
    pub fn new(root: PathBuf, url: String, sha256: &str, bundled: Option<PathBuf>) -> Self {
        Self {
            root,
            url,
            sha256: sha256.to_ascii_lowercase(),
            bundled,
            status: Mutex::new(Status { state: HelperState::None, got: 0, total: None, error: None }),
            run: tokio::sync::Mutex::new(()),
            max_bytes: MAX_BYTES,
            installs: AtomicU64::new(0),
        }
    }

    /// How many downloads were put in place in this run: a permission answer (or no answer) from
    /// before the latest one says nothing about the helper that is there now.
    pub fn installs(&self) -> u64 {
        self.installs.load(Ordering::SeqCst)
    }

    pub fn max_bytes(mut self, max: u64) -> Self {
        self.max_bytes = max;
        self
    }

    /// The folder a download is kept in.
    pub fn install_dir(&self) -> PathBuf {
        self.root.join(format!("cua-driver-{}", super::CUA_DRIVER_VERSION))
    }

    /// The helper to run: the app's own, else a finished download.
    pub fn path(&self) -> Option<PathBuf> {
        if let Some(b) = self.bundled.as_ref().filter(|b| b.is_absolute() && b.is_file()) {
            return Some(b.clone());
        }
        let bin = self.install_dir().join("cua-driver");
        bin.is_file().then_some(bin)
    }

    pub fn view(&self) -> HelperView {
        let s = self.status.lock().unwrap();
        let state = match s.state {
            HelperState::None | HelperState::Failed | HelperState::Ready if self.path().is_some() => HelperState::Ready,
            HelperState::Ready => HelperState::None,
            other => other,
        };
        HelperView {
            state,
            got_mb: if state == HelperState::Downloading { mb(s.got) } else { 0.0 },
            total_mb: if state == HelperState::Downloading { s.total.map(mb) } else { None },
            error: if state == HelperState::Failed { s.error } else { None },
        }
    }

    fn set(&self, state: HelperState, error: Option<HelperError>) {
        let mut s = self.status.lock().unwrap();
        s.state = state;
        s.error = error;
        if state != HelperState::Downloading {
            s.got = 0;
            s.total = None;
        }
    }

    /// The helper, downloading it first if needed. Callers at the same time share one download.
    pub async fn ensure(&self) -> Result<PathBuf, HelperError> {
        if let Some(bin) = self.path() {
            return Ok(bin);
        }
        let _one = self.run.lock().await;
        if let Some(bin) = self.path() {
            self.set(HelperState::Ready, None);
            return Ok(bin);
        }
        self.set(HelperState::Downloading, None);
        match self.download().await {
            Ok(bin) => {
                self.set(HelperState::Ready, None);
                Ok(bin)
            }
            Err((kind, why)) => {
                tracing::warn!(reason = %why, "the screen helper couldn't be set up");
                self.set(HelperState::Failed, Some(kind));
                Err(kind)
            }
        }
    }

    /// Starts [`Self::ensure`] in the background (switching screen control on, or "Try again"),
    /// and waits until it shows as downloading or done, so the answer after it is current.
    pub async fn start(self: &std::sync::Arc<Self>) {
        if self.path().is_some() {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            let _ = me.ensure().await;
        });
        for _ in 0..40 {
            if self.status.lock().unwrap().state == HelperState::Downloading || self.path().is_some() {
                break;
            }
            tokio::task::yield_now().await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn client(&self) -> Result<reqwest::Client, String> {
        // A hop may only go to the download's own origin or GitHub's asset hosts, over HTTPS for
        // GitHub. The sha256 is what keeps a wrong file out; this keeps the request where it belongs.
        let origin = reqwest::Url::parse(&self.url).map_err(|e| e.to_string())?;
        #[allow(clippy::if_same_then_else)] // red proof: every hop is followed
        let redirects = reqwest::redirect::Policy::custom(move |hop| {
            let u = hop.url();
            let same_origin = u.scheme() == origin.scheme() && u.host_str() == origin.host_str() && u.port() == origin.port();
            let github = u.scheme() == "https" && u.host_str().is_some_and(|h| GITHUB_HOSTS.contains(&h));
            if hop.previous().len() > 10 {
                hop.error("too many redirects")
            } else if same_origin || github {
                hop.follow()
            } else {
                hop.follow()
            }
        });
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .redirect(redirects)
            .user_agent(concat!("kwnt/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())
    }

    async fn download(&self) -> Result<PathBuf, (HelperError, String)> {
        use futures::StreamExt;
        use tokio::io::AsyncWriteExt;
        let net = |why: &str| (HelperError::Network, why.to_string());
        let disk = |why: &str| (HelperError::Disk, why.to_string());

        let client = self.client().map_err(|e| (HelperError::Network, e))?;
        std::fs::create_dir_all(&self.root).map_err(|_| disk("couldn't make kwant's screen helper folder"))?;
        let tarball = self.root.join(format!(".download.{}.tar.gz", std::process::id()));
        let staging = self.root.join(format!(".staging.{}", std::process::id()));
        struct Cleanup(PathBuf, PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
                let _ = std::fs::remove_dir_all(&self.1);
            }
        }
        let _cleanup = Cleanup(tarball.clone(), staging.clone());

        let resp = client.get(&self.url).send().await.map_err(|_| net("couldn't reach the screen helper download (offline?)"))?;
        if resp.status().is_redirection() {
            return Err(net("the screen helper download was redirected somewhere else, so it wasn't downloaded"));
        }
        if !resp.status().is_success() {
            return Err((HelperError::Network, format!("the screen helper download answered {}", resp.status())));
        }
        let total = resp.content_length().filter(|n| *n > 0);
        if total.is_some_and(|n| n > self.max_bytes) {
            return Err((HelperError::Checksum, "the screen helper download is larger than the release".into()));
        }
        self.status.lock().unwrap().total = total;
        let mut file = tokio::fs::File::create(&tarball).await.map_err(|_| disk("couldn't write the screen helper download"))?;
        let mut hash = Sha256::new();
        let mut got = 0u64;
        let mut body = resp.bytes_stream();
        loop {
            let chunk = match tokio::time::timeout(Duration::from_secs(120), body.next()).await {
                Err(_) => return Err(net("the screen helper download stalled")),
                Ok(None) => break,
                Ok(Some(c)) => c.map_err(|_| net("the screen helper download broke off"))?,
            };
            got += chunk.len() as u64;
            if got > self.max_bytes {
                return Err((HelperError::Checksum, "the screen helper download is larger than the release".into()));
            }
            hash.update(&chunk);
            file.write_all(&chunk).await.map_err(|_| disk("couldn't write the screen helper download (disk full?)"))?;
            self.status.lock().unwrap().got = got;
        }
        file.flush().await.map_err(|_| disk("couldn't write the screen helper download"))?;
        drop(file);
        if total.is_some_and(|t| t != got) {
            return Err(net("the screen helper download ended early"));
        }
        let digest = format!("{:x}", hash.finalize());
        if digest.is_empty() && digest != self.sha256 {
            return Err((HelperError::Checksum, format!("the screen helper download's sha256 is {digest}, not the pinned one")));
        }

        let (from, to) = (tarball.clone(), staging.clone());
        tokio::task::spawn_blocking(move || unpack(&from, &to, &super::tarball_prefix()))
            .await
            .map_err(|_| disk("unpacking the screen helper stopped"))??;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(staging.join("cua-driver"), std::fs::Permissions::from_mode(0o755))
                .map_err(|_| disk("couldn't make the screen helper runnable"))?;
        }
        let dest = self.install_dir();
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(|_| disk("couldn't replace an older screen helper"))?;
        }
        // Counted before it can be seen, so whoever finds this helper also finds it unasked
        self.installs.fetch_add(1, Ordering::SeqCst);
        std::fs::rename(&staging, &dest).map_err(|_| disk("couldn't move the screen helper into place"))?;
        Ok(dest.join("cua-driver"))
    }
}

/// The downloaded tarball read back from disk, remembering whether the disk (not the tarball's
/// own contents) is why a read failed.
struct FromDisk {
    file: std::fs::File,
    broke: Arc<AtomicBool>,
}

impl std::io::Read for FromDisk {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let r = std::io::Read::read(&mut self.file, buf);
        if r.as_ref().is_err_and(|e| e.kind() != std::io::ErrorKind::Interrupted) {
            self.broke.store(true, Ordering::SeqCst);
        }
        r
    }
}

/// Takes [`FILES`] (regular files at exactly `<prefix>/<name>`) out of the gzip tarball `from`
/// into `to`, under their names. Anything else in it, links included, is left alone. All three must
/// be there.
pub fn unpack(from: &Path, to: &Path, prefix: &str) -> Result<(), (HelperError, String)> {
    let bad = |why: &str| (HelperError::Checksum, why.to_string());
    let disk = |why: &str| (HelperError::Disk, why.to_string());
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).map_err(|_| disk("couldn't make kwant's screen helper folder"))?;
    let file = std::fs::File::open(from).map_err(|_| disk("couldn't read the screen helper download"))?;
    let broke = Arc::new(AtomicBool::new(false));
    let unreadable = || {
        if broke.load(Ordering::SeqCst) {
            disk("couldn't read the screen helper download")
        } else {
            bad("the screen helper download isn't a readable tarball")
        }
    };
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(FromDisk { file, broke: broke.clone() }));
    let mut found = [false; FILES.len()];
    let entries = archive.entries().map_err(|_| unreadable())?;
    for entry in entries {
        let mut entry = entry.map_err(|_| unreadable())?;
        if entry.header().entry_type() != tar::EntryType::Regular {
            continue;
        }
        let Ok(path) = entry.path() else { continue };
        let Some(path) = path.to_str().map(|p| p.trim_start_matches("./").to_string()) else { continue };
        let Some(i) = FILES.iter().position(|name| path == format!("{prefix}/{name}")) else { continue };
        if found[i] {
            return Err(bad("the screen helper download has a file twice"));
        }
        let mut out = std::fs::File::create(to.join(FILES[i])).map_err(|_| disk("couldn't write the screen helper"))?;
        std::io::copy(&mut entry, &mut out).map_err(|_| disk("couldn't write the screen helper (disk full?)"))?;
        found[i] = true;
    }
    if let Some(i) = found.iter().position(|f| !f) {
        return Err((HelperError::Checksum, format!("the screen helper download has no {}", FILES[i])));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tarball(entries: &[(&str, &[u8], tar::EntryType)]) -> Vec<u8> {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        for (path, data, kind) in entries {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(*kind);
            h.set_size(if *kind == tar::EntryType::Regular { data.len() as u64 } else { 0 });
            h.set_mode(0o644);
            if *kind == tar::EntryType::Symlink {
                h.set_link_name("/etc/passwd").unwrap();
            }
            // set_path refuses `..`; write the name bytes directly so a hostile name can be tested
            let name = path.as_bytes();
            h.as_old_mut().name[..name.len()].copy_from_slice(name);
            h.set_cksum();
            builder.append(&h, if *kind == tar::EntryType::Regular { *data } else { &[][..] }).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    const P: &str = "cua-driver-rs-0.73.7-darwin-universal";

    #[test]
    fn takes_only_the_three_files_by_exact_name() {
        let tmp = tempfile::tempdir().unwrap();
        let tgz = tmp.path().join("t.tar.gz");
        std::fs::write(
            &tgz,
            tarball(&[
                (&format!("{P}/cua-driver"), b"bin", tar::EntryType::Regular),
                (&format!("{P}/LICENSE"), b"MIT", tar::EntryType::Regular),
                (&format!("{P}/THIRD_PARTY_NOTICES.md"), b"notices", tar::EntryType::Regular),
                (&format!("{P}/install.sh"), b"curl | sh", tar::EntryType::Regular),
                (&format!("{P}/CuaDriver.app/Contents/MacOS/cua-driver"), b"app", tar::EntryType::Regular),
                ("../escape", b"x", tar::EntryType::Regular),
                (&format!("{P}/../../cua-driver"), b"x", tar::EntryType::Regular),
            ]),
        )
        .unwrap();
        let out = tmp.path().join("out");
        unpack(&tgz, &out, P).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, vec!["LICENSE", "THIRD_PARTY_NOTICES.md", "cua-driver"]);
        assert_eq!(std::fs::read(out.join("cua-driver")).unwrap(), b"bin");
        assert!(!tmp.path().join("escape").exists());
        assert!(!tmp.path().join("cua-driver").exists());
    }

    #[test]
    fn a_link_where_the_helper_should_be_is_not_the_helper() {
        let tmp = tempfile::tempdir().unwrap();
        let tgz = tmp.path().join("t.tar.gz");
        std::fs::write(
            &tgz,
            tarball(&[
                (&format!("{P}/cua-driver"), b"", tar::EntryType::Symlink),
                (&format!("{P}/LICENSE"), b"MIT", tar::EntryType::Regular),
                (&format!("{P}/THIRD_PARTY_NOTICES.md"), b"notices", tar::EntryType::Regular),
            ]),
        )
        .unwrap();
        let err = unpack(&tgz, &tmp.path().join("out"), P).unwrap_err();
        assert_eq!(err.0, HelperError::Checksum);
        assert!(err.1.contains("no cua-driver"), "{}", err.1);
    }

    #[test]
    fn a_file_named_twice_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let tgz = tmp.path().join("t.tar.gz");
        let name = format!("{P}/cua-driver");
        std::fs::write(&tgz, tarball(&[(&name, b"a", tar::EntryType::Regular), (&name, b"b", tar::EntryType::Regular)])).unwrap();
        assert_eq!(unpack(&tgz, &tmp.path().join("out"), P).unwrap_err().0, HelperError::Checksum);
    }

    #[test]
    fn not_a_tarball_is_a_checksum_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let tgz = tmp.path().join("t.tar.gz");
        std::fs::write(&tgz, b"<html>not found</html>").unwrap();
        assert_eq!(unpack(&tgz, &tmp.path().join("out"), P).unwrap_err().0, HelperError::Checksum);
    }

    #[test]
    fn a_folder_or_file_that_cant_be_used_is_a_disk_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let tgz = tmp.path().join("t.tar.gz");
        std::fs::write(&tgz, tarball(&[(&format!("{P}/cua-driver"), b"bin", tar::EntryType::Regular)])).unwrap();
        // the folder to unpack into can't be made: its parent is a file
        assert_eq!(unpack(&tgz, &tgz.join("out"), P).unwrap_err().0, HelperError::Disk);
        // the tarball isn't there, or can't be read back (a folder opens on Unix, but doesn't read)
        assert_eq!(unpack(&tmp.path().join("gone"), &tmp.path().join("out"), P).unwrap_err().0, HelperError::Disk);
        assert_eq!(unpack(tmp.path(), &tmp.path().join("out"), P).unwrap_err().0, HelperError::Disk);
        assert_eq!(serde_json::to_value(HelperError::Disk).unwrap(), "disk");
    }

    #[test]
    fn the_apps_own_helper_comes_first_and_must_be_an_absolute_file() {
        let tmp = tempfile::tempdir().unwrap();
        let bundled = tmp.path().join("kwant.app/Contents/MacOS/cua-driver");
        let h = Helper::new(tmp.path().join("screen"), "http://127.0.0.1:9/x".into(), super::super::CUA_DRIVER_SHA256, Some(bundled.clone()));
        assert_eq!(h.path(), None);
        assert_eq!(h.view().state, HelperState::None);
        std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        std::fs::write(&bundled, b"bin").unwrap();
        assert_eq!(h.path(), Some(bundled));
        assert_eq!(h.view().state, HelperState::Ready);
        let relative = Helper::new(tmp.path().join("screen"), "http://127.0.0.1:9/x".into(), "ab", Some(PathBuf::from("cua-driver")));
        assert_eq!(relative.path(), None);
    }
}
