//! Booking facts from schema.org JSON-LD in an email's HTML (kwant Life, spec §2.3). Airlines,
//! hotels, rail and ticket sites put a machine-readable copy of the booking in a
//! `<script type="application/ld+json">` block; reading it needs no AI and can't be argued with
//! by the mail's prose.
//!
//! `html_to_text` drops `<script>` (`html.rs`), so the blocks are pulled from the raw HTML part
//! here, before that step. The tag scan follows `server/page_source.rs`, but keeps the parsed
//! objects. Bounded: at most [`MAX_BLOCKS`] blocks of [`MAX_BLOCK_BYTES`] each are read, and each
//! reservation keeps a bounded set of fields.
//!
//! Trust: a fact is certain only when the caller says the From domain passed DMARC
//! (`auth_results::trusted_dmarc`). Otherwise every field is `uncertain` and waits for the
//! person, so a spoofed "your flight changed" mail can't silently move a trip.

use mail_parser::{MessageParser, PartType};
use serde_json::Value;
use std::collections::BTreeMap;

/// The most JSON-LD blocks read from one mail (valid blocks; an oversize or broken one is skipped).
pub const MAX_BLOCKS: usize = 10;
/// A block over this many bytes is skipped whole.
pub const MAX_BLOCK_BYTES: usize = 64 * 1024;
/// The most fields kept per reservation.
const MAX_FIELDS: usize = 80;
/// How deep a field path goes (`reservationFor.departureAirport.iataCode` is 3).
const MAX_DEPTH: usize = 5;
/// The most items read from any array (and the most reservations per block).
const MAX_ARRAY: usize = 5;
/// The longest value kept, in characters.
const MAX_VALUE_CHARS: usize = 500;
/// The most HTML read per mail, across parts.
const MAX_HTML_BYTES: usize = 2 * 1024 * 1024;

/// The reservation types Life reads (§2.3).
pub const RESERVATION_TYPES: [&str; 7] = [
    "FlightReservation",
    "LodgingReservation",
    "EventReservation",
    "TrainReservation",
    "BusReservation",
    "RentalCarReservation",
    "FoodEstablishmentReservation",
];

/// One booking found in a mail.
#[derive(Debug, Clone, PartialEq)]
pub struct Reservation {
    /// The schema.org type without its prefix, e.g. `FlightReservation`.
    pub kind: String,
    pub number: Option<String>,
    /// `reservationStatus` is `ReservationCancelled`.
    pub cancelled: bool,
    /// Every scalar value by its dot path (`reservationFor.departureAirport.iataCode`); array
    /// items get their index (`reservationFor.0.name`) unless the array has a single item.
    pub fields: BTreeMap<String, Field>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub value: String,
    /// "path: value", so the card can show where the fact came from.
    pub quote: String,
    /// The mail didn't pass DMARC for its From domain, so the person confirms it first.
    pub uncertain: bool,
}

/// The HTML parts of a raw RFC 822 mail, decoded (quoted-printable, base64, charset).
pub fn html_parts(raw: &[u8]) -> Vec<String> {
    let Some(m) = MessageParser::default().parse(raw) else { return Vec::new() };
    let mut out = Vec::new();
    let mut total = 0usize;
    for id in &m.html_body {
        if let Some(PartType::Html(h)) = m.parts.get(*id as usize).map(|p| &p.body) {
            if total + h.len() > MAX_HTML_BYTES {
                break;
            }
            total += h.len();
            out.push(h.to_string());
        }
    }
    out
}

/// The reservations in a raw mail's HTML parts. `dmarc_trusted` is the caller's
/// `trusted_dmarc` verdict for the From domain.
pub fn reservations_in_mail(raw: &[u8], dmarc_trusted: bool) -> Vec<Reservation> {
    let mut out = Vec::new();
    let mut blocks_left = MAX_BLOCKS;
    for html in html_parts(raw) {
        if blocks_left == 0 {
            break;
        }
        let blocks = blocks(&html, blocks_left);
        blocks_left -= blocks.len();
        for b in &blocks {
            collect(b, dmarc_trusted, &mut out, 0);
        }
    }
    out
}

/// The reservations in one HTML document.
pub fn reservations(html: &str, dmarc_trusted: bool) -> Vec<Reservation> {
    let mut out = Vec::new();
    for b in blocks(html, MAX_BLOCKS) {
        collect(&b, dmarc_trusted, &mut out, 0);
    }
    out
}

