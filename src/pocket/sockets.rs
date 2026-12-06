//! Open live connections (`/api/pocket/:code/ws`) per pocket and per viewer (pa12 should-fix #14,
//! finding DS5). Each socket is a task plus a broadcast receiver, so one guest key in many tabs, or
//! a script, must not be able to hold any number of them. A slot is taken in `ws()` before the
//! upgrade and freed when its [`Slot`] drops: every return of `serve_ws`, an upgrade that never
//! completes, and a panic. Nothing here is written to disk.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Open sockets one pocket holds: every player twice (a phone and a laptop, or a reloaded page
/// whose old socket hasn't closed yet), plus 10 for the host's remotes and big screens.
/// [`super::kits::MAX_CEILING`] is the largest player ceiling any kit allows.
pub const PER_POCKET: usize = 2 * super::kits::MAX_CEILING + 10;
/// Open sockets one guest (or one host key or screen session) holds: a few tabs, never more.
pub const PER_VIEWER: usize = 4;

#[derive(Default)]
struct Counts {
    pockets: HashMap<String, usize>,
    /// Keyed by (pocket code, viewer): `g:<player id>` or `h:<host credential>`.
    viewers: HashMap<(String, String), usize>,
}

/// The counts behind the caps (held by [`super::Hub`]).
#[derive(Default)]
pub struct Sockets {
    open: Mutex<Counts>,
}

/// One open socket's place in the counts; dropping it frees the place.
pub struct Slot {
    sockets: Arc<Sockets>,
    code: String,
    viewer: String,
}

impl Sockets {
    /// A place for one more socket of `viewer` on pocket `code`, or `None` when either cap is full.
    pub fn take(self: &Arc<Self>, code: &str, viewer: &str) -> Option<Slot> {
        self.take_within(code, viewer, PER_POCKET, PER_VIEWER)
    }

    /// [`Self::take`] with the caps given (unit tests use small ones).
    pub fn take_within(self: &Arc<Self>, code: &str, viewer: &str, per_pocket: usize, per_viewer: usize) -> Option<Slot> {
        let mut c = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let vkey = (code.to_string(), viewer.to_string());
        if c.pockets.get(code).copied().unwrap_or(0) >= per_pocket || c.viewers.get(&vkey).copied().unwrap_or(0) >= per_viewer {
            return None;
        }
        *c.pockets.entry(code.to_string()).or_default() += 1;
        *c.viewers.entry(vkey).or_default() += 1;
        Some(Slot { sockets: self.clone(), code: code.to_string(), viewer: viewer.to_string() })
    }

    /// Open sockets now: (on pocket `code`, of `viewer` on it).
    pub fn open(&self, code: &str, viewer: &str) -> (usize, usize) {
        let c = self.open.lock().unwrap_or_else(|e| e.into_inner());
        (c.pockets.get(code).copied().unwrap_or(0), c.viewers.get(&(code.to_string(), viewer.to_string())).copied().unwrap_or(0))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut c = self.sockets.open.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = c.pockets.get_mut(&self.code) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                c.pockets.remove(&self.code);
            }
        }
        let vkey = (std::mem::take(&mut self.code), std::mem::take(&mut self.viewer));
        if let Some(n) = c.viewers.get_mut(&vkey) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                c.viewers.remove(&vkey);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caps_hold_and_a_dropped_slot_frees_its_place() {
        let s = Arc::new(Sockets::default());
        let mut a: Vec<Slot> = (0..4).map(|_| s.take("AB12", "g:mia").expect("four fit")).collect();
        assert!(s.take("AB12", "g:mia").is_none(), "a fifth for the same guest is refused");
        assert_eq!(s.open("AB12", "g:mia"), (4, 4));
        // Other viewers and other pockets have their own count
        let other = s.take("AB12", "g:ola").expect("another guest still fits");
        let host = s.take("AB12", "h:hostkey").expect("the host still fits");
        let elsewhere = s.take("CD34", "g:mia").expect("the same id on another pocket fits");
        drop(a.pop());
        assert_eq!(s.open("AB12", "g:mia"), (5, 3), "dropping one frees one");
        let again = s.take("AB12", "g:mia").expect("the freed place is taken again");
        assert_eq!(s.open("AB12", "g:mia"), (6, 4));
        drop((again, other, host, elsewhere, a));
        assert_eq!(s.open("AB12", "g:mia"), (0, 0));
        assert_eq!(s.open("CD34", "g:mia"), (0, 0));
        let c = s.open.lock().unwrap();
        assert!(c.pockets.is_empty() && c.viewers.is_empty(), "nothing is left behind once all close");
    }

    #[test]
    fn the_pocket_cap_counts_every_viewer() {
        let s = Arc::new(Sockets::default());
        let held: Vec<Slot> = (0..3).map(|i| s.take_within("AB12", &format!("g:{i}"), 3, 4).unwrap()).collect();
        assert!(s.take_within("AB12", "g:new", 3, 4).is_none(), "the pocket is full, whoever asks");
        assert!(s.take_within("CD34", "g:new", 3, 4).is_some(), "another pocket isn't");
        drop(held);
        assert!(s.take_within("AB12", "g:new", 3, 4).is_some());
    }

    /// A guard dropped on an early return (or unwinding from a panic) frees its place.
    #[test]
    fn an_early_return_or_a_panic_frees_the_slot() {
        let s = Arc::new(Sockets::default());
        fn serve(slot: Slot, fail_early: bool) -> Option<()> {
            let _slot = slot;
            if fail_early {
                return None;
            }
            Some(())
        }
        assert!(serve(s.take("AB12", "g:mia").unwrap(), true).is_none());
        assert_eq!(s.open("AB12", "g:mia"), (0, 0));
        let slot = s.take("AB12", "g:mia").unwrap();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _slot = slot;
            panic!("a socket task panics");
        }));
        assert!(r.is_err());
        assert_eq!(s.open("AB12", "g:mia"), (0, 0), "the panic freed it too");
        assert!(s.take("AB12", "g:mia").is_some(), "and the lock wasn't left poisoned for good");
    }
}
