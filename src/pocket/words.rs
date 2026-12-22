//! Guest names: 1-20 characters, trimmed, no links or control characters, and a small word
//! filter (plan section 8 rule 5). The filter is deliberately small and English-first: it stops
//! the obvious names on a big screen, the host removes the rest with one tap.

use unicode_normalization::UnicodeNormalization;

pub const NAME_MAX: usize = 20;

/// Why a name was refused, as the guest page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameError {
    Empty,
    TooLong,
    NotAllowed,
    /// A class quiz (pa11): more than two words, or an email or phone number shape.
    NotFirstName,
}

impl NameError {
    pub fn code(&self) -> &'static str {
        match self {
            NameError::Empty => "name_empty",
            NameError::TooLong => "name_too_long",
            NameError::NotAllowed => "name_not_allowed",
            NameError::NotFirstName => "name_first_only",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            NameError::Empty => "Type a name.",
            NameError::TooLong => "Names are at most 20 characters.",
            NameError::NotAllowed => "Pick another name.",
            NameError::NotFirstName => "First name or nickname only, please: no surname, email or phone number.",
        }
    }
}

/// Words refused anywhere in a name, even inside another word.
const ANYWHERE: &[&str] = &["fuck", "shit", "nigg", "fagg", "retard", "whore", "hitler", "rapist", "wanker", "bastard", "asshole"];
/// Words refused only as a whole word (they hide inside ordinary names otherwise: Dickens, Scunthorpe).
const WHOLE: &[&str] = &[
    "fag", "cunt", "cunts", "dick", "cock", "rape", "nazi", "twat", "slut", "spic", "kike", "chink", "pussy", "wank", "bitch", "porn", "sex", "penis",
    "anus", "tits", "boobs", "dildo", "nazis", "kkk",
];

/// The name as shown (NFC, trimmed, inner spaces collapsed) and its key ([`name_key`]) that
/// must be unique in a pocket.
pub fn clean_name(raw: &str) -> Result<(String, String), NameError> {
    let shown = shown_name(raw);
    if shown.is_empty() {
        return Err(NameError::Empty);
    }
    if shown.chars().count() > NAME_MAX {
        return Err(NameError::TooLong);
    }
    let key = key_of(&shown);
    if blocked(&key) {
        return Err(NameError::NotAllowed);
    }
    Ok((shown, key))
}

/// The key two names are the same person by: NFC, control and invisible characters dropped,
/// inner spaces collapsed and trimmed, then NFKC and lower case. So "Ａｎａ", "Ana\u{200B}",
/// "ANA" and " Ana " are all "ana". A pocket's name uniqueness ([`clean_name`]) and a made app's
/// `apart` pairs (pa12 SE8) both match names by it; no length or word check.
pub fn name_key(raw: &str) -> String {
    key_of(&shown_name(raw))
}

/// NFC, control and invisible characters dropped, inner spaces collapsed, trimmed.
fn shown_name(raw: &str) -> String {
    raw.nfc().filter(|c| !c.is_control() && !is_format(*c)).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The key of a name already shown by [`shown_name`]: NFKC, then lower case.
fn key_of(shown: &str) -> String {
    shown.nfkc().collect::<String>().to_lowercase()
}

/// Digits in a name from which it reads as a phone number (a nickname like "Kid2012" has 4).
const PHONE_DIGITS: usize = 6;

/// A class quiz's extra rule (pa11, plan rule 9) on a name [`clean_name`] already let through:
/// one or two words, no `@` (an email), and fewer than 6 digits (a phone number). It can't tell
/// a first name plus surname from a two-word nickname, so two words are fine; the page asks for a
/// first name or nickname, and the host removes the rest with one tap.
///
/// The name is NFKC-folded first, so full-width digits and the compatibility at signs (`＠`, the
/// small `﹫`) count as their plain forms, and a digit is any Unicode digit (Arabic-Indic,
/// Devanagari and the rest), not ASCII only (pa11 qa F2).
pub fn first_name_only(shown: &str) -> Result<(), NameError> {
    let folded: String = shown.nfkc().collect();
    let words = folded.split_whitespace().count();
    let digits = folded.chars().filter(|c| c.is_numeric()).count();
    if words > 2 || folded.contains('@') || digits >= PHONE_DIGITS {
        return Err(NameError::NotFirstName);
    }
    Ok(())
}

/// Short guest text other guests see (team names, later answers on a big screen): same filter.
pub fn blocked(text: &str) -> bool {
    let lower = text.nfkc().collect::<String>().to_lowercase();
    if lower.contains("://") || lower.contains("www.") || lower.contains("http") {
        return true;
    }
    let plain: String = lower.chars().map(unleet).collect();
    let squashed: String = plain.chars().filter(|c| c.is_alphanumeric()).collect();
    if ANYWHERE.iter().any(|w| squashed.contains(w)) {
        return true;
    }
    plain.split(|c: char| !c.is_alphanumeric()).any(|word| WHOLE.contains(&word)) || WHOLE.contains(&squashed.as_str())
}

/// Why a guest's free text (a Santa question, an answer, a wish list) was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextError {
    Empty,
    TooLong(usize),
    NotAllowed,
}

