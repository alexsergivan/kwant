//! kwant Life's per-space switch and settings (spec autonomy/kwant-life/spec.md §9): the
//! `life_spaces` row (made by [`super::life`]), the in-memory [`Database::any_life_on`] flag, and
//! forgetting a space's Life data.
//!
//! Off is the default: a space without a row reads as [`LifeSettings::default`].

use super::spaces::SpaceId;
use super::{Database, DbError};
use chrono::{DateTime, Utc};
use crate::life::moments::MomentKind;
use serde::Serialize;
use sqlx::FromRow;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Whether any space has Life on, so the life loop (S10) returns at once on a box without it.
/// Shared by every clone of the [`Database`], like `dev_mode::DevOn`.
#[derive(Debug, Default)]
pub struct LifeOn {
    pub(super) on: AtomicBool,
    /// Held by every writer of the switch (and by onboarding's hello → on, `super::life_onboarding`).
    pub(super) writes: tokio::sync::Mutex<()>,
    /// The spaces whose first read is running (onboarding spec §6: one at a time per space).
    first_reads: std::sync::Mutex<std::collections::HashSet<String>>,
    /// Goes up with every Forget ([`Database::life_forgets`]).
    forgets: AtomicU64,
}

/// Holds a space's first read: the space is free again when the last clone is dropped (the
/// route's own run and every sync it left running detached).
#[derive(Debug)]
pub struct FirstReadHeld {
    life_on: std::sync::Arc<LifeOn>,
    space: String,
}

impl Drop for FirstReadHeld {
    fn drop(&mut self) {
        if let Ok(mut running) = self.life_on.first_reads.lock() {
            running.remove(&self.space);
        }
    }
}

/// One space's Life switch and settings, as `GET /api/spaces/:id/life` returns them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, FromRow)]
pub struct LifeSettings {
    #[sqlx(rename = "on_")]
    pub on: bool,
    /// Non-critical pushes per local day, 0 to 10 (§6.1).
    pub quiet_max: i64,
    /// Quiet hours, "HH:MM" in the person's zone.
    pub quiet_from: String,
    pub quiet_to: String,
    /// Public map and weather lookups (§7).
    pub geo_on: bool,
    /// The bot that owns `bot.task` steps; `None` is the space's lead.
    pub prep_bot: Option<String>,
    /// `None` while the space has never saved its Life settings.
    pub updated_at: Option<DateTime<Utc>>,
    /// The person's birthday as "MM-DD" (no year is kept), for `birthday_mine` (§2, §13.3).
    pub my_birthday: Option<String>,
    /// What kwant prepares: every [`MomentKind`] by name, false once it is "never" (a
    /// `life_kind_prefs.never` row, which a card's "Never prepare …" sets too).
    #[sqlx(skip)]
    pub kinds: BTreeMap<String, bool>,
}

impl Default for LifeSettings {
    fn default() -> Self {
        Self {
            on: false,
            quiet_max: DEFAULT_QUIET_MAX,
            quiet_from: "22:00".into(),
            quiet_to: "07:00".into(),
            geo_on: true,
            prep_bot: None,
            updated_at: None,
            my_birthday: None,
            kinds: all_kinds_on(),
        }
    }
}

fn all_kinds_on() -> BTreeMap<String, bool> {
    MomentKind::ALL.iter().map(|k| (k.as_str().to_string(), true)).collect()
}

pub const DEFAULT_QUIET_MAX: i64 = 3;
pub const QUIET_MAX_LIMIT: i64 = 10;

/// What "Forget my Life data" removed, per table. `secrets` is filled in by the caller, which
/// owns the vault.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Forgot {
    pub sources: u64,
    pub signals: u64,
    pub moments: u64,
    pub facts: u64,
    pub steps: u64,
    pub receipts: u64,
    pub kind_prefs: u64,
    pub nudges: u64,
    /// The People list (G1d).
    pub people: u64,
    pub secrets: u64,
}

const SETTINGS_COLS: &str = "on_, quiet_max, quiet_from, quiet_to, geo_on, prep_bot, updated_at, my_birthday";

