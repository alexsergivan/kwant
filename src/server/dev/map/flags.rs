//! The flags kwant puts on a map itself (brief item 2): the same path rules that size a change's
//! risk (risk.rs) and the production floor's deploy and CI paths, matched against the files each
//! inside part holds at the drawn commit. A bot can't write these; it only adds `bot_read` ones.

use super::{path_holds, Flag, Part, PROD_FLOOR, RISK_RULE};
use crate::server::dev::facts::FileDiff;
use crate::server::dev::risk;

/// kwant's flags for one inside part, from `files` (its own folder's, the repo's or a linked
/// folder's): at most one per kind, in a fixed order.
pub fn rule_flags(part: &Part, files: &[String]) -> Vec<Flag> {
    if part.place != "inside" {
        return Vec::new();
    }
    let held: Vec<&String> = files.iter().filter(|f| part.paths.iter().any(|p| path_holds(p, f))).collect();
    if held.is_empty() {
        return Vec::new();
    }
    let diffs: Vec<FileDiff> = held
        .iter()
        .map(|f| FileDiff { path: f.to_string(), status: "unchanged".into(), additions: 0, deletions: 0, patch: None, previous_path: None })
        .collect();
    let areas = risk::security_areas(&diffs);
    let mut out = Vec::new();
    let flag = |kind: &str, why: &str, source: &str| Flag { kind: kind.into(), why: why.into(), source: source.into() };
    if areas.contains(&"payments") {
        out.push(flag("money", "Has payment files", RISK_RULE));
    }
    if held.iter().any(|f| risk::is_deploy_path(f) || risk::is_ci_path(f)) {
        out.push(flag("production", "Has deploy or CI files", PROD_FLOOR));
    }
    let secrets: Vec<&str> = areas.iter().copied().filter(|a| *a != "payments").collect();
    if !secrets.is_empty() {
        let why = match secrets[0] {
            "auth" => "Has sign-in files",
            "passwords" => "Has password files",
            "crypto" => "Has encryption files",
            _ => "Has files that hide private data",
        };
        out.push(flag("secrets", why, RISK_RULE));
    }
    if held.iter().any(|f| risk::is_migration_path(f)) {
        out.push(flag("customer_data", "Has database migrations", RISK_RULE));
    }
    out
}

/// A part's flags once kwant's are in: kwant's first, then the bot's of other kinds.
pub fn merge(part: &mut Part, files: &[String]) {
    let mut flags = rule_flags(part, files);
    for f in part.flags.drain(..) {
        if !flags.iter().any(|g| g.kind == f.kind) {
            flags.push(f);
        }
    }
    part.flags = flags;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: &str, paths: &[&str], flags: Vec<Flag>) -> Part {
        Part {
            id: id.into(),
            name: id.into(),
            does: String::new(),
            icon: String::new(),
            place: "inside".into(),
            folder_id: Some("main".into()),
            rank: 0,
            order: 0,
            paths: paths.iter().map(|p| p.to_string()).collect(),
            key_files: vec![],
            flags,
        }
    }

    #[test]
    fn kwant_flags_parts_from_their_files_and_keeps_the_bots_other_kinds() {
        let files: Vec<String> = ["orders/payment.py", "orders/auth.py", "deploy/fly.toml", ".github/workflows/ci.yml", "db/migrations/001.sql", "web/app.py"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut orders = part("orders", &["orders/"], vec![Flag { kind: "money".into(), why: "bot says".into(), source: "bot_read".into() }, Flag { kind: "live_system".into(), why: "Talks to the exchange".into(), source: "bot_read".into() }]);
        merge(&mut orders, &files);
        let kinds: Vec<(&str, &str)> = orders.flags.iter().map(|f| (f.kind.as_str(), f.source.as_str())).collect();
        assert_eq!(kinds, [("money", "risk_rule"), ("secrets", "risk_rule"), ("live_system", "bot_read")]);

        let mut ship = part("ship", &["deploy/", ".github/workflows/"], vec![]);
        merge(&mut ship, &files);
        assert_eq!(ship.flags, [Flag { kind: "production".into(), why: "Has deploy or CI files".into(), source: "prod_floor".into() }]);

        let mut db = part("db", &["db/"], vec![]);
        merge(&mut db, &files);
        assert_eq!(db.flags.iter().map(|f| f.kind.as_str()).collect::<Vec<_>>(), ["customer_data"]);

        assert!(rule_flags(&part("web", &["web/"], vec![]), &files).is_empty());
        // A linked folder's part is flagged from that folder's files (project-map-linked-deps)
        let mut billing = part("billing", &["src/"], vec![]);
        billing.folder_id = Some("engine-core".into());
        let linked_files = vec!["src/stripe/payment.rs".to_string()];
        assert_eq!(rule_flags(&billing, &linked_files).iter().map(|f| f.kind.as_str()).collect::<Vec<_>>(), ["money"]);
        let mut outside = part("xch", &[], vec![]);
        outside.place = "outside".into();
        assert!(rule_flags(&outside, &files).is_empty());
    }
}