impl TextError {
    pub fn message(&self) -> String {
        match self {
            TextError::Empty => "Type something first.".into(),
            TextError::TooLong(max) => format!("That's too long: at most {max} characters."),
            TextError::NotAllowed => "Please use other words.".into(),
        }
    }
}

/// Free text other guests read: NFC, control and invisible characters dropped, spaces
/// collapsed, at most `max` characters (counted before links come out, so the 201st character
/// is refused even if it was part of a link), links removed, then the word filter.
pub fn clean_text(raw: &str, max: usize) -> Result<String, TextError> {
    let flat = flatten(raw);
    if flat.chars().count() > max {
        return Err(TextError::TooLong(max));
    }
    let kept = flat.split(' ').filter(|w| !is_link(w)).collect::<Vec<_>>().join(" ");
    if kept.is_empty() {
        return Err(TextError::Empty);
    }
    if blocked_text(&kept) {
        return Err(TextError::NotAllowed);
    }
    Ok(kept)
}

/// What [`clean_text`] reads before it drops links: NFC, control characters made spaces,
/// invisible characters dropped, spaces collapsed. A check that must see a link the way a guest
/// will ("evil\u{200b}.com" reads as "evil.com") checks this, not the raw text.
pub fn flatten(raw: &str) -> String {
    let flat: String = raw.nfc().map(|c| if c.is_control() { ' ' } else { c }).filter(|c| !is_format(*c)).collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The word filter for sentences: the same lists as [`blocked`], but checked word by word, so
/// "this hit song" isn't read as one squashed word. Dotted or leet spellings inside one word
/// ("s.h.1.t") are still caught.
pub fn blocked_text(text: &str) -> bool {
    let lower = text.nfkc().collect::<String>().to_lowercase();
    lower.split_whitespace().any(|word| {
        let plain: String = word.chars().map(unleet).collect();
        let squashed: String = plain.chars().filter(|c| c.is_alphanumeric()).collect();
        ANYWHERE.iter().any(|w| squashed.contains(w))
            || WHOLE.contains(&squashed.as_str())
            || plain.split(|c: char| !c.is_alphanumeric()).any(|part| WHOLE.contains(&part))
    })
}

/// Top-level domains a bare `name.tld` counts as a link with (with a `/` after it, any
/// alphabetic TLD does), so "e.g." or "size 8.5" stay.
const TLDS: &[&str] = &[
    "com", "net", "org", "io", "ly", "co", "uk", "de", "si", "me", "app", "shop", "info", "biz", "ru", "fr", "es", "it", "nl", "eu", "us", "ca",
    "au", "gg", "tv", "xyz", "link", "be", "ch", "at", "pl", "ua", "in", "jp", "cn", "br", "to", "dev", "ai", "gl", "page", "site", "store",
];

/// A word that is a link: has a scheme, starts with `www.`, or looks like `name.tld[/…]`.
pub fn is_link(word: &str) -> bool {
    let t = word.trim_matches(|c: char| "()[]{}<>\"'.,!?;:*".contains(c)).to_lowercase();
    if t.contains("://") || t.starts_with("www.") || t.starts_with("mailto:") || t.starts_with("tel:") {
        return true;
    }
    let (host, has_path) = match t.find(['/', '?', '#']) {
        Some(i) => (&t[..i], true),
        None => (t.as_str(), false),
    };
    let labels: Vec<&str> = host.split('.').collect();
    let Some(tld) = labels.last() else { return false };
    labels.len() >= 2
        && labels.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'))
        && tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic())
        && (has_path || TLDS.contains(tld))
}

fn unleet(c: char) -> char {
    match c {
        '0' => 'o',
        '1' | '!' | '|' => 'i',
        '3' => 'e',
        '4' | '@' => 'a',
        '5' | '$' => 's',
        '7' => 't',
        '8' => 'b',
        _ => c,
    }
}