/// The parsed `application/ld+json` script blocks, at most `limit`, skipping oversize or broken
/// ones.
fn blocks(html: &str, limit: usize) -> Vec<Value> {
    // ASCII lowercasing keeps byte offsets, so positions found in `lower` index `html`
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut at = 0;
    while out.len() < limit {
        let Some(open) = lower[at..].find("<script").map(|p| at + p) else { break };
        let Some(gt) = lower[open..].find('>').map(|p| open + p) else { break };
        let tag = &lower[open..gt];
        let body_start = gt + 1;
        let body_end = lower[body_start..].find("</script").map_or(html.len(), |p| body_start + p);
        at = body_end;
        if !is_ld_json(tag) {
            continue;
        }
        let body = html[body_start..body_end].trim();
        if body.len() > MAX_BLOCK_BYTES {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(body) {
            out.push(v);
        }
    }
    out
}

/// The open tag (lowercased) has `type="application/ld+json"` (any quotes or none).
fn is_ld_json(tag: &str) -> bool {
    let Some(t) = tag.find("type") else { return false };
    let rest = tag[t + 4..].trim_start();
    let Some(rest) = rest.strip_prefix('=') else { return false };
    rest.trim_start().trim_start_matches(['"', '\'']).starts_with("application/ld+json")
}

/// `https://schema.org/FlightReservation`, `schema:FlightReservation` → `FlightReservation`.
fn short_type(t: &str) -> &str {
    let t = t.trim();
    let t = t.rsplit(['/', '#']).next().unwrap_or(t);
    t.strip_prefix("schema:").unwrap_or(t)
}

fn types(v: &Value) -> Vec<&str> {
    match v.get("@type") {
        Some(Value::String(s)) => vec![short_type(s)],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(short_type).collect(),
        _ => Vec::new(),
    }
}

/// Finds reservations in a block: the top value, an array of values, or an `@graph`.
fn collect(v: &Value, trusted: bool, out: &mut Vec<Reservation>, depth: usize) {
    if depth > 2 || out.len() >= MAX_BLOCKS * MAX_ARRAY {
        return;
    }
    match v {
        Value::Array(items) => items.iter().take(MAX_ARRAY * 4).for_each(|i| collect(i, trusted, out, depth + 1)),
        Value::Object(map) => {
            if let Some(kind) = types(v).into_iter().find(|t| RESERVATION_TYPES.contains(t)) {
                out.push(reservation(kind, v, trusted));
            } else if let Some(graph) = map.get("@graph") {
                collect(graph, trusted, out, depth + 1);
            }
        }
        _ => {}
    }
}

fn reservation(kind: &str, v: &Value, trusted: bool) -> Reservation {
    let mut fields = BTreeMap::new();
    flatten(v, "", 0, trusted, &mut fields);
    let number = fields.get("reservationNumber").map(|f: &Field| f.value.clone());
    let cancelled = fields.get("reservationStatus").is_some_and(|f| short_type(&f.value) == "ReservationCancelled");
    Reservation { kind: kind.to_string(), number, cancelled, fields }
}

fn flatten(v: &Value, path: &str, depth: usize, trusted: bool, out: &mut BTreeMap<String, Field>) {
    if out.len() >= MAX_FIELDS {
        return;
    }
    let join = |k: &str| if path.is_empty() { k.to_string() } else { format!("{path}.{k}") };
    let value = match v {
        Value::Object(map) => {
            if depth >= MAX_DEPTH {
                return;
            }
            for (k, child) in map {
                if k.starts_with('@') || k.is_empty() {
                    continue;
                }
                flatten(child, &join(k), depth + 1, trusted, out);
            }
            return;
        }
        Value::Array(items) => {
            if depth >= MAX_DEPTH {
                return;
            }
            if items.len() == 1 {
                flatten(&items[0], path, depth, trusted, out);
            } else {
                for (i, item) in items.iter().take(MAX_ARRAY).enumerate() {
                    flatten(item, &join(&i.to_string()), depth + 1, trusted, out);
                }
            }
            return;
        }
        Value::String(s) => s.trim().chars().take(MAX_VALUE_CHARS).collect::<String>(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => return,
    };
    if value.is_empty() || path.is_empty() {
        return;
    }
    out.insert(path.to_string(), Field { quote: format!("{path}: {value}"), value, uncertain: !trusted });
}
