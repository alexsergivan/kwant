//! lighter-approvals contract.md (Dec 5): fields #1707's app reads from the space and from Bot
//! settings › Always allowed, through the person's routes.

mod common;

use common::*;
use serde_json::json;

/// Contract item 5: the space JSON carries `approvals_chosen`, false until the person changes the
/// space's approvals (the app's one-time tip), true after. A bot's own setting doesn't count.
#[tokio::test]
async fn approvals_chosen_is_false_until_the_person_sets_the_spaces_approvals() {
    let env = setup().await;
    let space = "spc_default";
    let uri_space = format!("/api/spaces/{space}");
    let uri_modes = format!("/api/spaces/{space}/approvals");
    let (s, v) = call(&env.app, "GET", &uri_space, None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["approvals_chosen"], false, "{v}");
    assert_eq!(call(&env.app, "GET", &uri_modes, None).await.1["approvals_chosen"], false);
    env.state.db.set_kwant_approvals(&env.a, "ask").await.unwrap();
    assert_eq!(call(&env.app, "GET", &uri_space, None).await.1["approvals_chosen"], false);

    let (s, v) = call(&env.app, "PUT", &uri_modes, Some(json!({"approvals": "ask"}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["approvals_chosen"], true, "{v}");
    let (_, v) = call(&env.app, "GET", &uri_space, None).await;
    assert_eq!(v["approvals_chosen"], true, "{v}");
    let (_, list) = call(&env.app, "GET", "/api/spaces", None).await;
    let listed = list.as_array().or_else(|| list["spaces"].as_array()).expect("spaces").iter().find(|s| s["id"] == space).cloned().expect("listed");
    assert_eq!(listed["approvals_chosen"], true, "{listed}");
}

/// Contract item 6: `DELETE {id}` takes back a bot-wide row by the id the list gives it; an id
/// that names no bot-wide kind is refused.
#[tokio::test]
async fn a_bot_wide_row_is_taken_back_by_its_id() {
    let env = setup().await;
    let uri = format!("/api/kwants/{}/always-allowed", env.a);
    let (s, v) = call(&env.app, "DELETE", &uri, Some(json!({"id": "bot:host:example.com"}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["revoked"], 0, "nothing was there: {v}");
    for id in ["nothing", "bot:email:anna@example.com", "bot:host:"] {
        let (s, v) = call(&env.app, "DELETE", &uri, Some(json!({"id": id}))).await;
        assert_eq!(s.as_u16(), 400, "{id}: {v}");
    }
}