impl Database {
    /// `life_spaces.my_birthday` (S2), added to S1's table; add-only, older binaries ignore it.
    pub(super) async fn migrate_life_switch(&self) -> Result<(), DbError> {
        let has: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pragma_table_info('life_spaces') WHERE name = 'my_birthday')")
            .fetch_one(&self.pool)
            .await?;
        if !has {
            sqlx::query("ALTER TABLE life_spaces ADD COLUMN my_birthday TEXT").execute(&self.pool).await?;
        }
        Ok(())
    }

    /// False only when no space has Life on.
    pub fn any_life_on(&self) -> bool {
        self.life_on.on.load(Ordering::SeqCst)
    }

    /// Changes with every "Forget my Life data" since this server started. A map or weather lookup
    /// reads it before it starts, and its answer is saved only while it is still the same
    /// ([`Database::life_geo_cache_put`]).
    pub fn life_forgets(&self) -> u64 {
        self.life_on.forgets.load(Ordering::SeqCst)
    }

    pub(super) async fn refresh_life_on(&self) {
        let on = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM life_spaces WHERE on_ = 1)").fetch_one(&self.pool).await;
        // An unreadable table reads as on, so the loop looks rather than skips (as Dev mode)
        self.life_on.on.store(on.unwrap_or(true), Ordering::SeqCst);
    }

    /// The space's Life settings, or the defaults (off) when it never saved any.
    pub async fn life_settings(&self, space: &SpaceId) -> Result<LifeSettings, DbError> {
        let row = sqlx::query_as::<_, LifeSettings>(&format!("SELECT {SETTINGS_COLS} FROM life_spaces WHERE space_id = ?"))
            .bind(space.as_str())
            .fetch_optional(&self.pool)
            .await?;
        let mut s = row.unwrap_or_default();
        s.kinds = all_kinds_on();
        let never: Vec<String> = sqlx::query_scalar("SELECT kind FROM life_kind_prefs WHERE space_id = ? AND never = 1")
            .bind(space.as_str())
            .fetch_all(&self.pool)
            .await?;
        for kind in never {
            if let Some(on) = s.kinds.get_mut(&kind) {
                *on = false;
            }
        }
        Ok(s)
    }

    /// Saves the person's checked settings (the route checks them) and returns the saved row.
    /// `kinds` are only the kinds the person changed: each one writes its `never` flag, so a
    /// space keeps no `life_kind_prefs` row for a kind nobody touched.
    pub async fn set_life_settings(&self, space: &SpaceId, s: &LifeSettings, kinds: &[(MomentKind, bool)]) -> Result<LifeSettings, DbError> {
        let _writes = self.life_on.writes.lock().await;
        if s.on {
            // Before the row, so the loop never misses a space that was just turned on
            self.life_on.on.store(true, Ordering::SeqCst);
        }
        let done = self.write_life_settings(space, s, kinds).await;
        self.refresh_life_on().await;
        done?;
        self.life_settings(space).await
    }

    async fn write_life_settings(&self, space: &SpaceId, s: &LifeSettings, kinds: &[(MomentKind, bool)]) -> Result<(), DbError> {
        let mut tx = self.pool.begin().await?;
        self.write_life_settings_in(&mut tx, space, s, kinds).await?;
        tx.commit().await?;
        Ok(())
    }

    /// [`Self::set_life_settings`]'s writes inside the caller's transaction (onboarding turns Life
    /// on together with its own row). The caller holds `life_on.writes` and refreshes the flag.
    pub(super) async fn write_life_settings_in(
        &self,
        tx: &mut sqlx::Transaction<'static, sqlx::Sqlite>,
        space: &SpaceId,
        s: &LifeSettings,
        kinds: &[(MomentKind, bool)],
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO life_spaces (id, space_id, on_, quiet_max, quiet_from, quiet_to, geo_on, prep_bot, updated_at, my_birthday) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT(space_id) DO UPDATE SET on_ = excluded.on_, quiet_max = excluded.quiet_max, \
               quiet_from = excluded.quiet_from, quiet_to = excluded.quiet_to, geo_on = excluded.geo_on, \
               prep_bot = excluded.prep_bot, updated_at = excluded.updated_at, my_birthday = excluded.my_birthday",
        )
        .bind(format!("lfs_{}", uuid::Uuid::new_v4().simple()))
        .bind(space.as_str())
        .bind(s.on)
        .bind(s.quiet_max)
        .bind(&s.quiet_from)
        .bind(&s.quiet_to)
        .bind(s.geo_on)
        .bind(&s.prep_bot)
        .bind(Utc::now())
        .bind(&s.my_birthday)
        .execute(&mut **tx)
        .await?;
        for (kind, on) in kinds {
            sqlx::query(
                "INSERT INTO life_kind_prefs (id, space_id, kind, never) VALUES (?, ?, ?, ?) \
                 ON CONFLICT(space_id, kind) DO UPDATE SET never = excluded.never",
            )
            .bind(format!("lpref_{}", uuid::Uuid::new_v4().simple()))
            .bind(space.as_str())
            .bind(kind.as_str())
            .bind(!on)
            .execute(&mut **tx)
            .await?;
        }
        Ok(())
    }

    /// Starts `space`'s first read, or `None` while one is running there. Held until the returned
    /// value is dropped; [`Database`] clones share it.
    pub fn life_first_read_begin(&self, space: &SpaceId) -> Option<std::sync::Arc<FirstReadHeld>> {
        let mut running = self.life_on.first_reads.lock().ok()?;
        if !running.insert(space.as_str().to_string()) {
            return None;
        }
        Some(std::sync::Arc::new(FirstReadHeld { life_on: self.life_on.clone(), space: space.as_str().to_string() }))
    }

    /// The ids of the space's Life sources: their secrets are in the vault under these names.
    pub async fn life_source_ids(&self, space: &SpaceId) -> Result<Vec<String>, DbError> {
        Ok(sqlx::query_scalar("SELECT id FROM life_sources WHERE space_id = ? ORDER BY id").bind(space.as_str()).fetch_all(&self.pool).await?)
    }

    /// "Forget my Life data" (§9): every `life_*` row of the space in one transaction, the
    /// switch's row too, so Life is off afterwards. `life_geo_cache` goes as a whole: it holds the
    /// addresses that were looked up and doesn't know whose they are, and another space's cards
    /// just ask again. Other spaces' rows are left alone. The caller removes the sources' vault
    /// secrets first.
    pub async fn life_forget(&self, space: &SpaceId) -> Result<Forgot, DbError> {
        let _writes = self.life_on.writes.lock().await;
        let mut tx = self.begin_write().await?;
        // A send the person approved is held or going out: they Undo it first (§1.2, §5.7)
        if super::life_sends::in_flight_in(&mut tx, space.as_str(), None).await? {
            return Err(DbError::Conflict(super::life_sends::SENDING.into()));
        }
        let mut forgot = Forgot::default();
        // About you (onboarding G1b): `location` back to blank only if it still holds what Life
        // wrote (read before `life_spaces` goes), then every ledger row of its mirror
        super::life_about::clear_location_in(&mut tx, space).await?;
        super::life_about::purge_in(&mut tx, space.as_str(), None).await?;
        // Children before parents, as `life_prune` does; the switch's own row last
        for (table, count) in [
            // G1m's sends, drafts and ends alike (§3.4): no payload survives
            ("life_sends", None),
            // S5's read log has no count of its own in the answer; it goes with the rest
            ("life_reads", None),
            // S4's already-read mail markers, likewise
            ("life_mail_seen", None),
            // G1e's monthly Composio call budget (§5.8)
            ("life_composio_calls", None),
            // G1i's bots grants (§7): the row only; the bots' Composio accounts are the bots'
            ("life_composio_grants", None),
            // G1f's Gmail reply addresses (§5.7.4)
            ("life_mail_threads", None),
            ("life_nudges", Some(&mut forgot.nudges)),
            ("life_watch", None),
            ("life_reminders", None),
            ("life_step_retries", None),
            ("life_receipts", Some(&mut forgot.receipts)),
            ("life_steps", Some(&mut forgot.steps)),
            ("life_facts", Some(&mut forgot.facts)),
            ("life_signals", Some(&mut forgot.signals)),
            ("life_moments", Some(&mut forgot.moments)),
            // G1d's People list, whose imported rows name a source
            ("life_people", Some(&mut forgot.people)),
            ("life_sources", Some(&mut forgot.sources)),
            ("life_kind_prefs", Some(&mut forgot.kind_prefs)),
            ("life_about", None),
            // Onboarding G1a: "Get to know you" starts over at hello. Each later slice adds its own
            // table here when it lands (onboarding spec §1.2)
            ("life_onboarding", None),
            ("life_spaces", None),
        ] {
            let n = sqlx::query(&format!("DELETE FROM {table} WHERE space_id = ?")).bind(space.as_str()).execute(&mut *tx).await?.rows_affected();
            if let Some(count) = count {
                *count = n;
            }
        }
        sqlx::query("DELETE FROM life_geo_cache").execute(&mut *tx).await?;
        // Before the commit, while nobody else can write: an answer still on its way isn't saved
        // once the table is empty. After it too, for a lookup that started in between. A commit
        // that fails costs those answers their place in the cache, nothing else
        self.life_on.forgets.fetch_add(1, Ordering::SeqCst);
        tx.commit().await?;
        self.life_on.forgets.fetch_add(1, Ordering::SeqCst);
        self.refresh_life_on().await;
        Ok(forgot)
    }
}