/// Characters that draw as nothing, so two names that look the same stay the same: kwant's one
/// list of them ([`crate::drivers::is_format_char`]: Cf such as zero-width and direction marks and
/// the soft hyphen, variation selectors, the grapheme joiner, Hangul fillers, tags), plus the
/// braille blank U+2800. Shared so the lists can't drift apart again.
fn is_format(c: char) -> bool {
    crate::drivers::is_format_char(c) || c == '\u{2800}'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_quiz_takes_first_names_or_nicknames() {
        for ok in ["Mia", "Big Sam", "Zoë", "Leo B", "Kid2012", "J-P", "Ana-María"] {
            assert_eq!(first_name_only(ok), Ok(()), "{ok}");
        }
        for bad in ["Mia Rose Jones", "mia@school.org", "mia＠school", "07700 900123", "+447700900123", "Mia 0770090", "a b c"] {
            assert_eq!(first_name_only(bad), Err(NameError::NotFirstName), "{bad}");
        }
        assert_eq!(NameError::NotFirstName.code(), "name_first_only");
    }

    #[test]
    fn other_digits_and_at_signs_count_too() {
        // qa F2: full-width and Arabic-Indic phone numbers, the small at sign, a 3-word NBSP name
        for bad in ["０７７００９００１２３", "٠٧٧٠٠٩٠٠١٢٣", "०७७००९००१२", "mia﹫school.org", "Mia\u{A0}Rose\u{A0}Jones"] {
            assert_eq!(first_name_only(bad), Err(NameError::NotFirstName), "{bad}");
        }
        for ok in ["12345", "Kid２０１２", "Žofia", "李小龙", "Mary Ann"] {
            assert_eq!(first_name_only(ok), Ok(()), "{ok}");
        }
    }

    #[test]
    fn names() {
        assert_eq!(clean_name("  Mia   Rose ").unwrap(), ("Mia Rose".into(), "mia rose".into()));
        assert_eq!(clean_name("MIA").unwrap().1, clean_name("mia").unwrap().1);
        assert_eq!(clean_name("Mi\u{200b}a").unwrap().0, "Mia");
        assert_eq!(clean_name("   "), Err(NameError::Empty));
        assert_eq!(clean_name(""), Err(NameError::Empty));
        assert_eq!(clean_name(&"a".repeat(21)), Err(NameError::TooLong));
        assert!(clean_name(&"é".repeat(20)).is_ok(), "characters, not bytes");
        for bad in ["fuckface", "F.U.C.K", "sh1t", "big dick", "Nazi", "http://x.io", "www.spam", "you cunt"] {
            assert!(clean_name(bad).is_err(), "{bad}");
        }
        assert_eq!(clean_name("a\u{0}b").unwrap().0, "ab");
        for ok in ["Dickens", "Scunthorpe", "Cockburn", "Jonas", "Priya", "Team Sexton", "Analyst"] {
            assert!(clean_name(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn a_name_key_folds_width_invisibles_spaces_case_and_accents() {
        // pa12 SE8: full-width, a zero-width space, a doubled inner space, case, NFC vs NFD
        assert_eq!(name_key("Ana"), "ana");
        for same in ["Ａｎａ", "Ana\u{200B}", "A\u{200B}na", "\u{FEFF}Ana\u{200D}", "ANA", "aNa", "  Ana  ", "Ana\u{0}", "\u{00AD}Ana"] {
            assert_eq!(name_key(same), "ana", "{same:?}");
        }
        assert_eq!(name_key("Mia  Rose"), name_key("Mia Rose"));
        assert_eq!(name_key("Mia\u{3000}Rose"), "mia rose", "an ideographic space is a space");
        assert_eq!(name_key("Ｍｉａ　Ｒｏｓｅ"), "mia rose");
        assert_eq!(name_key("Jos\u{E9}"), name_key("Jose\u{301}"), "NFC and NFD José are one name");
        assert_eq!(name_key("JOSÉ"), "josé");
        // Accents and other letters still tell names apart
        assert_ne!(name_key("José"), name_key("Jose"));
        assert_ne!(name_key("Ana"), name_key("Anna"));
        assert_ne!(name_key("Mia Rose"), name_key("MiaRose"));
        assert_eq!(name_key("\u{200B} \u{FEFF}"), "", "only invisibles is no name");
    }

    /// Rigel's list (pa12 apart-name-fold qa): characters that draw as nothing but the old list kept.
    const MORE_INVISIBLES: &[char] = &[
        '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{061C}', '\u{180E}', '\u{034F}', '\u{FE00}', '\u{FE0F}', '\u{3164}', '\u{FFA0}',
        '\u{115F}', '\u{1160}', '\u{2800}', '\u{E0000}', '\u{E0001}', '\u{E0041}', '\u{E007F}',
    ];

    #[test]
    fn more_invisible_characters_make_no_second_ana() {
        // name-key-more-invisibles test 1: appended, inserted and leading, each is still "ana"
        for c in MORE_INVISIBLES {
            for same in [format!("Ana{c}"), format!("A{c}na"), format!("{c}Ana"), format!("An{c}{c}a")] {
                assert_eq!(name_key(&same), name_key("Ana"), "{same:?}");
                assert_eq!(clean_name(&same).unwrap(), ("Ana".to_string(), "ana".to_string()), "{same:?}");
            }
        }
        let all: String = MORE_INVISIBLES.iter().collect();
        assert_eq!(name_key(&format!("A{all}na")), "ana");
    }

    #[test]
    fn a_name_of_only_fillers_or_braille_blanks_is_empty() {
        // name-key-more-invisibles test 2: refused like "" and "   " are
        for blank in ["\u{3164}", "\u{2800}", "\u{FFA0}", "\u{115F}\u{1160}", "\u{2800}\u{2800}\u{2800}", " \u{3164} \u{2800} ", "\u{2066}\u{3164}\u{2069}"] {
            assert_eq!(clean_name(blank), Err(NameError::Empty), "{blank:?}");
            assert_eq!(name_key(blank), "", "{blank:?}");
        }
    }

    #[test]
    fn more_invisibles_still_tell_names_apart() {
        // name-key-more-invisibles test 3: real letters and accents still differ, an emoji still joins
        assert_ne!(name_key("Ana"), name_key("Anna"));
        assert_ne!(name_key("Ana\u{2800}"), name_key("Anna"));
        assert_ne!(name_key("José"), name_key("Jose"));
        assert_ne!(name_key("Jos\u{E9}\u{3164}"), name_key("Jose"));
        let (shown, key) = clean_name("Ana \u{2764}\u{FE0F}").unwrap();
        assert!(!shown.is_empty() && shown.starts_with("Ana "), "{shown:?}");
        assert_ne!(key, name_key("Ana"), "the heart still tells this name apart");
        assert_eq!(key, name_key(&shown));
    }

    #[test]
    fn clean_names_key_is_name_key() {
        for raw in ["Ａｎａ", " Mi\u{200b}a  Rose ", "José", "Jose\u{301}", "ＭＩＡ", "Žofia", "李小龙", "Kid２０１２"] {
            let (shown, key) = clean_name(raw).unwrap();
            assert_eq!(key, name_key(raw), "{raw:?}");
            assert_eq!(key, name_key(&shown), "{raw:?}: the shown name keys the same");
        }
    }

    #[test]
    fn free_text_drops_links_and_counts_characters() {
        assert_eq!(clean_text("  Shoe   size?\n", 200).unwrap(), "Shoe size?");
        assert_eq!(clean_text("see https://evil.example/x and www.spam.io or amazon.com/dp/1 bit.ly/x shop.si ok", 200).unwrap(), "see and or ok");
        assert_eq!(clean_text("(https://x.io/a), fine", 200).unwrap(), "fine");
        for keep in ["e.g. socks", "size 8.5", "i.e. warm", "Mr. Smith", "3.14"] {
            assert_eq!(clean_text(keep, 200).unwrap(), keep, "{keep}");
        }
        assert_eq!(clean_text(&"é".repeat(200), 200).unwrap().chars().count(), 200);
        assert_eq!(clean_text(&"é".repeat(201), 200), Err(TextError::TooLong(200)));
        assert_eq!(clean_text("https://only.link", 200), Err(TextError::Empty));
        assert_eq!(clean_text("   ", 200), Err(TextError::Empty));
        assert_eq!(clean_text("you are a fuckwit", 200), Err(TextError::NotAllowed));
        assert_eq!(clean_text("Do you like cocktails?", 200).unwrap(), "Do you like cocktails?");
        assert_eq!(clean_text("a\u{200b}b\u{0}c", 200).unwrap(), "ab c");
        assert_eq!(clean_text("This hit song", 200).unwrap(), "This hit song");
        for bad in ["sh1t gift", "s.h.i.t", "big dick energy", "F.U.C.K off"] {
            assert_eq!(clean_text(bad, 200), Err(TextError::NotAllowed), "{bad}");
        }
    }
}
