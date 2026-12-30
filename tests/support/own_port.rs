//! `kwnt serve` as a program of its own, on a port the system just named. kwnt has to take that port
//! itself, so a test can't hold it, and until kwnt opens it another program may take it first. kwnt
//! then ends at once with "AddrInUse", and [`serve`] starts it again on another port.
//!
//! Tests include this file with `#[path = "support/own_port.rs"] mod own_port;`.

use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// How often kwnt is started again after another program took its port.
const AGAIN: usize = 3;

/// A running kwnt, killed when dropped.
pub struct Kwnt(pub Child);

impl Drop for Kwnt {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs `cmd` (a `kwnt serve`) with its output in `log`, and returns once it answers. Any end but a
/// taken port fails the test with the log, and so does no answer in 60 s, all starts together.
pub async fn serve(cmd: &mut Command, log: &Path) -> Kwnt {
    // The guest port only opens for a stored pocket app; 0 lets kwnt have any free one
    cmd.env("KWNT_HOST", "127.0.0.1").env("KWNT_POCKET_PORT", "0");
    let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().unwrap();
    let end = Instant::now() + Duration::from_secs(60);
    let mut again = 0;
    loop {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let out = std::fs::File::create(log).unwrap();
        cmd.env("KWNT_PORT", port.to_string()).stdout(out.try_clone().unwrap()).stderr(out);
        let mut kwnt = Kwnt(cmd.spawn().unwrap());
        loop {
            // In this order: once kwnt has ended, its log is complete
            let ended = kwnt.0.try_wait().unwrap().is_some();
            let said = std::fs::read_to_string(log).unwrap_or_default();
            // kwnt says this once the port is its own; before that, someone else may answer there
            let opened = said.contains(&format!("listening at http://127.0.0.1:{port}"));
            if !ended && opened && client.get(format!("http://127.0.0.1:{port}/api/health")).send().await.is_ok_and(|r| r.status() == 200) {
                return kwnt;
            }
            if ended && said.contains("AddrInUse") && again < AGAIN {
                again += 1;
                println!("another program took port {port} first; starting kwnt again ({again} of {AGAIN})");
                break;
            }
            assert!(!ended && Instant::now() < end, "kwnt didn't start\n{said}");
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}
