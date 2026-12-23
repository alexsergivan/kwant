//! Which text on a card is a place, and whether the map's answer really is that place.
//!
//! A calendar's location field holds anything: an address, "Online", "Room 4", a meeting link
//! with its password. The map service answers most of it with some spot on earth, so there are two
//! checks, and both say no when in doubt:
//!
//! - [`may_look_up`], before anything is sent: links, meeting numbers, passwords, email addresses
//!   and words that name no place stay here.
//! - [`judge`], on the answer: a street counts only with its town, and a name alone only when it
//!   is a well-known place.

use super::geo::{is_house_number, Found};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// How well-known a place must be to count by its name alone (Nominatim's `importance`, 0 to 1).
/// Towns, airports and main stations are above it; a building called "Room 4" is near 0.
const KNOWN: f64 = 0.4;
/// The same for anything else, like a park or a museum.
const FAMOUS: f64 = 0.5;
/// How long a place's name on a card may be.
const SHOWN_MAX: usize = 36;

/// A match that can be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sure {
    /// A street or a named place whose postcode agrees too.
    Exact,
    /// A street or a named place in a town of that name. There may be another, so the card names it.
    InTown(String),
    /// A well-known place, by its name.
    Known(String),
    /// A whole town, region or postcode area: fine for the weather, no point to drive to.
    Area(String),
}

/// Words of an online meeting, or of what gets a person into one. Compared after [`words`].
const MEETING: &[&str] = &[
    "online", "virtual", "virtuell", "virtuel", "virtuelle", "remote", "zoom", "webex", "skype", "teams", "facetime", "jitsi",
    "gotomeeting", "gotomeet", "bluejeans", "whatsapp", "webinar", "livestream", "videocall", "videokonferenz", "videoanruf",
    "visio", "visioconference", "videoconferencia", "videollamada", "videochiamata", "phone", "telephone", "telefon", "telefonisch",
    "telefono", "telefonat", "anruf", "passcode", "password", "passwort", "kennwort", "kenncode", "zugangscode", "pwd", "pin",
    "contrasena", "code", "id", "call", "link", "einwahl", "slack", "discord", "huddle", "hangouts", "онлаин", "пароль", "オンライン",
];
/// The same, when it takes more than one word.
const MEETING_PHRASES: &[&str] = &[
    "google meet", "meeting id", "meeting link", "video call", "phone call", "conference call", "dial in", "access code", "door code",
    "besprechungs id", "en ligne", "en linea", "in linea", "mot de passe",
];
/// Words that say what kind of room or building, never which one.
const PLAIN: &[&str] = &[
    "room", "raum", "zimmer", "sala", "salle", "floor", "etage", "stock", "og", "eg", "level", "building", "gebaude", "suite", "apt",
    "office", "buro", "bureau", "oficina", "home", "zuhause", "hause", "zu", "at", "the", "my", "our", "bei", "in", "im", "to", "and",
    "und", "meeting", "besprechung", "besprechungsraum", "conference", "konferenzraum", "boardroom", "lobby", "reception", "kitchen",
    "clinic", "klinik", "praxis", "practice", "surgery", "dentist", "zahnarzt", "doctor", "arzt", "dr", "hospital", "krankenhaus",
    "studio", "gym", "library", "bibliothek", "church", "kirche", "school", "schule", "university", "universitat", "museum", "hotel",
    "restaurant", "cafe", "bar", "cinema", "kino", "theater", "theatre", "rathaus", "park", "station", "bahnhof", "hauptbahnhof",
    "airport", "flughafen", "aeroporto", "aeropuerto", "gate", "terminal", "downtown", "tba", "tbd", "tbc", "here", "there",
];
/// With these, a text without a number is a doctor and no address: it would only tell the map who
/// the person sees.
const CARE: &[&str] = &["dr", "doctor", "arzt", "zahnarzt", "dentist", "praxis", "practice", "surgery", "clinic", "klinik"];
/// Words for a kind of street; [`words`] has already made "Straße" and "strasse" into "str".
const STREET: &[&str] = &[
    "str", "street", "st", "road", "rd", "avenue", "ave", "av", "lane", "ln", "drive", "way", "square", "sq", "boulevard", "blvd",
    "weg", "platz", "allee", "gasse", "ring", "ufer", "damm", "rue", "place", "via", "viale", "piazza", "calle", "plaza", "rua",
    "avenida", "praca", "straat", "laan", "plein",
];
/// Words around a town's name in the map's answer: "Greater London", "City of Westminster".
const AROUND_TOWN: &[&str] = &[
    "greater", "city", "of", "county", "district", "metropolitan", "borough", "municipality", "region", "landkreis", "kreis", "bezirk",
    "gemeinde", "stadt", "samtgemeinde",
];
/// Too common in names to say which town.
const COMMON: &[&str] = &["new", "old", "north", "south", "east", "west", "upper", "lower", "bad", "saint", "san", "santa"];

