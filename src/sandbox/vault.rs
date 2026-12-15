//! Which store saved passwords live in: the built-in encrypted files by default, or the person's
//! Bitwarden vault once they unlock one ([`BitwardenStore`]). While Bitwarden is set up it is the
//! only store used; locked, nothing is filled and nothing can be read or saved until the person
//! unlocks it again. Forgetting Bitwarden goes back to the built-in store.

use super::bitwarden::BitwardenStore;
use super::credentials::{open_store, stored_owners, Credential, CredentialMeta, CredentialStore, StoreError, VAULT_DIR};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The owner [`PasswordVault::key_opens`] reads when no saved-password file exists: never a real
/// owner (those are uuids), so the read finds no file and writes nothing.
const READY_PROBE_OWNER: &str = "kwnt-ready-probe";

pub struct PasswordVault {
    local: Arc<dyn CredentialStore>,
    bitwarden: BitwardenStore,
    /// `<data_dir>/kwnt-vault`, where the built-in store keeps one file per owner.
    dir: PathBuf,
}

impl std::fmt::Debug for PasswordVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PasswordVault").field("bitwarden", &self.bitwarden).finish_non_exhaustive()
    }
}

/// What a move from the built-in store to Bitwarden did.
#[derive(Debug, Default, Clone, serde::Serialize, PartialEq)]
pub struct Migration {
    pub moved: usize,
    pub failed: usize,
}

impl PasswordVault {
    /// The vault under `data_dir`: the built-in store and the saved Bitwarden settings, locked.
    pub fn open(data_dir: &Path) -> Self {
        Self::new(open_store(data_dir), data_dir)
    }

    pub fn new(local: Arc<dyn CredentialStore>, data_dir: &Path) -> Self {
        let dir = data_dir.join(VAULT_DIR);
        Self { local, bitwarden: BitwardenStore::open(&dir), dir }
    }

    pub fn bitwarden(&self) -> &BitwardenStore {
        &self.bitwarden
    }

    pub fn local(&self) -> &dyn CredentialStore {
        self.local.as_ref()
    }

    /// `"bitwarden"` once the person set Bitwarden up, else `"local"`.
    pub fn store_name(&self) -> &'static str {
        if self.bitwarden.is_configured() {
            "bitwarden"
        } else {
            "local"
        }
    }

    /// Whether saved passwords can't be used until the person unlocks Bitwarden.
    pub async fn is_locked(&self) -> bool {
        self.bitwarden.is_configured() && !self.bitwarden.is_unlocked().await
    }

    fn active(&self) -> &dyn CredentialStore {
        if self.bitwarden.is_configured() {
            &self.bitwarden
        } else {
            self.local.as_ref()
        }
    }

    /// Moves every password the built-in store holds into the unlocked Bitwarden vault, including
    /// those of deleted teams, channels and bots (audit F-11). Each is deleted locally only after
    /// Bitwarden has it; one that fails stays where it was, and a file no owner opens counts as
    /// one failure.
    pub async fn move_local_to_bitwarden(&self) -> Result<Migration, StoreError> {
        if !self.bitwarden.is_unlocked().await {
            return Err(StoreError::Locked);
        }
        let mut done = Migration::default();
        for owner in stored_owners(&self.dir) {
            let Ok(list) = self.local.list(&owner).await else {
                done.failed += 1;
                continue;
            };
            for meta in list {
                let Ok(Some(c)) = self.local.get(&owner, &meta.id).await else {
                    done.failed += 1;
                    continue;
                };
                match self.bitwarden.save(&owner, &c.meta.origin, &c.meta.username, &c.password).await {
                    Ok(_) if self.local.delete(&owner, &meta.id).await.is_ok() => done.moved += 1,
                    Ok(_) => done.failed += 1,
                    Err(StoreError::Locked) => return Err(StoreError::Locked),
                    Err(e) => {
                        tracing::warn!(error = %e, "a saved password could not be moved to Bitwarden");
                        done.failed += 1;
                    }
                }
            }
        }
        Ok(done)
    }

    /// How many passwords the built-in store holds: every file in it, including those of deleted
    /// owners (audit F-11). A file that doesn't open counts as one, since a bot with the key might.
    pub async fn local_count(&self) -> usize {
        let mut n = 0;
        for owner in stored_owners(&self.dir) {
            n += self.local.list(&owner).await.map(|l| l.len()).unwrap_or(1);
        }
        n
    }

    /// kwant Cloud O2 (`/api/ready`): whether the built-in store opens with its key. Reads the
    /// saved-password files named after their owner, which need the key to decrypt, until one
    /// opens. It fails only when there are some and none opens: one unreadable file (a deleted
    /// bot's, or from before the key was replaced) says nothing about the key. With no such file
    /// it reads an owner that has none, which only a store that opened answers. Bitwarden being
    /// set up and locked is not a failure: after every restart it waits for the person to unlock
    /// it, and a readiness check that failed on that would roll back every update.
    pub async fn key_opens(&self) -> Result<(), StoreError> {
        // A hashed file name (`h-…`) can't be opened by its stem (the owner is the sealed data)
        let mut failed = None;
        for owner in stored_owners(&self.dir).into_iter().filter(|o| !o.starts_with("h-")) {
            match self.local.list(&owner).await {
                Ok(_) => return Ok(()),
                Err(e) => failed = Some(e),
            }
        }
        match failed {
            Some(e) => Err(e),
            None => self.local.list(READY_PROBE_OWNER).await.map(|_| ()),
        }
    }

    /// Deletes the built-in store's file for a team, channel or bot that was deleted. Bitwarden
    /// items are the person's own and stay.
    pub async fn forget_local_owner(&self, owner: &str) -> Result<(), StoreError> {
        self.local.forget_owner(owner).await
    }
}

