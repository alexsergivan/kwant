//! The Mac's own record of what a server ran here: time, server, bot, server's name, tool,
//! outcome, how long, and the call's id (the same as in the server's log). Never arguments,
//! results or command lines. Two files of 1 MB beside the app's log.

use crate::redact::Redacting;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "mac-share.log";
const OLD: &str = "mac-share.1.log";
const MAX_BYTES: u64 = 1024 * 1024;

pub struct Line<'a> {
    pub host: &'a str,
    pub bot: &'a str,
    pub server: &'a str,
    pub tool: &'a str,
    pub outcome: &'a str,
    pub millis: u128,
    pub call: &'a str,
}

/// A word a server sent, fit for one field of one line.
pub fn field(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(80).collect::<String>().replace('"', "'")
}

pub struct CallLog {
    dir: PathBuf,
    writing: Mutex<()>,
}

impl CallLog {
    pub fn new(data_dir: &Path) -> CallLog {
        CallLog { dir: data_dir.to_path_buf(), writing: Mutex::new(()) }
    }

    pub fn write(&self, line: &Line<'_>) {
        let text = format!(
            "{} server={} bot=\"{}\" name=\"{}\" tool=\"{}\" outcome={} ms={} call={}\n",
            chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ"),
            field(line.host),
            field(line.bot),
            field(line.server),
            field(line.tool),
            line.outcome,
            line.millis,
            field(line.call),
        );
        let _one = self.writing.lock().unwrap();
        let file = self.dir.join(FILE);
        if std::fs::metadata(&file).is_ok_and(|m| m.len() + text.len() as u64 > MAX_BYTES) {
            let _ = std::fs::rename(&file, self.dir.join(OLD));
        }
        let opened = std::fs::OpenOptions::new().create(true).append(true).open(&file);
        match opened {
            Ok(out) => {
                let _ = Redacting::new(out).write_all(text.as_bytes());
            }
            Err(e) => tracing::warn!(error = %e, "couldn't write the log of shared calls"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_a_call_with_what_a_server_sent_made_harmless_and_two_files_at_most() {
        let dir = tempfile::tempdir().unwrap();
        let log = CallLog::new(dir.path());
        let line = Line {
            host: "kwant.example.com",
            bot: "Ben\nfake=1 \"q\" kwnt_token=ks1.abcdefgh",
            server: "Echo",
            tool: "echo",
            outcome: "ok",
            millis: 12,
            call: "c1",
        };
        log.write(&line);
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.contains("tool=\"echo\" outcome=ok ms=12 call=c1"), "{text}");
        assert!(!text.contains("abcdefgh") && !text.contains("\"q\""), "{text}");
        std::fs::write(dir.path().join(FILE), vec![b'x'; MAX_BYTES as usize]).unwrap();
        log.write(&line);
        assert!(std::fs::metadata(dir.path().join(FILE)).unwrap().len() < 1000);
        assert_eq!(std::fs::metadata(dir.path().join(OLD)).unwrap().len(), MAX_BYTES);
    }
}