/// Lowercase without accents, so "Campanhã" and "Campanha" are the same.
fn fold(text: &str) -> String {
    text.to_lowercase().replace('ß', "ss").replace('ø', "o").replace('ł', "l").nfkd().filter(|c| !is_combining_mark(*c)).collect()
}

/// The words of `text`, folded, with every spelling of "Straße" as "str".
pub fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.strip_suffix("strasse").map_or_else(|| w.to_string(), |start| format!("{start}str")))
        .collect()
}

fn has(list: &[&str], word: &str) -> bool {
    list.contains(&word)
}

fn has_letter(word: &str) -> bool {
    word.chars().any(char::is_alphabetic)
}

/// Whether `text` may be sent to a map: it can be a place, and it holds no link, no meeting
/// number, no password and no email address.
pub fn may_look_up(text: &str) -> bool {
    // A link's query and an email address, wherever they stand
    if text.contains(['@', '?', '=']) || text.contains("://") || text.split_whitespace().any(|t| looks_like_link(t) || is_meeting_code(t)) || has_long_number(text) {
        return false;
    }
    let all = words(text);
    if all.iter().any(|w| has(CARE, w)) && !text.contains(|c: char| c.is_ascii_digit()) {
        return false;
    }
    let flat = format!(" {} ", all.join(" "));
    if all.iter().any(|w| has(MEETING, w)) || MEETING_PHRASES.iter().any(|p| flat.contains(&format!(" {p} "))) {
        return false;
    }
    // "Room 4" and "Dentist, 2nd floor" name no place
    let names = all.iter().filter(|w| w.chars().count() > 1 && w.chars().all(char::is_alphabetic) && !has(PLAIN, w) && !has(STREET, w)).count();
    // "Hauptstrasse 5" and "Wall Street": one name and a street can't have the town in it
    let street = all.iter().enumerate().any(|(i, w)| w.chars().any(|c| c.is_ascii_digit()) || is_street_word(i, w));
    names > 1 || (names == 1 && (!street || all.iter().any(|w| is_postcode(w))))
}

/// The "St" that starts "St. Gallen" is a saint, not a street.
fn is_street_word(at: usize, word: &str) -> bool {
    has(STREET, word) && (at > 0 || word != "st")
}

/// "zoom.us/j/1", "meet.example.com": a web address without its "https://". "St.Gallen" is not
/// one, and neither is "a.M.".
fn looks_like_link(token: &str) -> bool {
    const SHORT: &[&str] = &["st", "dr", "prof", "str", "av", "nr"];
    token.split(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '/'))).any(|piece| {
        let host = piece.trim_start_matches('/').split('/').next().unwrap_or_default().trim_matches('.');
        let labels: Vec<&str> = host.split('.').collect();
        let end = labels.last().copied().unwrap_or_default();
        let domain = labels.len() > 1 && labels.iter().all(|l| !l.is_empty()) && end.chars().count() > 1 && end.chars().all(char::is_alphabetic);
        let abbreviated = labels.len() == 2 && !piece.contains('/') && has(SHORT, &labels[0].to_lowercase());
        domain && !abbreviated
    })
}

