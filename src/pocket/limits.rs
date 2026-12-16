//! Rate limits for guests (and a made pocket's host), held in memory only: no IP address is ever
//! written anywhere (not the database, not a log line). Token buckets: a burst up to `capacity`,
//! refilled at `per_sec`.

use std::collections::HashMap;
use std::hash::Hash;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::Instant;

/// Actions one guest may send: 10 a second.
pub const ACTIONS_PER_SEC: f64 = 10.0;
/// pa12 L6 (security review G7): actions one made pocket takes from its guests together: a burst
/// of 120, then 60 a second. 60 guests at 10 a second would otherwise be 600 writes a second into
/// one state. The host has its own lane ([`HOST_ACTIONS_BURST`]), so a busy room never takes the
/// host's Lock, Reveal or Next away. Only the made kit uses these buckets in v1.
pub const POCKET_ACTIONS_BURST: f64 = 120.0;
pub const POCKET_ACTIONS_PER_SEC: f64 = 60.0;
/// made-host-lane (pa12 R2 DS1, security review T12): actions a made pocket's host may send, in
/// a lane of its own beside the guests' bucket: a burst of 20, then 10 a second. The host's
/// page, the host link and the person's card all share it (they are one host).
pub const HOST_ACTIONS_BURST: f64 = 20.0;
pub const HOST_ACTIONS_PER_SEC: f64 = 10.0;
/// made-guest-share (pa12 R2 DS2, security review T12): while a made pocket's bucket holds fewer
/// than this many tokens (a quarter of its burst), a guest whose own recent rate is above its fair
/// share ([`POCKET_ACTIONS_PER_SEC`] over the guests active in the last [`SHARE_ACTIVE_SECS`]) is
/// refused, so the rest of the bucket stays for the light guests. Shared by guest key, not by
/// address: a class or a family on one Wi-Fi are many guests, and no address is kept.
pub const SHARE_LOW: f64 = POCKET_ACTIONS_BURST / 4.0;
/// A guest counts as active in a pocket for this long after its last action there.
pub const SHARE_ACTIVE_SECS: f64 = 5.0;
/// A guest's recent rate is its accepted actions, fading with this time constant (a moving
/// average over about the last 2 seconds).
pub const SHARE_FADE_SECS: f64 = 2.0;
/// The 429 `slow_down` sentence when the pocket bucket, or the host's lane, is out: the room is
/// busy, not this guest (the per-guest limit keeps "Slow down a little.").
pub const POCKET_BUSY: &str = "Lots of taps at once. Try again in a moment.";
/// Join, rejoin and reset-code tries from one address: a burst of 30, then 2 a second. A pub's
/// Wi-Fi puts everyone behind one address, so this is loose; PIN guessing is stopped per name.
pub const SIGNIN_BURST: f64 = 30.0;
pub const SIGNIN_PER_SEC: f64 = 2.0;
/// Wall photos one guest may send (pa14): a burst of 10, then one every 3 seconds.
pub const PHOTO_BURST: f64 = 10.0;
pub const PHOTOS_PER_SEC: f64 = 1.0 / 3.0;
/// Queue tickets (pa11b): 3 takes an hour per guest key, and 30 an hour per address, since a
/// shop's Wi-Fi puts every customer behind one (a cleared cookie is a new key, so the address
/// bounds that). Only a take that gave a ticket counts.
pub const TAKES_PER_KEY_HOUR: f64 = 3.0;
pub const TAKES_PER_IP_HOUR: f64 = 30.0;
/// santa-public round 3: new guests one address may add to a desk whose guests are strangers
/// (a make desk) in an hour. Only organizers join that desk (their friends join each Santa), so
/// an office's Wi-Fi stays well under it, and one script can't fill the desk's seats.
pub const STRANGER_JOINS_PER_IP_HOUR: f64 = 3.0;
/// The 429 sentence when it's reached.
pub const STRANGER_JOINS_FULL: &str = "Lots of people have joined from this network in the last hour. Please try again later.";
/// The share key of a made pocket's big screen, beside its guests' player ids (which are never
/// empty).
pub const BIG_SCREEN_KEY: &str = "";
/// Past this many tracked keys, full buckets are dropped.
const PRUNE_AT: usize = 10_000;
/// Past this many guests tracked in one pocket's share, the ones gone quiet are dropped.
const SHARE_PRUNE_AT: usize = 256;

