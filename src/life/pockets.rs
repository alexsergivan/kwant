//! The shared pages of Life (`pocket.create`, spec §3.2) over the pocket apps kwant already has:
//! a trip's costs (`split`), a wishlist and a party invitation (`gather`).
//!
//! The runner calls [`LifePockets::create`] only after the person's yes, and only the person
//! passes the link on. A page nobody outside could open is ended again and the card says so.
//! What a page says comes from the card and from About you; kwant never makes up a time or a
//! place for it.

use crate::db::life::LifeMoment;
use crate::db::spaces::SpaceId;
use crate::life::deps::{LifePockets, PocketMade};
use crate::life::runner::known_fact;
use crate::pocket::{self, CreateRequest};
use crate::server::AppState;
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;

/// Titles and list items on a shared page.
const TITLE_MAX: usize = 80;
const ITEM_MAX: usize = 120;
/// Names on a split, and the most it takes.
const PERSON_MAX: usize = 20;
const PEOPLE_MAX: usize = 30;
/// Whose list or party it is.
const OWNER_MAX: usize = 40;

const GONE_WRONG: &str = "something went wrong in kwant";
const NO_PAGE: &str = "this kwant can't make one yet";
const NO_ADDRESS: &str = "kwant has no address yet that other people can open";

/// The shared pages of this server.
pub fn server_pockets(state: &AppState) -> Arc<dyn LifePockets> {
    Arc::new(ServerPockets { state: state.clone() })
}

struct ServerPockets {
    state: AppState,
}

fn wrong(e: impl std::fmt::Display) -> String {
    tracing::warn!("kwant Life: a shared page: {e}");
    GONE_WRONG.into()
}

fn cut(s: &str, max: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect::<String>().trim_end().to_string()
}

/// The names for a split: each once, and the person's own among them when kwant knows it, so
/// their share counts. Without it the list stays open and they add themselves.
fn split_spec(title: &str, people: &str, me: Option<&str>) -> Value {
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let mut names: Vec<String> = vec![];
    for p in people.split(',').map(|p| cut(p, PERSON_MAX)).filter(|p| !p.is_empty()) {
        if !names.iter().any(|n| same(n, &p)) {
            names.push(p);
        }
    }
    let first = me.and_then(|n| n.split_whitespace().next()).map(|n| cut(n, PERSON_MAX));
    let mut host = names.iter().find(|n| me.is_some_and(|me| same(n, me)) || first.as_deref().is_some_and(|f| same(n, f))).cloned();
    if host.is_none() && names.len() < PEOPLE_MAX {
        if let Some(f) = first {
            names.push(f.clone());
            host = Some(f);
        }
    }
    let mut spec = json!({"title": cut(title, TITLE_MAX), "people": names, "open_list": host.is_none()});
    if let Some(h) = host {
        spec["host_name"] = json!(h);
    }
    spec
}

/// An invitation to the birthday. kwant knows the day, not the party's time or place, so the page
/// doesn't name one; answers close at the end of the day.
fn party_spec(day: chrono::NaiveDate, me: Option<&str>) -> Value {
    let me = me.map(|n| cut(n, OWNER_MAX));
    let mut spec = json!({
        "face": "rsvp",
        "title": me.as_ref().map_or_else(|| "Birthday".to_string(), |n| format!("{n}'s birthday")),
        "closes_at": day.to_string(),
    });
    if let Some(n) = me {
        spec["host_name"] = json!(n);
    }
    spec
}

/// The list the person just said yes to, item by item.
fn wishlist_spec(list: &Value, me: &str) -> Option<Value> {
    let items: Vec<Value> = list
        .get("items")?
        .as_array()?
        .iter()
        .filter_map(|i| i.get("text").and_then(Value::as_str))
        .map(|t| cut(t, ITEM_MAX))
        .filter(|t| !t.is_empty())
        .enumerate()
        .map(|(n, t)| json!({"id": format!("i{}", n + 1), "title": t}))
        .collect();
    let me = cut(me, OWNER_MAX);
    (!items.is_empty()).then(|| json!({"title": format!("{me}'s wishlist"), "owner_name": me, "items": items}))
}

impl ServerPockets {
    async fn my_name(&self, space: &SpaceId) -> Result<Option<String>, String> {
        let about = self.state.db.life_about(space).await.map_err(wrong)?;
        Ok(about.into_iter().find(|a| a.key == "name").map(|a| a.value.trim().replace(['<', '>'], "")).filter(|n| !n.is_empty()))
    }