/// "abc-defg-hij", how Google Meet names a meeting.
fn is_meeting_code(token: &str) -> bool {
    let token = token.trim_matches(|c: char| !c.is_alphanumeric());
    token.chars().all(|c| c == '-' || c.is_ascii_lowercase()) && token.split('-').map(str::len).eq([3, 4, 3])
}

/// A phone number or a meeting's number: seven digits in one go, "812 3456 7890", or "+49 …".
/// A house number and a postcode are shorter.
fn has_long_number(text: &str) -> bool {
    let mut groups = 0;
    for token in text.split(|c: char| c.is_whitespace() || matches!(c, '-' | '.' | '(' | ')' | '/')).filter(|t| !t.is_empty()) {
        if token.starts_with('+') && token[1..].starts_with(|c: char| c.is_ascii_digit()) {
            return true;
        }
        let digits = token.chars().filter(char::is_ascii_digit).count();
        let only = token.trim_end_matches([',', ';']).chars().all(|c| c.is_ascii_digit());
        groups = if only && digits >= 3 { groups + 1 } else { 0 };
        if digits >= 7 || groups >= 3 {
            return true;
        }
        if token.ends_with([',', ';']) {
            groups = 0;
        }
    }
    false
}

/// Whether the map's answer is the place `text` means. `None` when that isn't sure.
pub fn judge(text: &str, found: &Found) -> Option<Sure> {
    let typed = words(text);
    let parts: Vec<Vec<String>> = found.label.split(',').map(words).filter(|p| !p.is_empty()).collect();
    let shown: Vec<&str> = found.label.split(',').map(str::trim).filter(|p| !words(p).is_empty()).collect();
    // "Name, 5, Street, Quarter, Town, 12345, Country": the town is behind the street, and the
    // country alone doesn't say which town
    let mut street = usize::from(found.named);
    if shown.get(street).is_some_and(|p| is_house_number(p)) {
        street += 1;
    }
    let behind = (street + 1).min(parts.len())..parts.len().saturating_sub(1).max((street + 1).min(parts.len()));
    let front: Vec<&String> = parts[..behind.start].iter().flatten().collect();
    let in_front = |w: &String| front.contains(&w);

    let is_name = |w: &String| w.chars().count() > 1 && has_letter(w) && !has(PLAIN, w) && !has(STREET, w);
    let names: Vec<&String> = typed.iter().filter(|w| is_name(w)).collect();
    let street_agrees = |but: &[String]| {
        typed.iter().filter(|w| !but.contains(w)).any(|w| {
            (is_name(w) || (found.area && is_postcode(w))) && front.iter().any(|f| same_word(w, f))
        })
    };

    if behind.clone().any(|i| parts[i].iter().any(|w| is_postcode(w) && typed.contains(w))) && street_agrees(&[]) {
        return Some(if found.area { Sure::Area(short(&shown, 0)) } else { Sure::Exact });
    }
    let town = behind.clone().find(|&i| {
        town_words(&parts[i]).iter().any(|name| {
            // "Washington Street 5" isn't in Washington, unless Washington was typed again
            let typed_for_it = name.iter().all(|w| typed.iter().filter(|t| *t == w).count() > usize::from(in_front(w)));
            // Typed twice, it is the street's name as well as the town's
            let but: &[String] = if name.iter().all(in_front) { &[] } else { name };
            typed_for_it && name.iter().any(|w| w.chars().count() > 1 && has_letter(w) && !has(COMMON, w)) && street_agrees(but)
        })
    });
    if let Some(i) = town {
        return Some(if found.area { Sure::Area(short(&shown, 0)) } else { Sure::InTown(short(&shown, i)) });
    }

    let everywhere: Vec<&String> = parts.iter().flatten().collect();
    let all_agree = !names.is_empty() && names.iter().all(|w| everywhere.iter().any(|f| same_word(w, f)));
    // The map writes "Lisboa" and "Wien"; a town typed in another language is fine, a street isn't
    let no_street = !typed.iter().enumerate().any(|(i, w)| w.chars().any(|c| c.is_ascii_digit()) || is_street_word(i, w) || w.ends_with("str"));
    if found.area && found.weight >= KNOWN && (all_agree || no_street) {
        return Some(Sure::Area(short(&shown, 0)));
    }
    let any_agrees = names.iter().any(|w| front.iter().any(|f| same_word(w, f)));
    let known = (found.airport && found.weight >= KNOWN)
        || (found.station && found.weight >= KNOWN && any_agrees)
        || (found.weight >= FAMOUS && all_agree);
    (known && no_street).then(|| Sure::Known(short(&shown, 0)))
}