#[derive(Default)]
pub struct Limits {
    actions: Buckets<(String, String)>,
    pockets: Mutex<HashMap<String, PocketShare>>,
    hosts: Buckets<String>,
    signins: Buckets<IpAddr>,
    photos: Buckets<(String, String)>,
    takes: Buckets<(String, String)>,
    take_ips: Buckets<(String, IpAddr)>,
    stranger_joins: Buckets<(String, IpAddr)>,
}

impl Limits {
    /// One action by `player` of `code`; `false` past 10 a second.
    pub fn action(&self, code: &str, player: &str) -> bool {
        self.action_at(code, player, Instant::now())
    }

    /// [`Self::action`] at a given instant (tests drive the clock).
    pub fn action_at(&self, code: &str, player: &str, now: Instant) -> bool {
        self.actions.take((code.to_string(), player.to_string()), ACTIONS_PER_SEC, ACTIONS_PER_SEC, now)
    }

    /// One action into made pocket `code`'s bucket that no guest key is behind; `false` past the
    /// burst of 120 until the bucket refills at 60 a second. The server sends every guest and
    /// big-screen action through [`Self::guest_pocket_action`] instead, which also keeps the fair
    /// share; this one is for tests that fill or empty the bucket. The host never takes from it
    /// ([`Self::host_action`]).
    pub fn pocket_action(&self, code: &str) -> bool {
        self.pocket_action_at(code, Instant::now())
    }

    /// [`Self::pocket_action`] at a given instant (tests drive the clock).
    pub fn pocket_action_at(&self, code: &str, now: Instant) -> bool {
        self.pocket_take(code, None, now)
    }

    /// One action by guest `key` (a player id, or [`BIG_SCREEN_KEY`]) into made pocket `code`'s
    /// bucket. Checked after the per-guest [`Self::action`]. `false` when the bucket is out, and
    /// also, while it is low ([`SHARE_LOW`]), when this guest's recent rate is above its fair
    /// share (made-guest-share), so a few busy guests can't lock the others out.
    pub fn guest_pocket_action(&self, code: &str, key: &str) -> bool {
        self.guest_pocket_action_at(code, key, Instant::now())
    }

    /// [`Self::guest_pocket_action`] at a given instant (tests drive the clock).
    pub fn guest_pocket_action_at(&self, code: &str, key: &str, now: Instant) -> bool {
        self.pocket_take(code, Some(key), now)
    }

    fn pocket_take(&self, code: &str, key: Option<&str>, now: Instant) -> bool {
        let mut map = self.pockets.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > PRUNE_AT {
            // A pocket whose bucket is full again has no share to keep
            map.retain(|_, p| p.bucket.tokens + now.duration_since(p.bucket.at).as_secs_f64() * POCKET_ACTIONS_PER_SEC < POCKET_ACTIONS_BURST);
        }
        let p = map.entry(code.to_string()).or_insert_with(|| PocketShare { bucket: Bucket { tokens: POCKET_ACTIONS_BURST, at: now }, guests: HashMap::new() });
        p.bucket.tokens = (p.bucket.tokens + now.duration_since(p.bucket.at).as_secs_f64() * POCKET_ACTIONS_PER_SEC).min(POCKET_ACTIONS_BURST);
        p.bucket.at = now;
        let low = p.bucket.tokens < SHARE_LOW;
        let mut recent = None;
        if let Some(key) = key {
            if low || p.guests.len() > SHARE_PRUNE_AT {
                // Only guests active in the last few seconds count toward the fair share
                p.guests.retain(|k, r| k == key || now.duration_since(r.at).as_secs_f64() < SHARE_ACTIVE_SECS);
            }
            let active = p.guests.len() + usize::from(!p.guests.contains_key(key));
            let r = p.guests.entry(key.to_string()).or_insert(Recent { score: 0.0, at: now });
            r.score *= (-now.duration_since(r.at).as_secs_f64() / SHARE_FADE_SECS).exp();
            r.at = now;
            if low && r.score / SHARE_FADE_SECS > POCKET_ACTIONS_PER_SEC / active as f64 {
                return false;
            }
            recent = Some(r);
        }
        if p.bucket.tokens >= 1.0 {
            p.bucket.tokens -= 1.0;
            if let Some(r) = recent {
                r.score += 1.0;
            }
            true
        } else {
            false
        }
    }

    /// One host action into made pocket `code`, in the host's own lane; `false` past the burst
    /// of 20 until it refills at 10 a second. Guests never take from it.
    pub fn host_action(&self, code: &str) -> bool {
        self.host_action_at(code, Instant::now())
    }

    /// [`Self::host_action`] at a given instant (tests drive the clock).
    pub fn host_action_at(&self, code: &str, now: Instant) -> bool {
        self.hosts.take(code.to_string(), HOST_ACTIONS_BURST, HOST_ACTIONS_PER_SEC, now)
    }

