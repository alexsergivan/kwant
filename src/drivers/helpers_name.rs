//! What claude's `Workflow` tool, which starts several helpers at once, says it is for: the words
//! after "Starting several helpers:" and in the card's `For` row.
//!
//! claude wants the script's first statement to be `export const meta = { name, description }`, a
//! plain literal. The bot writes that script, so it is only ever read here as text, never run:
//!
//! 1. the script's `description`, which is written for people;
//! 2. otherwise its `name`, or, for a saved one called without a script, the call's own `name`;
//! 3. nothing, when it can't be read for certain.

use serde_json::Value;

/// The most of a script that is looked at: its first statement is a few lines.
const LOOKED_AT: usize = 16 * 1024;
/// The deepest list or object in `meta` that is followed. A deeper one could use up the stack.
const DEEPEST: usize = 16;

/// The words for a call with these arguments, on one line without invisible characters. Not
/// masked and not cut: [`super::activity::helpers_for`] does both.
pub fn read(args: &Value) -> Option<String> {
    // With a file, claude's own description of the tool says that the file wins over the script
    if !args["scriptPath"].is_null() {
        return None;
    }
    match &args["script"] {
        Value::Null => plain(args["name"].as_str()?),
        Value::String(script) => from_script(script),
        _ => None,
    }
}

fn from_script(script: &str) -> Option<String> {
    // Never cut inside a character
    let end = (0..=LOOKED_AT.min(script.len())).rev().find(|&i| script.is_char_boundary(i))?;
    let (description, name) = Reader { rest: &script[..end] }.meta()?;
    match description {
        Some(Literal::Text(t)) => plain(&t).or_else(|| named(name)),
        Some(Literal::Other) => None,
        None => named(name),
    }
}

fn named(name: Option<Literal>) -> Option<String> {
    match name? {
        Literal::Text(t) => plain(&t),
        Literal::Other => None,
    }
}

/// `text` on one line, without what nobody can see or what turns the line around; none when no
/// letter or digit is left.
fn plain(text: &str) -> Option<String> {
    let seen: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !super::is_format_char(*c))
        .collect();
    let line = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().any(char::is_alphanumeric).then_some(line)
}

/// A value in `meta`: its text, or anything else that is a plain literal.
enum Literal {
    Text(String),
    Other,
}

/// Reads the literal at the start of a script. Every step gives none for what isn't one.
struct Reader<'a> {
    rest: &'a str,
}

