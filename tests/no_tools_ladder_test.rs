//! no-tools-unblocks (Oleks, Dec 14: "If tools are off they should make them on to unblock!"):
//! a turn that must run with no tools climbs the shared ladder in `turn_once` instead of
//! stopping on "its engine can't run with tools off". Here the only engine is this computer's
//! claude, and it still lists a tool in a no-tools turn (`TOOLSON`): there is no other engine
//! (no L3), so the turn runs on claude with its tools held down (L4), and the next one goes
//! straight there without launching it the refusing way again.

mod common;

use common::*;
use kwnt::server::parked;

fn held(call: &str) -> bool {
    call.contains("--permission-mode\ndontAsk")
}

#[tokio::test]
async fn a_no_tools_turn_whose_engine_cant_turn_tools_off_still_runs() {
    let env = setup().await;
    let state = &env.state;

    let reply = parked::no_tools_turn_for_tests(state, &env.a, "card TOOLSON REPLYTAG:ntu1").await.expect("it ran with its tools held off");
    assert!(reply.contains("answer ntu1"), "{reply}");
    assert!(!reply.contains("run with no tools") && !reply.contains("⚠️"), "{reply}");
    let calls = invocations_with("REPLYTAG:ntu1");
    assert_eq!(calls.len(), 2, "its own engine once, then held: {calls:?}");
    assert_eq!(calls.iter().filter(|c| held(c)).count(), 1, "{calls:?}");
    let h = calls.iter().find(|c| held(c)).unwrap();
    let args: Vec<&str> = h.lines().collect();
    assert!(args.contains(&"--strict-mcp-config") && args.contains(&"--tools"), "{h}");
    for absent in ["--mcp-config", "--add-dir", "--permission-prompt-tool"] {
        assert!(!args.contains(&absent), "{absent} in {h}");
    }

    // Known to refuse now: the next no-tools turn never launches it the refusing way
    let reply = parked::no_tools_turn_for_tests(state, &env.a, "card TOOLSON REPLYTAG:ntu2").await.unwrap();
    assert!(reply.contains("answer ntu2"), "{reply}");
    let calls = invocations_with("REPLYTAG:ntu2");
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(held(&calls[0]), "{calls:?}");
}
