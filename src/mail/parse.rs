//! A raw mail (RFC 5322 bytes from IMAP) to the [`Mail`] the safety rules read. Header values
//! are kept as written (unfolded), so the From check sees the same header any other reader
//! would; the DMARC result is read only from a server we trust.

use super::auth_results::trusted_dmarc;
use super::html::html_to_text;
use super::safety::{clean_line, parse_addresses, Mail};
use mail_parser::{Message, MessageParser, MessagePart, PartKind};
use std::borrow::Cow;

/// Most header fields read from one mail; a mail with more is read up to here.
const MAX_HEADERS: usize = 500;

#[derive(Clone, Debug, Default)]
pub struct Parsed {
    pub mail: Mail,
    /// Every address it was sent to: To, Cc, Delivered-To and X-Original-To, lowercase.
    pub recipients: Vec<String>,
    pub message_id: Option<String>,
    /// The Message-IDs it answers (In-Reply-To and References), without angle brackets.
    pub refers_to: Vec<String>,
}

fn unfold(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut lines = v.split('\n');
    if let Some(first) = lines.next() {
        out.push_str(first.trim_end_matches('\r'));
    }
    for l in lines {
        let l = l.trim_end_matches('\r');
        if l.starts_with([' ', '\t']) {
            out.push(' ');
            out.push_str(l.trim_start());
        } else if !l.is_empty() {
            out.push(' ');
            out.push_str(l);
        }
    }
    out.trim().to_string()
}

/// The parser every mail goes through. It skips fields once a mail's headers pass a size or a
/// number of values, but a second From down there must still be seen, so those limits are off
/// (whoever fetches a mail limits its size). Its limits on depth and parts stay on.
pub(crate) fn parser() -> MessageParser {
    MessageParser::default()
        .max_header_size(usize::MAX)
        .max_header_values(usize::MAX)
}

/// The text of each part of the body that is `html` (or plain text). The parser leaves out a
/// part with a file name; directly inside a multipart/alternative it is a version of the body
/// all the same.
pub(crate) fn body_texts<'m>(m: &'m Message<'_>, html: bool) -> impl Iterator<Item = Cow<'m, str>> {
    let root = m.root_part().message().id();
    let version = |p: &MessagePart<'m>| {
        p.parent()
            .is_some_and(|up| up.is_content_type("multipart", "alternative"))
    };
    m.parts()
        .filter(move |p| match p.kind() {
            PartKind::Html if html => p.in_html_body() || version(p),
            PartKind::Text if !html => {
                p.in_text_body() || (version(p) && p.is_content_type("text", "plain"))
            }
            _ => false,
        })
        .filter(move |p| p.message().id() == root)
        .filter_map(|p| p.text())
}

/// Known names a sender could disguise with whitespace inside or a colon in front.
const NAMES: [&str; 14] = [
    "authentication-results",
    "auto-submitted",
    "cc",
    "content-type",
    "date",
    "delivered-to",
    "from",
    "in-reply-to",
    "list-id",
    "list-unsubscribe",
    "message-id",
    "references",
    "return-path",
    "to",
];

/// A field's name in lowercase. `Fr om:` and `:From:` are read as `from`: some readers see a
/// From there, so a mail that has one beside its real From counts as having two.
pub(crate) fn field_name(name: &str) -> String {
    let name = name.trim_start_matches(|c: char| c == ':' || c.is_ascii_whitespace());
    let lower = name.to_ascii_lowercase();
    let squeezed: String = lower.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if NAMES.contains(&squeezed.as_str()) {
        squeezed
    } else {
        lower
    }
}

fn ids(v: &str) -> Vec<String> {
    v.split(|c: char| c.is_whitespace() || c == ',')
        .map(|t| {
            t.trim_matches(|c| c == '<' || c == '>')
                .to_ascii_lowercase()
        })
        .filter(|t| !t.is_empty() && t.contains('@') && t.len() <= 250)
        .collect()
}