#[async_trait::async_trait]
impl CredentialStore for PasswordVault {
    async fn list(&self, owner: &str) -> Result<Vec<CredentialMeta>, StoreError> {
        self.active().list(owner).await
    }
    async fn get(&self, owner: &str, id: &str) -> Result<Option<Credential>, StoreError> {
        self.active().get(owner, id).await
    }
    async fn for_origin(&self, owner: &str, origin: &str) -> Result<Option<Credential>, StoreError> {
        self.active().for_origin(owner, origin).await
    }
    async fn save(&self, owner: &str, origin: &str, username: &str, password: &str) -> Result<CredentialMeta, StoreError> {
        self.active().save(owner, origin, username, password).await
    }
    async fn delete(&self, owner: &str, id: &str) -> Result<bool, StoreError> {
        self.active().delete(owner, id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox::bitwarden::{BitwardenConfig, CONFIG_FILE};

    #[tokio::test]
    async fn key_opens_reads_a_saved_file_and_ignores_a_locked_bitwarden() {
        let dir = tempfile::tempdir().unwrap();
        let vault = PasswordVault::open(dir.path());
        assert!(vault.key_opens().await.is_ok(), "an empty store that opened");
        vault.save("team-1", "https://example.com", "alice", "DUMMY-PW").await.unwrap();
        assert!(vault.key_opens().await.is_ok());
        assert!(!dir.path().join(VAULT_DIR).join(format!("{READY_PROBE_OWNER}.bin")).exists(), "the probe writes nothing");

        // A file sealed under another owner's name doesn't open with this key and owner. One such
        // leftover (a deleted bot's, or from before the key was replaced) beside a good file is fine
        let files = dir.path().join(VAULT_DIR);
        std::fs::copy(files.join("team-1.bin"), files.join("team-0.bin")).unwrap();
        assert!(vault.key_opens().await.is_ok(), "the key opens team-1");
        // None opens: the key is the wrong one
        std::fs::rename(files.join("team-1.bin"), dir.path().join("team-1.aside")).unwrap();
        assert!(matches!(vault.key_opens().await, Err(StoreError::Crypto)));
        std::fs::rename(dir.path().join("team-1.aside"), files.join("team-1.bin")).unwrap();
        std::fs::remove_file(files.join("team-0.bin")).unwrap();

        // Bitwarden set up and locked (every restart): the built-in store still answers
        std::fs::write(
            dir.path().join(VAULT_DIR).join(CONFIG_FILE),
            serde_json::to_vec(&BitwardenConfig {
                server_url: "https://vault.bitwarden.com".into(),
                email: "a@b.c".into(),
                client_id: None,
                device_id: "d".into(),
            })
            .unwrap(),
        )
        .unwrap();
        let vault = PasswordVault::open(dir.path());
        assert!(vault.is_locked().await);
        assert!(vault.key_opens().await.is_ok());

        // A key file of the wrong size: the store never opened
        let bad = tempfile::tempdir().unwrap();
        std::fs::write(bad.path().join(super::super::credentials::KEY_FILE), b"short").unwrap();
        assert!(PasswordVault::open(bad.path()).key_opens().await.is_err());
    }

    #[tokio::test]
    async fn local_by_default_and_locked_once_bitwarden_is_set_up() {
        let dir = tempfile::tempdir().unwrap();
        let vault = PasswordVault::open(dir.path());
        assert_eq!(vault.store_name(), "local");
        assert!(!vault.is_locked().await);
        vault.save("team-1", "https://example.com", "alice", "DUMMY-PW").await.unwrap();
        assert!(vault.for_origin("team-1", "https://example.com/login").await.unwrap().is_some());

        std::fs::write(
            dir.path().join(VAULT_DIR).join(CONFIG_FILE),
            serde_json::to_vec(&BitwardenConfig {
                server_url: "https://vault.bitwarden.com".into(),
                email: "a@b.c".into(),
                client_id: None,
                device_id: "d".into(),
            })
            .unwrap(),
        )
        .unwrap();
        // After a restart with Bitwarden set up: locked, nothing filled, the local store unused
        let vault = PasswordVault::open(dir.path());
        assert_eq!(vault.store_name(), "bitwarden");
        assert!(vault.is_locked().await);
        assert!(vault.for_origin("team-1", "https://example.com").await.unwrap().is_none());
        assert!(matches!(vault.list("team-1").await, Err(StoreError::Locked)));
        assert!(matches!(vault.save("team-1", "https://example.com", "u", "p").await, Err(StoreError::Locked)));
        assert!(matches!(vault.move_local_to_bitwarden().await, Err(StoreError::Locked)));
        assert_eq!(vault.local_count().await, 1, "the local copy stays until moved");
    }
}