/// The same word, or one is the start of the other: "Haupt" and "Hauptstr".
fn same_word(a: &str, b: &str) -> bool {
    let long = |w: &str| w.chars().count() >= if w.is_ascii() { 4 } else { 2 };
    a == b || (long(a) && b.starts_with(a)) || (long(b) && a.starts_with(b))
}

/// "12345", "SW1A", "2AA": digits enough for a postcode, or digits and letters in one word that
/// isn't a house number or "5th".
fn is_postcode(word: &str) -> bool {
    let digits = word.chars().filter(char::is_ascii_digit).count();
    let len = word.chars().count();
    if digits == len {
        (4..=6).contains(&len)
    } else {
        let counted = ["st", "nd", "rd", "th", "er"].iter().any(|end| word.strip_suffix(*end).is_some_and(|n| n.chars().all(|c| c.is_ascii_digit())));
        digits > 0 && (3..=4).contains(&len) && word.is_ascii() && !is_house_number(word) && !counted
    }
}

/// What must be typed for a town of the answer: its name without "Greater" or "City of", or just
/// "Frankfurt" for "Frankfurt am Main".
fn town_words(part: &[String]) -> Vec<Vec<String>> {
    let name: Vec<String> = part.iter().filter(|w| !has(AROUND_TOWN, w)).cloned().collect();
    let mut out = Vec::new();
    if let Some(cut) = name.iter().position(|w| w.chars().count() <= 3).filter(|cut| *cut > 0) {
        if name[0].chars().count() > 4 {
            out.push(name[..cut].to_vec());
        }
    }
    if !name.is_empty() {
        out.push(name);
    }
    out
}