    /// One Wall photo by `player` of `code`; `false` past the burst until the bucket refills.
    pub fn photo(&self, code: &str, player: &str) -> bool {
        self.photos.take((code.to_string(), player.to_string()), PHOTO_BURST, PHOTOS_PER_SEC, Instant::now())
    }

    /// `Ok` when `player` of queue `code`, from `ip`, may take a ticket now, else which limit
    /// stops it (the key's first). Spends nothing: [`Self::took`] counts a take that gave a ticket.
    pub fn may_take(&self, code: &str, player: &str, ip: IpAddr) -> Result<(), TakeLimit> {
        let now = Instant::now();
        if !self.takes.has((code.to_string(), player.to_string()), TAKES_PER_KEY_HOUR, TAKES_PER_KEY_HOUR / 3600.0, now) {
            return Err(TakeLimit::Phone);
        }
        if !self.take_ips.has((code.to_string(), ip), TAKES_PER_IP_HOUR, TAKES_PER_IP_HOUR / 3600.0, now) {
            return Err(TakeLimit::Network);
        }
        Ok(())
    }

    /// Counts one ticket taken by `player` of `code` from `ip`.
    pub fn took(&self, code: &str, player: &str, ip: IpAddr) {
        let now = Instant::now();
        self.takes.take((code.to_string(), player.to_string()), TAKES_PER_KEY_HOUR, TAKES_PER_KEY_HOUR / 3600.0, now);
        self.take_ips.take((code.to_string(), ip), TAKES_PER_IP_HOUR, TAKES_PER_IP_HOUR / 3600.0, now);
    }

    /// One new guest of strangers' desk `code` from `ip`; `false` past 3 an hour. Spent before
    /// the join (so parallel joins can't all pass), and given back with
    /// [`Self::stranger_join_failed`] when no guest was added.
    pub fn stranger_join(&self, code: &str, ip: IpAddr) -> bool {
        self.stranger_join_at(code, ip, Instant::now())
    }

    /// [`Self::stranger_join`] at a given instant (tests drive the clock).
    pub fn stranger_join_at(&self, code: &str, ip: IpAddr, now: Instant) -> bool {
        self.stranger_joins.take((code.to_string(), ip), STRANGER_JOINS_PER_IP_HOUR, STRANGER_JOINS_PER_IP_HOUR / 3600.0, now)
    }

    /// A join [`Self::stranger_join`] let through added nobody: its place comes back.
    pub fn stranger_join_failed(&self, code: &str, ip: IpAddr) {
        self.stranger_joins.give_back((code.to_string(), ip), STRANGER_JOINS_PER_IP_HOUR);
    }

    /// One join, rejoin or reset-code try from `ip`.
    pub fn signin(&self, ip: IpAddr) -> bool {
        self.signins.take(ip, SIGNIN_BURST, SIGNIN_PER_SEC, Instant::now())
    }
}

/// Which queue take limit was hit: 3 an hour per guest key, or 30 an hour per address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakeLimit {
    Phone,
    Network,
}

impl TakeLimit {
    /// The `limit` field of the 429 body.
    pub fn as_str(self) -> &'static str {
        match self {
            TakeLimit::Phone => "phone",
            TakeLimit::Network => "network",
        }
    }

    /// The guest-facing line (Mira's copy check).
    pub fn message(self) -> &'static str {
        match self {
            TakeLimit::Phone => "This phone has taken 3 tickets in the last hour. Wait a bit, or ask at the counter.",
            TakeLimit::Network => "Lots of tickets have come from this network in the last hour. Wait a bit, or ask at the counter.",
        }
    }
}

struct Bucket {
    tokens: f64,
    at: Instant,
}

/// One made pocket's guest bucket, and each active guest's recent rate in it (made-guest-share).
struct PocketShare {
    bucket: Bucket,
    guests: HashMap<String, Recent>,
}

/// A guest's accepted actions, fading by [`SHARE_FADE_SECS`] since `at` (its last try): its
/// recent rate is `score / SHARE_FADE_SECS`.
struct Recent {
    score: f64,
    at: Instant,
}

struct Buckets<K> {
    map: Mutex<HashMap<K, Bucket>>,
}

impl<K> Default for Buckets<K> {
    fn default() -> Self {
        Self { map: Mutex::new(HashMap::new()) }
    }
}

impl<K: Eq + Hash> Buckets<K> {
    /// `true` when `key` has a token now, without spending it.
    fn has(&self, key: K, capacity: f64, per_sec: f64, now: Instant) -> bool {
        let map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        map.get(&key).is_none_or(|b| (b.tokens + now.duration_since(b.at).as_secs_f64() * per_sec).min(capacity) >= 1.0)
    }

