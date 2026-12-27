//! mac-link: a server shared from a Mac as kwant keeps it, without a Mac: what a bot's lists and
//! switches see. `fake_mac.rs` is a whole Mac.
//!
//! Include it with `#[path = "common/shared_row.rs"] mod shared_row;`.
#![allow(dead_code)]

use kwnt::db::{
    device_links::{SavedShare, ShareInput},
    Database,
};
use serde_json::json;

/// The Mac shares the server `name`, with one tool; or, with `None`, nothing any more. The server's id.
pub async fn mac_shares(db: &Database, name: Option<&str>) -> Option<String> {
    db.link_device("mac-1", "Studio Mac", None, "sign-in-1").await.unwrap();
    let share = |name: &str| ShareInput {
        share_id: format!("share-{name}"),
        name: name.into(),
        space_id: None,
        fingerprint: "program-1".into(),
        server_info: json!({ "name": name }),
        tools: vec![json!({ "name": "add", "inputSchema": { "type": "object" } })],
    };
    let list: Vec<ShareInput> = name.map(share).into_iter().collect();
    let saved = db.apply_device_shares("mac-1", "sign-in-1", &list).await.unwrap().expect("the Mac is linked");
    saved.shares.into_iter().next().map(|saved| match saved {
        SavedShare::Kept { server_id, .. } => server_id,
        other => panic!("not taken: {other:?}"),
    })
}