/// Reads one mail. `trusted` names the authserv-ids whose Authentication-Results count.
pub fn parse(bytes: &[u8], trusted: &[String]) -> Option<Parsed> {
    let Some(m) = parser().parse(bytes) else {
        // A scrap of one line without its line break is a mail from nobody, not an unreadable one
        let scrap = bytes.rsplit(|b| *b == b'\n').next().unwrap_or_default();
        let blank = scrap.iter().all(|b| *b == b':' || b.is_ascii_whitespace());
        return (!blank).then(Parsed::default);
    };
    let mut headers: Vec<(String, String)> = Vec::new();
    for h in m.headers().iter().take(MAX_HEADERS) {
        let value = unfold(&String::from_utf8_lossy(h.raw_value()));
        headers.push((field_name(h.name().as_str()), value));
    }
    let mut text = String::new();
    let mut html: Option<String> = None;
    for t in body_texts(&m, false) {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&t);
    }
    for h in body_texts(&m, true) {
        html.get_or_insert_with(String::new).push_str(&h);
    }
    if text.trim().is_empty() {
        if let Some(h) = &html {
            text = html_to_text(h);
        }
    }
    let first = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    };
    let from = first("from").and_then(|f| {
        let a = parse_addresses(&f);
        (a.len() == 1).then(|| a[0].clone())
    });
    let mail_from = first("return-path").map(|r| {
        r.trim()
            .trim_start_matches('<')
            .trim_end_matches('>')
            .trim()
            .to_string()
    });
    let mut recipients: Vec<String> = Vec::new();
    for (n, v) in &headers {
        if matches!(n.as_str(), "to" | "cc" | "delivered-to" | "x-original-to") {
            for a in parse_addresses(v) {
                if !recipients.contains(&a) {
                    recipients.push(a);
                }
            }
        }
    }
    let mut refers_to: Vec<String> = Vec::new();
    for (n, v) in &headers {
        if n == "in-reply-to" || n == "references" {
            refers_to.extend(ids(v));
        }
    }
    let message_id = first("message-id").and_then(|v| ids(&v).into_iter().next());
    let mut mail = Mail {
        headers,
        from,
        mail_from,
        dmarc: None,
        subject: clean_line(m.subject().unwrap_or("")),
        text,
        html,
    };
    mail.dmarc = trusted_dmarc(&mail, trusted);
    Some(Parsed {
        mail,
        recipients,
        message_id,
        refers_to,
    })
}

#[cfg(test)]
mod tests {
    use super::super::safety::single_from;
    use super::*;

    const GOOGLE: &str = "mx.google.com";

    fn raw(extra: &str, body: &str) -> Vec<u8> {
        format!(
            "Return-Path: <owner@example.org>\r\nDelivered-To: bots+kwant-drafter-k7q2m@example.com\r\n\
             Authentication-Results: mx.google.com;\r\n       dmarc=pass (p=REJECT sp=REJECT dis=NONE) header.from=example.org\r\n\
             From: Owner <owner@example.org>\r\nTo: Drafter <bots+kwant-drafter-k7q2m@example.com>\r\n\
             Subject: =?UTF-8?Q?Re:_Which_day=3F?=\r\nMessage-ID: <abc@mail.example.org>\r\n\
             In-Reply-To: <q_1.x@kwant>\r\n{extra}\r\n{body}"
        )
        .into_bytes()
    }

    #[test]
    fn reads_headers_recipients_and_a_trusted_dmarc_result() {
        let p = parse(
            &raw("Content-Type: text/plain; charset=utf-8\r\n", "2\r\n"),
            &[GOOGLE.into()],
        )
        .unwrap();
        assert_eq!(p.mail.from.as_deref(), Some("owner@example.org"));
        assert_eq!(p.mail.mail_from.as_deref(), Some("owner@example.org"));
        assert_eq!(p.mail.subject, "Re: Which day?");
        assert_eq!(p.mail.text.trim(), "2");
        assert_eq!(p.mail.header("from"), "Owner <owner@example.org>");
        assert_eq!(
            p.recipients,
            vec!["bots+kwant-drafter-k7q2m@example.com".to_string()]
        );
        assert_eq!(p.message_id.as_deref(), Some("abc@mail.example.org"));
        assert_eq!(p.refers_to, vec!["q_1.x@kwant".to_string()]);
        let d = p.mail.dmarc.unwrap();
        assert_eq!((d.result.as_str(), d.aligned), ("pass", true));
        // No trusted server: no result at all
        assert_eq!(
            parse(&raw("", "2"), &["mx.example.net".into()])
                .unwrap()
                .mail
                .dmarc,
            None
        );
    }

