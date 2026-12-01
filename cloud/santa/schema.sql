-- kwant Secret Santa (kwant.si/santa): the D1 schema. Apply once with
--   wrangler d1 execute kwant-santa --remote --file cloud/santa/schema.sql
-- Times are ISO 8601 UTC strings from Date.toISOString() (they sort as text). Nothing here holds a raw IP address, an
-- email or a phone number: a PIN, a seat key, the organizer key and a reset code are stored only as hashes.

CREATE TABLE IF NOT EXISTS groups (
  code          TEXT PRIMARY KEY,          -- 10 random characters [a-z0-9]: kwant.si/p/<code>
  title         TEXT NOT NULL,
  host_name     TEXT NOT NULL,
  budget        TEXT,
  gift_on       TEXT NOT NULL,             -- YYYY-MM-DD
  reveal        TEXT NOT NULL,             -- scheduled | skipped | never | shown
  reveal_at     TEXT,
  host_key_hash TEXT NOT NULL,             -- SHA-256 hex of the organizer key
  phase         TEXT NOT NULL DEFAULT 'collecting', -- collecting | drawn | revealed
  ring          TEXT,                      -- JSON array of seat ids: ring[k] buys for ring[k+1]
  apart         TEXT NOT NULL DEFAULT '[]',-- JSON array of [name, name] kept-apart pairs
  block         TEXT,                      -- JSON {code, message} or null: why Draw can't run (host view cache)
  block_version INTEGER,                   -- the version `block` was worked out for
  drawn_at      TEXT,
  revealed_at   TEXT,
  version       INTEGER NOT NULL DEFAULT 1,-- bumped on every change anyone can see (state?since=)
  writer        TEXT,                      -- nonce of the last guarded write (compare-and-swap inside a batch)
  created_at    TEXT NOT NULL,
  delete_after  TEXT NOT NULL              -- 7 days after the gift day or reveal, at most 60 days after creation
);
CREATE INDEX IF NOT EXISTS groups_delete_after ON groups (delete_after);

CREATE TABLE IF NOT EXISTS seats (
  id               TEXT PRIMARY KEY,       -- pl_ + 10 characters
  code             TEXT NOT NULL,
  name             TEXT NOT NULL,
  name_key         TEXT NOT NULL,          -- NFKC lower case, unique in a group
  avatar           TEXT NOT NULL DEFAULT '',
  wish             TEXT,
  pin_hash         TEXT,                   -- PBKDF2-SHA256 hex; NULL while a reset code waits
  pin_salt         TEXT NOT NULL,          -- 16 random bytes, hex
  pin_iter         INTEGER NOT NULL,       -- PBKDF2 iterations used for pin_hash and reset_hash
  wrong_tries      INTEGER NOT NULL DEFAULT 0, -- since the last 10-minute wait
  total_wrong      INTEGER NOT NULL DEFAULT 0, -- 10 locks the name until a reset code
  locked_until     TEXT,
  pin_locked       INTEGER NOT NULL DEFAULT 0,
  last_wrong_at    TEXT,
  reset_hash       TEXT,
  reset_expires_at TEXT,
  pin_reset_at     TEXT,
  looked_at        TEXT,                   -- opened their match
  gift_ready       INTEGER NOT NULL DEFAULT 0,
  joined_at        TEXT NOT NULL,
  UNIQUE (code, name_key)
);
CREATE INDEX IF NOT EXISTS seats_code ON seats (code, joined_at);

CREATE TABLE IF NOT EXISTS keys (
  key_hash   TEXT PRIMARY KEY,             -- SHA-256 hex of the kp_<code> cookie value
  code       TEXT NOT NULL,
  seat_id    TEXT NOT NULL,
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS keys_seat ON keys (seat_id);
CREATE INDEX IF NOT EXISTS keys_code ON keys (code);

-- Rate limits per hashed IP: bucket = <kind>:<day or hour>:<SHA-256(daily secret + IP)>.
CREATE TABLE IF NOT EXISTS limits (
  bucket  TEXT PRIMARY KEY,
  count   INTEGER NOT NULL,
  expires TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS limits_expires ON limits (expires);

-- One row per UTC day, counts only.
CREATE TABLE IF NOT EXISTS stats (
  day    TEXT PRIMARY KEY,
  groups INTEGER NOT NULL DEFAULT 0,
  joins  INTEGER NOT NULL DEFAULT 0,
  draws  INTEGER NOT NULL DEFAULT 0
);