    async fn spec(&self, space: &SpaceId, kit: &str, title: &str, m: &LifeMoment) -> Result<Value, String> {
        let db = &self.state.db;
        let me = self.my_name(space).await?;
        match kit {
            "split" => {
                let facts = db.life_facts(space, &m.id).await.map_err(wrong)?;
                let people = known_fact(&facts, "people").ok_or("kwant doesn't know who comes along")?;
                Ok(split_spec(title, people, me.as_deref()))
            }
            "gather" => {
                let day = crate::routines::local_date(&m.tz, m.starts_at).ok().flatten().unwrap_or_else(|| m.starts_at.date_naive());
                Ok(party_spec(day, me.as_deref()))
            }
            "wishlist" => {
                let me = me.ok_or("kwant doesn't know your name yet")?;
                let steps = db.life_steps(space, &m.id).await.map_err(wrong)?;
                steps
                    .iter()
                    .find(|s| s.step_key == "wishlist" && matches!(s.state.as_str(), "ready" | "done"))
                    .and_then(|s| s.result.as_deref())
                    .and_then(|r| serde_json::from_str::<Value>(r).ok())
                    .and_then(|list| wishlist_spec(&list, &me))
                    .ok_or_else(|| "the list is empty".to_string())
            }
            _ => Err(NO_PAGE.into()),
        }
    }
}

#[async_trait]
impl LifePockets for ServerPockets {
    async fn create(&self, space: &SpaceId, kit: &str, title: &str, moment_id: &str) -> Result<PocketMade, String> {
        if pocket::kits::kit(kit).is_none() {
            return Err(NO_PAGE.into());
        }
        if !pocket::enabled_for(&self.state.db, kit).await {
            return Err("Pocket apps are off on this kwant".into());
        }
        let m = self.state.db.life_moment(space, moment_id).await.map_err(wrong)?.ok_or(GONE_WRONG)?;
        let spec = self.spec(space, kit, title, &m).await?;
        let req = CreateRequest { kit: kit.to_string(), spec, owner_kwant_id: None, opens_at: None, closes_at: None, origin: None };
        let (page, _) = pocket::create(&self.state, req).await.map_err(|e| e.message)?;
        let code = page.row.code.clone();
        // The address that stays: never a quick tunnel, which is gone when kwant restarts
        let join = crate::server::santa_tool::kit_join(&self.state, &page).await;
        let link = join.as_ref().and_then(|j| j["anywhere_url"].as_str()).filter(|u| u.starts_with("https://")).map(str::to_string);
        match link {
            Some(link) => Ok(PocketMade { pocket_id: code, link }),
            None => {
                self.end(space, &code).await?;
                Err(NO_ADDRESS.into())
            }
        }
    }

    async fn guests_acted(&self, _: &SpaceId, pocket_id: &str) -> Result<u32, String> {
        let page = pocket::snapshot(&self.state, pocket_id).await.map_err(|e| e.message)?;
        Ok(page.map_or(0, |p| u32::try_from(p.rows.len().max(p.player_count())).unwrap_or(u32::MAX)))
    }

    async fn end(&self, _: &SpaceId, pocket_id: &str) -> Result<(), String> {
        // One that is gone already has nothing left to end
        if pocket::snapshot(&self.state, pocket_id).await.map_err(|e| e.message)?.is_none() {
            return Ok(());
        }
        pocket::end(&self.state, pocket_id).await.map(|_| ()).map_err(|e| e.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pocket::kits::Kit;

    #[test]
    fn a_split_has_every_name_once_and_the_person_among_them() {
        let s = split_spec("Lisbon, Mar 1 – 5", "Ana, Ben, ana", Some("Kim Example"));
        assert_eq!(s["people"], json!(["Ana", "Ben", "Kim"]));
        assert_eq!((&s["host_name"], &s["open_list"]), (&json!("Kim"), &json!(false)));
        let s = split_spec("Lisbon", "Ana, Kim", Some("Kim Example"));
        assert_eq!((&s["people"], &s["host_name"]), (&json!(["Ana", "Kim"]), &json!("Kim")));
        // No name in About you: the list stays open
        let s = split_spec("Lisbon", "Ana, Ben", None);
        assert_eq!((&s["people"], &s["open_list"]), (&json!(["Ana", "Ben"]), &json!(true)));
        assert!(crate::pocket::split::Split.validate_spec(&s).is_ok());
    }

    #[test]
    fn an_invitation_names_no_time_or_place_kwant_does_not_know() {
        let day = chrono::Utc::now().date_naive() + chrono::Duration::days(20);
        for me in [None, Some("Kim")] {
            let s = party_spec(day, me);
            assert!(s.get("event_at").is_none() && s.get("place").is_none() && s.get("when").is_none(), "{s}");
            assert_eq!(crate::pocket::gather::Gather.validate_spec(&s), Ok(()));
        }
    }

    #[test]
    fn a_wishlist_is_the_list_on_the_card() {
        let list = json!({"items": [{"text": "A  book"}, {"text": " "}, {"text": "Socks"}]});
        let s = wishlist_spec(&list, "Kim").unwrap();
        assert_eq!(s["items"], json!([{"id": "i1", "title": "A book"}, {"id": "i2", "title": "Socks"}]));
        assert_eq!(crate::pocket::wishlist::Wishlist.validate_spec(&s), Ok(()));
        assert!(wishlist_spec(&json!({"items": []}), "Kim").is_none());
    }
}
