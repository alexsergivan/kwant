use kwnt::sandbox::service::BROWSER_UNREACHABLE_VIEW;

/// Red proof for browser-outage-self-heals: today's live-view text for an unreachable browser
/// still tells a person to act on the machine kwant runs on. The fix (kit-browser-outage-self-heals)
/// replaces this string; this test is never meant to merge.
#[test]
fn the_unreachable_view_text_never_sends_anyone_to_fix_the_host() {
    let lower = BROWSER_UNREACHABLE_VIEW.to_lowercase();
    for blamed in [
        "docker",
        "restart the host",
        "reboot",
        "ssh",
        "try restart browser",
        "needs a look",
        "the computer running kwant",
        "the machine running kwant",
    ] {
        assert!(!lower.contains(blamed), "{BROWSER_UNREACHABLE_VIEW:?} still blames {blamed:?}");
    }
}
