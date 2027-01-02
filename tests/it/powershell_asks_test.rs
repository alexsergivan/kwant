//! A command in claude's PowerShell shows the card in every approvals mode, and its answer covers that one call.

use crate::common::setup;
use crate::tool_settings_ask_test::{asked, folder, late_always};
use kwnt::broker::ApprovalDecision;
use serde_json::{json, Value};

const TOOL: &str = "PowerShell";

fn command(text: &str) -> Value {
    json!({"command": text, "description": "Work"})
}

#[tokio::test]
async fn a_powershell_command_asks_in_every_mode() {
    let env = setup().await;
    let folder = folder(&env);
    for mode in ["ask", "smart", "off"] {
        env.state.db.set_kwant_approvals(&env.a, mode).await.unwrap();
        for text in ["Get-ChildItem", "ls", "Set-Content a.txt x"] {
            for (answer, runs) in [(ApprovalDecision::AllowOnce, true), (ApprovalDecision::Deny, false)] {
                let (ran, card) = asked(&env, &folder, TOOL, command(text), answer).await;
                let card = card.unwrap_or_else(|| panic!("{mode}: no card for {text}"));
                assert!(card["powershell_reason"].as_str().is_some_and(|why| !why.is_empty()), "{mode}: {card}");
                assert!(card.get("grant").is_none(), "{mode}: no Always allow to offer: {card}");
                assert_eq!(ran, runs, "{mode}: {text}");
            }
            env.state.broker.declined.clear(&env.a, &env.a);
        }
    }
}

#[tokio::test]
async fn an_always_allow_doesnt_cover_a_powershell_command() {
    let env = setup().await;
    let folder = folder(&env);
    env.state.db.set_kwant_approvals(&env.a, "ask").await.unwrap();
    // Given on another card, then on this one: the next call asks again, the same one too
    env.state.broker.allow_for_session(&env.a, &env.a, TOOL).await;
    for _ in 0..2 {
        let (ran, card) = asked(&env, &folder, TOOL, command("Get-ChildItem"), ApprovalDecision::AlwaysAllowSession).await;
        assert!(ran && card.is_some());
    }
}

#[tokio::test]
async fn a_late_always_allow_covers_that_one_powershell_command() {
    late_always(TOOL, "Get-ChildItem").await;
}

#[tokio::test]
async fn a_powershell_command_the_person_said_no_to_doesnt_ask_again() {
    let env = setup().await;
    let folder = folder(&env);
    env.state.db.set_kwant_approvals(&env.a, "off").await.unwrap();
    let mut said = Vec::new();
    for text in ["Remove-Item a.txt", "Remove-Item a.txt", "Remove-Item b.txt"] {
        let (ran, card) = asked(&env, &folder, TOOL, command(text), ApprovalDecision::Deny).await;
        assert!(!ran, "{text}");
        said.push(card.is_some());
    }
    assert_eq!(said, [true, false, true], "the same one is refused without a card, another one asks");
}

/// What it prints can be anything, a page from the web too, as with Bash.
#[test]
fn what_powershell_prints_counts_as_text_from_outside() {
    use kwnt::server::missions::truth_ledger::reads_outside;
    assert!(reads_outside(TOOL) && reads_outside("Bash"));
}