    #[test]
    fn an_html_only_mail_gets_text_and_keeps_its_html() {
        let p = parse(
            &raw(
                "Content-Type: text/html; charset=utf-8\r\n",
                "<p>Your code is <b>482913</b></p>",
            ),
            &[],
        )
        .unwrap();
        assert_eq!(p.mail.text, "Your code is 482913");
        assert!(p.mail.html.unwrap().contains("<b>482913</b>"));
    }

    #[test]
    fn a_subject_with_line_breaks_or_escapes_is_one_plain_line() {
        let p = parse(
            b"From: a@b.com\r\nSubject: =?UTF-8?Q?Hi=0D=0ABcc:_x=1B[31m?=\r\n\r\nx",
            &[],
        )
        .unwrap();
        assert!(
            !p.mail.subject.chars().any(char::is_control),
            "{:?}",
            p.mail.subject
        );
    }

    #[test]
    fn two_from_addresses_leave_the_field_empty_and_the_header_as_written() {
        let p = parse(b"From: a@b.com, c@d.com\r\n\r\nx", &[]).unwrap();
        assert_eq!(p.mail.from, None);
        assert_eq!(p.mail.header("from"), "a@b.com, c@d.com");
    }

    /// Every way to put a second From in a mail that some reader would see: it always counts.
    #[test]
    fn a_second_from_is_seen_however_it_is_written() {
        let evil = "evil@example.net";
        for line in [
            format!("From: {evil}"),
            format!("FROM : {evil}"),
            format!("Fr om: {evil}"),
            format!(":From: {evil}"),
            format!("From\t: {evil}"),
            format!("From:\r\n\t{evil}"),
        ] {
            for raw in [
                format!("Subject: x\r\n{line}\r\nFrom: owner@example.org\r\n\r\nhi"),
                format!("From: owner@example.org\r\nX-A: 1\r\nnot a field\r\n{line}\r\n\r\nhi"),
            ] {
                let p = parse(raw.as_bytes(), &[]).unwrap();
                assert!(
                    p.mail.header("from").contains(evil),
                    "{raw:?}: {:?}",
                    p.mail.headers
                );
                assert!(!single_from(&p.mail).ok, "{raw:?}");
            }
        }
    }

    #[test]
    fn a_very_long_header_does_not_hide_a_second_from() {
        let pad = "x".repeat(1100 * 1024);
        let raw =
            format!("From: owner@example.org\r\nX-Pad: {pad}\r\nFrom: evil@example.net\r\n\r\nhi");
        let p = parse(raw.as_bytes(), &[]).unwrap();
        assert_eq!(p.mail.header_all("from").len(), 2);
        assert!(!single_from(&p.mail).ok);
    }

    #[test]
    fn a_disguised_or_lower_dmarc_result_never_beats_ours() {
        for name in [
            "Authentication-Results",
            "Authentication -Results",
            ":Authentication-Results",
        ] {
            let raw = format!(
                "Authentication-Results: mx.google.com; dmarc=fail header.from=example.org\r\n\
                 {name}: mx.google.com; dmarc=pass header.from=example.org\r\n\
                 From: owner@example.org\r\n\r\nhi"
            );
            let d = parse(raw.as_bytes(), &[GOOGLE.into()])
                .unwrap()
                .mail
                .dmarc
                .unwrap();
            assert_eq!((d.result.as_str(), d.aligned), ("fail", false), "{name}");
        }
    }