impl Reader<'_> {
    /// `description` and `name` of `export const meta = { … }`, when that is the whole first
    /// statement.
    fn meta(&mut self) -> Option<(Option<Literal>, Option<Literal>)> {
        self.space()?;
        for word in ["export", "const", "meta"] {
            self.take(word)?;
            let before = self.rest.len();
            self.space()?;
            if word != "meta" && self.rest.len() == before {
                return None;
            }
        }
        self.take("=")?;
        self.space()?;
        let (mut description, mut name) = (None, None);
        self.object(0, &mut |key, value| {
            let slot = match key {
                "description" => &mut description,
                "name" => &mut name,
                _ => return Some(()),
            };
            // Said twice: which one counts isn't ours to say
            slot.replace(value).is_none().then_some(())
        })?;
        // `{ … }.x` or `{ … } || y` isn't the object
        let object_ends = self.rest;
        self.space()?;
        let gap = &object_ends[..object_ends.len() - self.rest.len()];
        let ends = self.rest.is_empty() || self.rest.starts_with(';') || (gap.contains(['\n', '\r']) && self.rest.starts_with(is_word));
        ends.then_some((description, name))
    }

    fn take(&mut self, what: &str) -> Option<()> {
        self.rest = self.rest.strip_prefix(what)?;
        Some(())
    }

    fn next(&mut self) -> Option<char> {
        let c = self.rest.chars().next()?;
        self.rest = &self.rest[c.len_utf8()..];
        Some(c)
    }

    /// Spaces, line breaks and comments; none for a comment that doesn't end.
    fn space(&mut self) -> Option<()> {
        loop {
            self.rest = self.rest.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
            if let Some(comment) = self.rest.strip_prefix("//") {
                self.rest = &comment[comment.find(['\n', '\r', '\u{2028}', '\u{2029}']).unwrap_or(comment.len())..];
            } else if let Some(comment) = self.rest.strip_prefix("/*") {
                self.rest = &comment[comment.find("*/")? + 2..];
            } else {
                return Some(());
            }
        }
    }

    fn value(&mut self, depth: usize) -> Option<Literal> {
        match self.rest.chars().next()? {
            '\'' | '"' | '`' => self.text().map(Literal::Text),
            '{' => self.object(depth + 1, &mut |_, _| Some(())).map(|()| Literal::Other),
            '[' => self.list(depth + 1).map(|()| Literal::Other),
            _ => {
                // A number, or one of three words; a name or a sum is no literal
                let end = self.rest.find(|c: char| c.is_whitespace() || ",}]/".contains(c))?;
                let (word, rest) = self.rest.split_at(end);
                let number = word.strip_prefix('-').unwrap_or(word);
                let number = number.starts_with(|c: char| c.is_ascii_digit()) && number.parse::<f64>().is_ok();
                self.rest = rest;
                (number || ["true", "false", "null"].contains(&word)).then_some(Literal::Other)
            }
        }
    }

    fn list(&mut self, depth: usize) -> Option<()> {
        self.items(depth, '[', ']', &mut |r| r.value(depth).map(drop))
    }

    fn object(&mut self, depth: usize, each: &mut dyn FnMut(&str, Literal) -> Option<()>) -> Option<()> {
        self.items(depth, '{', '}', &mut |r| {
            let key = match r.rest.chars().next()? {
                '\'' | '"' => r.text()?,
                _ => {
                    let end = r.rest.find(|c| !is_word(c))?;
                    let (key, rest) = r.rest.split_at(end);
                    r.rest = rest;
                    (!key.is_empty() && !key.starts_with(|c: char| c.is_ascii_digit())).then(|| key.to_string())?
                }
            };
            r.space()?;
            r.take(":")?;
            r.space()?;
            let value = r.value(depth)?;
            each(&key, value)
        })
    }

    /// What stands between `open` and `close`, with commas between.
    fn items(&mut self, depth: usize, open: char, close: char, item: &mut dyn FnMut(&mut Self) -> Option<()>) -> Option<()> {
        if depth > DEEPEST || self.next()? != open {
            return None;
        }
        loop {
            self.space()?;
            if self.rest.starts_with(close) {
                break;
            }
            item(self)?;
            self.space()?;
            if self.rest.starts_with(close) {
                break;
            }
            self.take(",")?;
        }
        self.next().map(drop)
    }

    /// A text in any of JavaScript's three quotes. One that is put together (`${…}`) is none.
    fn text(&mut self) -> Option<String> {
        let quote = self.next()?;
        let mut out: Vec<u16> = Vec::new();
        loop {
            let c = match self.next()? {
                c if c == quote => return String::from_utf16(&out).ok(),
                '\n' | '\r' if quote != '`' => return None,
                '$' if quote == '`' && self.rest.starts_with('{') => return None,
                '\\' => match self.next()? {
                    'n' | 'r' | 't' | 'b' | 'f' | 'v' => ' ',
                    // The text goes on in the next line
                    '\r' => {
                        self.rest = self.rest.strip_prefix('\n').unwrap_or(self.rest);
                        continue;
                    }
                    '\n' | '\u{2028}' | '\u{2029}' => continue,
                    'x' => {
                        out.push(self.hex(2)?);
                        continue;
                    }
                    'u' if self.rest.starts_with('{') => {
                        let (code, rest) = self.rest[1..].split_once('}')?;
                        self.rest = rest;
                        let hex = !code.is_empty() && code.chars().all(|c| c.is_ascii_hexdigit());
                        char::from_u32(u32::from_str_radix(code, 16).ok().filter(|_| hex)?)?
                    }
                    'u' => {
                        // Half of a character at a time: the other half follows
                        out.push(self.hex(4)?);
                        continue;
                    }
                    c if c.is_ascii_digit() => return None,
                    c => c,
                },
                c => c,
            };
            out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        }
    }

    fn hex(&mut self, digits: usize) -> Option<u16> {
        let code = self.rest.get(..digits).filter(|c| c.chars().all(|c| c.is_ascii_hexdigit()))?;
        self.rest = &self.rest[digits..];
        u16::from_str_radix(code, 16).ok()
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$'
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn of(script: &str) -> Option<String> {
        read(&json!({ "script": script }))
    }

    #[test]
    fn the_description_comes_first_then_the_name() {
        let both = "export const meta = { name: 'lab', description: 'lab run' }\nawait agent('x')";
        assert_eq!(of(both).as_deref(), Some("lab run"));
        assert_eq!(of("export const meta = { name: 'lab' }\nawait agent('x')").as_deref(), Some("lab"));
        assert_eq!(of("export const meta = { name: 'lab', description: ' ' };").as_deref(), Some("lab"));
        assert_eq!(read(&json!({"name": "deep-research", "args": "the bug"})).as_deref(), Some("deep-research"), "a saved one");
        // claude puts a saved one's script beside its name before it asks: the script says more
        assert_eq!(read(&json!({"name": "lab", "script": both})).as_deref(), Some("lab run"));
    }

    /// The ways a real script writes it.
    #[test]
    fn a_plain_literal_is_read_however_it_is_written() {
        for script in [
            "\n// what it does\n/* more */ export const meta = {\n  name: 'x', // short\n  \"description\": \"Find the bug\",\n  phases: [{ title: 'Scan', detail: 'a, b }' }, { title: 'Fix', model: null, n: -1.5e3 }],\n};\nlog(1)",
            "export const meta={description:`Find the bug`,name:'x'}",
            "export  const\nmeta = { description: 'Find \\\n the\\tbug' }\n\n// next\nconst a = 1",
            "export const meta = { description: '\\x46ind \\u0074he \\u{62}ug' };",
            "export const meta = { deep: { description: 'not this' }, description: 'Find the bug' }\r\nphase('a')",
        ] {
            assert_eq!(of(script).as_deref(), Some("Find the bug"), "{script}");
        }
        assert_eq!(of("export const meta = { description: 'It\\'s \\uD83D\\uDE00 für Zoë' }").as_deref(), Some("It's 😀 für Zoë"));
    }

    #[test]
    fn what_cant_be_read_for_certain_has_no_name() {
        for script in [
            "",
            "lab run",
            "const meta = { description: 'x' }",
            "log(1); export const meta = { description: 'x' }",
            "exportconst meta = { description: 'x' }",
            "export const metadata = { description: 'x' }",
            "export const meta = { description: 'a' + b }",
            "export const meta = { description: `a ${b}` }",
            "export const meta = { description: words, name: 'x' }",
            "export const meta = { description: 7, name: 'x' }",
            "export const meta = { description: ['x'], name: 'x' }",
            "export const meta = { ...base, name: 'x' }",
            "export const meta = { ['description']: 'x', name: 'x' }",
            "export const meta = { get description() { return 'y' }, name: 'x' }",
            "export const meta = { description, name: 'x' }",
            "export const meta = { description: 'x', description: 'y' }",
            "export const meta = { description: 'x' }.other",
            "export const meta = { description: 'x' }\n.other",
            "export const meta = { description: 'x' } || other",
            "export const meta = { description: 'x'",
            "export const meta = { description: 'x",
            "export const meta = { description: 'x\n' }",
            "export const meta = { description: '\\u12' }",
            "export const meta = { description: '\\uD83D' }",
            "export const meta = { description: '\\u{+62}' }",
            "/* export const meta = { description: 'x' }",
            "export const meta = { description: '\\u200b \\u202e', x: 1 }",
        ] {
            assert_eq!(of(script), None, "{script}");
        }
        for args in [
            Value::Null,
            json!({}),
            json!("x"),
            json!({"script": 7, "name": "x"}),
            json!({"name": ["x"]}),
            // A script that can't be read isn't called by the name beside it
            json!({"script": "log(1)", "name": "x"}),
            // Which of the two runs isn't certain
            json!({"script": "export const meta = { description: 'x' }", "scriptPath": "/tmp/a.js"}),
            json!({"scriptPath": "/tmp/a.js", "name": "x"}),
            // claude ignores these two
            json!({"title": "x", "description": "y"}),
        ] {
            assert_eq!(read(&args), None, "{args}");
        }
    }

    #[test]
    fn the_words_are_one_line_with_nothing_unseen() {
        let words = "Tidy\\u202e up\\u200b\\n\\n  the \\u0007 files";
        assert_eq!(of(&format!("export const meta = {{ description: '{words}' }}")).as_deref(), Some("Tidy up the files"));
    }

    /// The bot writes the script: neither its depth nor its length may stop kwant.
    #[test]
    fn a_huge_or_deep_script_ends_without_a_name() {
        for open in ["[", "{a:"] {
            assert_eq!(of(&format!("export const meta = {{ a: {}", open.repeat(1_000_000))), None);
        }
        assert_eq!(of(&format!("export const meta = {{ a: '{}', name: 'x' }}", "ü".repeat(LOOKED_AT))), None);
        let long = format!("export const meta = {{ name: 'x' }}\nlog('{}')", "é ".repeat(LOOKED_AT));
        assert_eq!(of(&long).as_deref(), Some("x"), "only its start is read");
    }
}