/// Two names of the answer from `at` on, for the card: "Neustadt, Rheinland-Pfalz". No postcodes
/// and no house numbers. Short enough that the runner's 120 characters keep the map's credit too.
fn short(shown: &[&str], at: usize) -> String {
    let names: Vec<&str> = shown[at..].iter().filter(|p| has_letter(p) && !words(p).iter().any(|w| is_postcode(w))).take(2).copied().collect();
    let both = names.join(", ");
    let name = if both.chars().count() <= SHOWN_MAX { both.as_str() } else { names.first().copied().unwrap_or_default() };
    super::today::one_line(name, SHOWN_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(label: &str) -> Found {
        Found { label: label.into(), ..Found::default() }
    }

    #[test]
    fn an_address_or_a_town_may_be_looked_up() {
        for yes in [
            "Musterstrasse 5, 12345 Musterstadt",
            "Musterstr. 12-14 12345 Musterstadt",
            "Beispielallee 7, Beispielstadt",
            "Praxis Dr. Muster, Beispielallee 7, 12345 Beispielstadt",
            "Room 4, Beispielallee 7, 12345 Beispielstadt",
            "12 Example Road, Sampletown AB1 2CD",
            "Musterstadt",
            "St. Gallen",
            "St.Gallen",
            "Frankfurt a.M.",
            "Alexanderplatz, Berlin",
            "Lisbon Airport",
            "京都駅",
        ] {
            assert!(may_look_up(yes), "{yes}");
        }
    }

    #[test]
    fn a_link_a_number_or_a_password_stays_here() {
        for no in [
            "https://meet.example.com/abc?pwd=1",
            "zoom.us/j/81234567890?pwd=abc",
            "zoom.us/j/81234567890",
            "Room 4, meet.example.com/abc",
            "(meet.example.com)",
            "abc-defg-hij",
            "Beispielstadt, abc-defg-hij",
            "Beispielstadt Meeting ID: 812 3456 7890",
            "Beispielstadt 812 3456 7890",
            "Beispielstadt 812-345-678",
            "Beispielstadt 81234567890",
            "Beispielstadt +49 30 1234",
            "Beispielstadt, Passcode: k4mel",
            "Beispielstadt, Kenncode 4711",
            "Code 4711",
            "Anna Muster anna@example.com",
        ] {
            assert!(!may_look_up(no), "{no}");
        }
    }

    #[test]
    fn words_that_name_no_place_stay_here() {
        for no in [
            "", " ", "12345", "Online", "online (link follows)", "Room 4", "Raum B4", "Zimmer 12, 2. Stock", "Office", "Home", "TBD",
            "Microsoft Teams", "Phone call", "Google Meet", "Beispielallee 7", "Musterstr. 5", "Example Street", "Praxis Dr. Anna Muster",
        ] {
            assert!(!may_look_up(no), "{no}");
        }
    }

    #[test]
    fn a_street_counts_only_with_its_town() {
        let house = found("7, Beispielallee, Mitte, Beispielstadt, 12345, Deutschland");
        assert_eq!(judge("Beispielallee 7, 12345 Beispielstadt", &house), Some(Sure::Exact));
        assert_eq!(judge("Beispielallee 7, Beispielstadt", &house), Some(Sure::InTown("Beispielstadt, Deutschland".into())));
        assert_eq!(judge("Beispielallee 7, Anderstadt", &house), None, "another town");
        assert_eq!(judge("Andereweg 7, 12345 Beispielstadt", &house), None, "another street");
        assert_eq!(judge("Beispielallee 7", &house), None, "no town");
        assert_eq!(judge("Beispielallee 7, Deutschland", &house), None, "a country isn't a town");
        let named = Found { named: true, ..found("Musterhaus, 7, Beispielallee, Beispielstadt, 12345, Deutschland") };
        assert_eq!(judge("Beispielallee 7, 12345 Beispielstadt", &named), Some(Sure::Exact));
    }

    #[test]
    fn a_street_named_after_a_town_is_not_in_it() {
        let label = found("5, Musterstadt Street, Musterstadt, 12345, Example State, Example Country");
        assert_eq!(judge("Musterstadt Street 5", &label), None);
        assert!(judge("Musterstadt Street 5, Musterstadt", &label).is_some());
    }

    #[test]
    fn a_name_alone_must_be_well_known() {
        let unknown = Found { named: true, weight: 0.08, ..found("Musterhaus, 7, Beispielallee, Beispielstadt, 12345, Deutschland") };
        assert_eq!(judge("Musterhaus", &unknown), None);
        let known = Found { weight: 0.6, ..unknown };
        assert_eq!(judge("Musterhaus", &known), Some(Sure::Known("Musterhaus, Beispielallee".into())));
        assert_eq!(judge("Anderes Musterhaus", &known), None, "a word the map doesn't have");
        let airport = Found { airport: true, named: true, weight: 0.52, ..found("Aeroporto Exemplo, Alameda, Lisboa, 1700, Portugal") };
        assert!(matches!(judge("Lisbon Airport", &airport), Some(Sure::Known(_))), "the map writes it in its own language");
    }

    #[test]
    fn a_town_is_an_area_and_a_small_one_needs_more_than_its_name() {
        let town = |weight| Found { area: true, weight, ..found("Musterstadt, Example State, Deutschland") };
        assert_eq!(judge("Musterstadt", &town(0.6)), Some(Sure::Area("Musterstadt, Example State".into())));
        assert_eq!(judge("Musterstadt", &town(0.2)), None);
        assert_eq!(judge("Musterstadt", &Found::default()), None, "an answer that says nothing");
    }

    #[test]
    fn a_name_on_the_card_is_short() {
        let long = "Musterstadt an der langen Beispielau";
        assert_eq!(short(&[long, "Example State"], 0), long);
        assert_eq!(short(&["7", "12345", "Musterstadt"], 0), "Musterstadt");
        assert_eq!(short(&["12345"], 0), "");
        assert!(short(&["x".repeat(80).as_str()], 0).chars().count() <= SHOWN_MAX);
    }
}