    /// The parser reads mail in blocks of 16 to 64 bytes; no offset may move a field's edges.
    #[test]
    fn every_offset_gives_the_same_fields() {
        for n in 0..=130 {
            let pad = "p".repeat(n);
            let raw = format!(
                "X-Pad: {pad}\r\nFrom: Owner <owner@example.org>\r\nTo: a@example.com,\r\n b@example.com\r\n\
                 Subject: =?UTF-8?B?U8Ohbg==?= {pad}\r\nMessage-ID: <{pad}1@example.org>\r\n\
                 Content-Type: multipart/mixed; boundary=\"b{pad}\"\r\n\r\n--b{pad}\r\n\
                 Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n\
                 {pad}=C3=A1 code 482913\r\n--b{pad}--\r\n"
            );
            let p = parse(raw.as_bytes(), &[]).unwrap();
            assert_eq!(p.mail.header("x-pad"), pad);
            assert_eq!(p.mail.from.as_deref(), Some("owner@example.org"), "{n}");
            assert_eq!(p.recipients, ["a@example.com", "b@example.com"], "{n}");
            assert_eq!(p.mail.subject, format!("Sán {pad}").trim(), "{n}");
            assert_eq!(p.message_id, Some(format!("{pad}1@example.org")), "{n}");
            assert_eq!(p.mail.text.trim(), format!("{pad}á code 482913"), "{n}");
        }
    }

    #[test]
    fn a_forwarded_mail_and_attached_files_are_not_the_text() {
        let raw = "From: owner@example.org\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n\
                   --b\r\nContent-Type: text/plain\r\n\r\nsee below\r\n\
                   --b\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=a.txt\r\n\r\ncode 111111\r\n\
                   --b\r\nContent-Type: message/rfc822\r\n\r\nFrom: evil@example.net\r\nSubject: inner\r\n\r\ncode 222222\r\n\
                   --b--\r\n";
        let p = parse(raw.as_bytes(), &[]).unwrap();
        assert_eq!(p.mail.text.trim(), "see below");
        assert_eq!(p.mail.header("from"), "owner@example.org");
        assert_eq!(p.mail.subject, "");
    }

    #[test]
    fn broken_mail_is_read_as_far_as_it_goes_and_never_panics() {
        assert!(parse(b"", &[]).is_none());
        let whole = raw("Content-Type: multipart/alternative; boundary=b\r\n", "--b\r\nContent-Type: text/html; charset=nope\r\nContent-Transfer-Encoding: base64\r\n\r\nPGI+!!=\r\n--b--");
        for cut in 0..whole.len() {
            let _ = parse(&whole[..cut], &[GOOGLE.into()]);
        }
        let mut deep = String::from("From: owner@example.org\r\n");
        for i in 0..500 {
            deep.push_str(&format!(
                "Content-Type: multipart/mixed; boundary=b{i}\r\n\r\n--b{i}\r\n"
            ));
        }
        let p = parse(deep.as_bytes(), &[]).unwrap();
        assert_eq!(p.mail.from.as_deref(), Some("owner@example.org"));
    }

    /// `Z` is how many programs write UTC. The line after such a date is a field like any other.
    #[test]
    fn a_line_after_a_short_zone_date_is_not_hidden() {
        for zone in ["Z", "A", "+02m"] {
            let raw = |line: &str| {
                format!(
                    "Authentication-Results: mx.google.com; dmarc=pass header.from=example.org\r\n\
                     From: owner@example.org\r\nDate: Tue, 8 Sep 2026 10:00:00 {zone}\r\n{line}\r\n\r\nhi"
                )
            };
            for line in ["From: evil@example.net", ":From: evil@example.net"] {
                let p = parse(raw(line).as_bytes(), &[GOOGLE.into()]).unwrap();
                assert_eq!(p.mail.header_all("from").len(), 2, "{zone} {line}");
                assert!(!single_from(&p.mail).ok, "{zone} {line}");
            }
            let p = parse(raw("Message-ID: <a@example.org>").as_bytes(), &[]).unwrap();
            assert_eq!(p.message_id.as_deref(), Some("a@example.org"), "{zone}");
        }
    }

    #[test]
    fn a_named_part_inside_an_alternative_is_still_the_body() {
        let raw = "From: owner@example.org\r\nContent-Type: multipart/alternative; boundary=b\r\n\r\n\
                   --b\r\nContent-Type: text/plain; name=a.txt\r\nContent-Disposition: attachment; filename=a.txt\r\n\r\nplain 1\r\n\
                   --b\r\nContent-Type: text/html; name=a.html\r\nContent-Disposition: attachment; filename=a.html\r\n\r\n<p>html 2</p>\r\n\
                   --b--\r\n";
        let p = parse(raw.as_bytes(), &[]).unwrap();
        assert_eq!(p.mail.text.trim(), "plain 1");
        assert!(p.mail.html.unwrap().contains("html 2"));
    }
}
