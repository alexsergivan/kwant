//! Red proof for browser-outage-self-heals (item 1): today, `BrowserService` has no way to close
//! CDP pages/contexts an earlier kwant process left open in a shared browser sidecar - the Dec 7
//! incident (its cgroup pids_limit was exhausted by pages that piled up across restarts). The fix
//! (branch kit-browser-outage-self-heals) adds `BrowserService::close_orphans`. This doesn't even
//! compile without it, which is as red as a proof gets; it is never meant to merge.
use kwnt::sandbox::service::BrowserService;

#[tokio::test]
async fn an_earlier_kwnts_orphan_pages_can_be_closed_when_a_new_one_starts() {
    let tmp = tempfile::tempdir().unwrap();
    let service = BrowserService::new(tmp.path().into(), Some("http://127.0.0.1:9".into()));
    // Today's `BrowserService` has no `close_orphans` method at all: this line fails to compile
    // until the fix adds it.
    let closed = service.close_orphans().await;
    assert_eq!(closed, 0, "nothing was ever opened against this sidecar");
}
