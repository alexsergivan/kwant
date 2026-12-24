//! What this thread logs while a test captures it. One global subscriber for the whole binary, not
//! `tracing::subscriber::set_default` per test: a line first reached by another test's thread would
//! be cached as "never" and the capturing test would miss its own (see `transcribe_test.rs`).

use std::cell::RefCell;
use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};

thread_local! {
    static CAPTURE: RefCell<Option<Arc<Mutex<Vec<u8>>>>> = const { RefCell::new(None) };
}

/// Call it in the binary's setup, before any test can reach a server log line.
pub fn install() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        use tracing_subscriber::prelude::*;
        let capturing = tracing_subscriber::filter::dynamic_filter_fn(|_, _| CAPTURE.try_with(|c| c.borrow().is_some()).unwrap_or(false));
        let layer = tracing_subscriber::fmt::layer().with_ansi(false).with_writer(|| Out).with_filter(capturing);
        tracing::subscriber::set_global_default(tracing_subscriber::registry().with(layer)).unwrap();
    });
}

/// Everything this thread logs until it is dropped.
pub struct Logs(Arc<Mutex<Vec<u8>>>);

pub fn capture() -> Logs {
    install();
    let log = Arc::new(Mutex::new(Vec::new()));
    CAPTURE.with(|c| *c.borrow_mut() = Some(log.clone()));
    Logs(log)
}

impl Logs {
    /// The lines that contain `needle`.
    pub fn lines_with(&self, needle: &str) -> Vec<String> {
        let all = String::from_utf8_lossy(&self.0.lock().unwrap_or_else(|e| e.into_inner())).into_owned();
        all.lines().filter(|l| l.contains(needle)).map(String::from).collect()
    }
}

impl Drop for Logs {
    fn drop(&mut self) {
        let _ = CAPTURE.try_with(|c| *c.borrow_mut() = None);
    }
}

struct Out;

impl Write for Out {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = CAPTURE.try_with(|c| {
            if let Some(log) = c.borrow().as_ref() {
                log.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(buf);
            }
        });
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