    /// One token back to `key` (never past `capacity`).
    fn give_back(&self, key: K, capacity: f64) {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(b) = map.get_mut(&key) {
            b.tokens = (b.tokens + 1.0).min(capacity);
        }
    }

    fn take(&self, key: K, capacity: f64, per_sec: f64, now: Instant) -> bool {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > PRUNE_AT {
            map.retain(|_, b| b.tokens + now.duration_since(b.at).as_secs_f64() * per_sec < capacity);
        }
        let b = map.entry(key).or_insert(Bucket { tokens: capacity, at: now });
        b.tokens = (b.tokens + now.duration_since(b.at).as_secs_f64() * per_sec).min(capacity);
        b.at = now;
        if b.tokens >= 1.0 {
            b.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_strangers_desk_takes_3_new_guests_an_hour_from_one_address() {
        let l = Limits::default();
        let t = Instant::now();
        let a: IpAddr = "203.0.113.7".parse().unwrap();
        let b: IpAddr = "203.0.113.8".parse().unwrap();
        for _ in 0..3 {
            assert!(l.stranger_join_at("D", a, t));
        }
        assert!(!l.stranger_join_at("D", a, t), "the 4th in the hour is refused");
        assert!(l.stranger_join_at("D", b, t), "another address has its own 3");
        assert!(l.stranger_join_at("E", a, t), "another desk too");
        assert!(!l.stranger_join_at("D", a, t + Duration::from_secs(1100)), "not yet 20 minutes on");
        assert!(l.stranger_join_at("D", a, t + Duration::from_secs(1201)), "one more 20 minutes on");
        // A join that added nobody gives its place back
        let c: IpAddr = "203.0.113.9".parse().unwrap();
        for _ in 0..3 {
            assert!(l.stranger_join_at("D", c, t));
        }
        l.stranger_join_failed("D", c);
        assert!(l.stranger_join_at("D", c, t));
        assert!(!l.stranger_join_at("D", c, t));
    }

    #[test]
    fn buckets_refill() {
        let b: Buckets<u8> = Buckets::default();
        let t = Instant::now();
        assert!((0..10).all(|_| b.take(1, 10.0, 10.0, t)));
        assert!(!b.take(1, 10.0, 10.0, t), "the 11th in the same instant waits");
        assert!(b.take(2, 10.0, 10.0, t), "per key");
        assert!(b.take(1, 10.0, 10.0, t + Duration::from_millis(100)), "one back after 100 ms");
        assert!(!b.take(1, 10.0, 10.0, t + Duration::from_millis(100)));
    }

    #[test]
    fn has_spends_nothing() {
        let b: Buckets<u8> = Buckets::default();
        let t = Instant::now();
        assert!(b.has(1, 3.0, 3.0 / 3600.0, t), "a new key has the full burst");
        assert!((0..3).all(|_| b.has(1, 3.0, 3.0 / 3600.0, t) && b.take(1, 3.0, 3.0 / 3600.0, t)));
        assert!(!b.has(1, 3.0, 3.0 / 3600.0, t), "a 4th take in the hour waits");
        assert!(b.has(1, 3.0, 3.0 / 3600.0, t + Duration::from_secs(1200)), "one back after 20 minutes");
    }

    #[test]
    fn queue_takes_per_key_and_per_address() {
        let l = Limits::default();
        let ip = IpAddr::from([10, 0, 0, 1]);
        for _ in 0..3 {
            assert_eq!(l.may_take("Q", "a", ip), Ok(()));
            l.took("Q", "a", ip);
        }
        assert_eq!(l.may_take("Q", "a", ip), Err(TakeLimit::Phone), "3 takes an hour per key");
        assert_eq!(l.may_take("Q", "b", ip), Ok(()), "another key on the same Wi-Fi");
        assert_eq!(l.may_take("R", "a", ip), Ok(()), "per pocket");
        for i in 0..27 {
            l.took("Q", &format!("k{i}"), ip);
        }
        assert_eq!(l.may_take("Q", "fresh", ip), Err(TakeLimit::Network), "30 an hour per address");
        assert_eq!(l.may_take("Q", "fresh", IpAddr::from([10, 0, 0, 2])), Ok(()));
        assert_eq!((TakeLimit::Phone.as_str(), TakeLimit::Network.as_str()), ("phone", "network"));
        assert!(TakeLimit::Network.message().starts_with("Lots of tickets have come from this network"));
    }
}
