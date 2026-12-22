//! The guest listener's supervisor. Every 5 s it reads the `pocket_apps` switch: on, with at least
//! one pocket stored, starts the guest port (main port + 1, or `KWNT_POCKET_PORT`); off, or no
//! pocket, stops it. While on it also sweeps
//! expired pockets every minute (after pa7's reminders and results, `schedule::run_once`) and runs
//! watched pockets' kit timers every second. While off it binds nothing and touches no pocket,
//! except the once-a-minute scrub of stored states ([`super::SCRUBS`]: unlinking old votes). It
//! also stops a quick tunnel when the switch goes off, and on macOS keeps the computer awake while
//! a tunnel or an open pocket runs (pa6).

use crate::server::AppState;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const RECONCILE_EVERY: Duration = Duration::from_secs(5);
const SWEEP_EVERY: Duration = Duration::from_secs(60);
const TICK_EVERY: Duration = Duration::from_secs(1);

struct Running {
    addr: SocketAddr,
    cancel: CancellationToken,
}

/// The running guest listener, if any.
#[derive(Default)]
pub struct ListenerSlot {
    running: Mutex<Option<Running>>,
}

impl ListenerSlot {
    /// Where the guest listener is bound right now (`None`: not running).
    pub fn addr(&self) -> Option<SocketAddr> {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|r| r.addr)
    }

    fn stop(&self) {
        if let Some(r) = self.running.lock().unwrap_or_else(|e| e.into_inner()).take() {
            r.cancel.cancel();
            tracing::info!("pocket apps: guest listener stopped");
        }
    }
}

/// Brings the listener (and the quick tunnel, and the Mac's keep-awake) in line with the
/// switch and the stored pockets. Returns whether pocket apps are on.
///
/// pocket-default-on (0.10.0): the guest port listens only while the switch is on *and* a pocket
/// of a kit it lets through is stored ([`super::any_live`]); with none it is closed, so a default
/// install (switch on, no pockets) has no idle open port. [`super::create`] calls this at once, and
/// the 5 s tick closes the port after the last pocket is deleted or swept. If the pockets can't be
/// read, the port stays as it is until the next tick.
///
/// pool-idle-batch: every read here goes through one held connection, so this tick keeps one
/// pooled connection in use, not one per read (see [`crate::db::Held`]). If no connection can be
/// had, nothing changes until the next tick.
pub async fn reconcile(state: &AppState) -> bool {
    let Ok(mut c) = state.db.hold().await else {
        tracing::debug!("pocket apps: no database connection for this check; trying again next tick");
        return state.pocket.on.load(Ordering::SeqCst);
    };
    let switch = super::switch_held(&mut c).await;
    let on = switch.any();
    state.pocket.on.store(on, Ordering::SeqCst);
    let listen = match super::any_live_held(&mut c, &switch).await {
        Some(live) => live,
        None => on && state.pocket.listener.addr().is_some(),
    };
    if listen {
        open(state).await;
    } else {
        state.pocket.tunnel.stop_all();
        state.pocket.listener.stop();
    }
    super::tunnel::keep_awake(state, on, &mut c).await;
    on
}

/// pool-idle-batch: once the pool has closed idle connections, hands what they freed back to
/// the system ([`crate::heap::give_back_freed_memory`]); glibc keeps it otherwise. Called after
/// each reconcile with the pool's size now; `last` holds the size it saw the time before. Gives
/// back only when the size dropped, so at most once per pool sweep, never every tick.
fn give_back_if_pool_shrank(last: &AtomicU32, now: u32) -> bool {
    let shrank = now < last.swap(now, Ordering::Relaxed);
    if shrank {
        crate::heap::give_back_freed_memory();
    }
    shrank
}

/// Opens the guest port if it isn't open yet.
async fn open(state: &AppState) {
    let slot = &state.pocket.listener;
    if slot.addr().is_some() {
        return;
    }
    let Some(port) = super::pocket_port(&state.config) else {
        tracing::warn!("pocket apps: no guest port (the main port is 65535); set KWNT_POCKET_PORT");
        return;
    };
    let listener = match tokio::net::TcpListener::bind((state.config.host.as_str(), port)).await {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!(port, "pocket apps: couldn't open the guest port, trying again shortly: {e}");
            return;
        }
    };
    let addr = listener.local_addr().unwrap_or_else(|_| SocketAddr::from(([127, 0, 0, 1], port)));
    let cancel = CancellationToken::new();
    {
        let mut running = slot.running.lock().unwrap_or_else(|e| e.into_inner());
        if running.is_some() {
            return;
        }
        *running = Some(Running { addr, cancel: cancel.clone() });
    }
    let app = super::guest::router(state.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move {
        let stop = cancel.clone();
        if let Err(e) = axum::serve(listener, app).with_graceful_shutdown(async move { stop.cancelled().await }).await {
            tracing::warn!("pocket apps: guest listener ended: {e}");
        }
    });
    tracing::info!(%addr, "pocket apps: guest listener started");
}

/// One sweep period. While on: pa7's reminders and results first (posted before the sweep
/// deletes), then [`super::sweep`]. While off only the scrub of stored states runs
/// (secret-ballot-unlinkable: a vote an older version closed is unlinked without waiting for the
/// switch); `sweep` runs that scrub itself when on.
pub async fn sweep_once(state: &AppState, now: chrono::DateTime<chrono::Utc>) {
    if state.pocket.on.load(Ordering::SeqCst) {
        super::schedule::run_once(state, now).await;
        super::sweep(state, now).await;
    } else {
        super::scrub_stored(state).await;
    }
}

/// Starts the supervisor; it stops with kwant (and takes the guest listener with it).
pub fn spawn(state: AppState, cancel: CancellationToken) {
    tokio::spawn(async move {
        let st = &state;
        let pool_size = &AtomicU32::new(0);
        supervise(&cancel, [RECONCILE_EVERY, SWEEP_EVERY, TICK_EVERY], move |arm| async move {
            match arm {
                Arm::Reconcile => {
                    reconcile(st).await;
                    give_back_if_pool_shrank(pool_size, st.db.pool_size());
                }
                Arm::Sweep => sweep_once(st, chrono::Utc::now()).await,
                Arm::Tick => {
                    if st.pocket.on.load(Ordering::SeqCst) {
                        super::tick(st).await;
                    }
                }
            }
        })
        .await;
        state.pocket.tunnel.stop_all();
        state.pocket.awake.set(false);
        state.pocket.listener.stop();
    });
}

/// One of the supervisor's three periodic jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arm {
    Reconcile,
    Sweep,
    Tick,
}

impl Arm {
    fn name(self) -> &'static str {
        match self {
            Arm::Reconcile => "reconcile",
            Arm::Sweep => "sweep",
            Arm::Tick => "tick",
        }
    }
}

/// The supervisor loop: runs `run(arm)` on each arm's interval (`every`: reconcile, sweep, tick)
/// until `cancel`. pocket-tick-panic-isolated: a panic inside an arm is caught and logged, and
/// the loop goes on, so it only ever ends on `cancel`. Before, one kit's panic ended this task
/// and every pocket's timers, sweep and reconcile stopped until kwant restarted.
pub(crate) async fn supervise<F, Fut>(cancel: &CancellationToken, every: [Duration; 3], mut run: F)
where
    F: FnMut(Arm) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    use futures::FutureExt;
    let [r, s, t] = every;
    let mut reconcile_tick = tokio::time::interval(r);
    let mut sweep_tick = tokio::time::interval(s);
    let mut timer_tick = tokio::time::interval(t);
    for t in [&mut reconcile_tick, &mut sweep_tick, &mut timer_tick] {
        t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    }
    loop {
        let arm = tokio::select! {
            _ = cancel.cancelled() => break,
            _ = reconcile_tick.tick() => Arm::Reconcile,
            _ = sweep_tick.tick() => Arm::Sweep,
            _ = timer_tick.tick() => Arm::Tick,
        };
        if std::panic::AssertUnwindSafe(run(arm)).catch_unwind().await.is_err() {
            tracing::error!(arm = arm.name(), "pocket apps: the supervisor's {} step crashed; it carries on", arm.name());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    /// Waits until `idle` connections sit in the pool's idle queue (sqlx gives one back on a
    /// spawned task, a moment after it is dropped).
    async fn settled(pool: &sqlx::SqlitePool, idle: usize) {
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while pool.num_idle() != idle {
            assert!(std::time::Instant::now() < until, "{} idle of {}, wanted {idle}", pool.num_idle(), pool.size());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// pool-idle-batch: one reconcile tick takes one pooled connection, however many things it
    /// reads. sqlx's idle queue is first in, first out, so the test marks each idle connection
    /// with its place in the queue (a temp table lives on its own connection), runs one tick, and
    /// reads which connection comes next: the tick moved as many to the back as it took. Before,
    /// it took one per read (3 here, 4 on a Mac), and its every-5-s reads kept that many open.
    #[tokio::test]
    async fn a_reconcile_tick_reads_on_one_pooled_connection() {
        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::init(tmp.path()).await.unwrap();
        let config = crate::config::Config { data_dir: tmp.path().to_path_buf(), pocket_port: Some(0), ..Default::default() };
        let state = AppState::new(
            config.clone(),
            db,
            crate::tools::ToolRunner::new(tmp.path().join("workspace")),
            crate::broker::PermissionBroker::new(),
            crate::router::LayaRouter::new(config.laya_url.clone()),
        );
        state.db.set_setting(super::super::SETTING, "on").await.unwrap();
        let pool = state.db.pool_for_tests().clone();
        settled(&pool, pool.size() as usize).await;
        // Every connection the pool has, held at once, so each gets its mark
        let mut held = vec![pool.acquire().await.unwrap()];
        while held.len() < 6 || pool.num_idle() > 0 {
            held.push(pool.acquire().await.unwrap());
        }
        let n = held.len();
        for (i, c) in held.iter_mut().enumerate() {
            sqlx::query("CREATE TEMP TABLE queue_mark (n INTEGER)").execute(&mut **c).await.unwrap();
            sqlx::query("INSERT INTO queue_mark VALUES (?)").bind(i as i64).execute(&mut **c).await.unwrap();
        }
        // Back one at a time, so the queue holds them in mark order
        for i in 0..n {
            drop(held.remove(0));
            settled(&pool, i + 1).await;
        }

        reconcile(&state).await;
        settled(&pool, n).await;
        assert_eq!(pool.size() as usize, n, "the tick opened no new connection");

        let mut next = pool.acquire().await.unwrap();
        let mark: i64 = sqlx::query_scalar("SELECT n FROM queue_mark").fetch_one(&mut *next).await.unwrap();
        assert_eq!(mark, 1, "one reconcile tick took {mark} pooled connections in a row; it should take one");
        assert!(state.pocket.on.load(Ordering::SeqCst), "the tick still read the switch");
        state.pocket.listener.stop();
    }

    /// pool-idle-batch: memory goes back only when the pool's size dropped since the last tick,
    /// not on every tick and not when it grew.
    #[test]
    fn freed_memory_goes_back_only_when_the_pool_shrank() {
        let last = AtomicU32::new(0);
        let seen: Vec<bool> = [3, 3, 5, 2, 2, 0, 1].into_iter().map(|now| give_back_if_pool_shrank(&last, now)).collect();
        assert_eq!(seen, [false, false, false, true, false, true, false]);
    }

    /// pocket-tick-panic-isolated: a panicking arm doesn't end the supervisor. The tick arm
    /// panics on every other run; the loop keeps running all three arms and ends only on cancel.
    #[tokio::test]
    async fn a_panicking_arm_does_not_end_the_supervisor() {
        let cancel = CancellationToken::new();
        let ticks = Arc::new(AtomicUsize::new(0));
        let others = Arc::new(AtomicUsize::new(0));
        let (t, o, c) = (ticks.clone(), others.clone(), cancel.clone());
        let stop = cancel.clone();
        let ms = Duration::from_millis;
        let sup = tokio::spawn(async move {
            supervise(&stop, [ms(5), ms(7), ms(2)], move |arm| {
                let (t, o, c) = (t.clone(), o.clone(), c.clone());
                async move {
                    if arm != Arm::Tick {
                        o.fetch_add(1, Ordering::SeqCst);
                        return;
                    }
                    let n = t.fetch_add(1, Ordering::SeqCst) + 1;
                    if n >= 10 {
                        c.cancel();
                    }
                    tokio::task::yield_now().await;
                    if n % 2 == 1 {
                        panic!("test: a kit's timer step crashed");
                    }
                }
            })
            .await;
        });
        let ended = tokio::time::timeout(Duration::from_secs(10), sup).await.expect("the supervisor ends once cancelled");
        assert!(ended.is_ok(), "the supervisor's own task didn't panic");
        assert!(ticks.load(Ordering::SeqCst) >= 10, "the tick arm ran again after each panic");
        assert!(others.load(Ordering::SeqCst) > 0, "reconcile and the sweep kept running");
    }

    /// Without cancel the loop never ends, even when every run of every arm panics.
    #[tokio::test]
    async fn only_cancel_ends_the_supervisor() {
        let cancel = CancellationToken::new();
        let runs = Arc::new(AtomicUsize::new(0));
        let (r, c) = (runs.clone(), cancel.clone());
        let ms = Duration::from_millis;
        let sup = tokio::spawn(async move {
            supervise(&c, [ms(1), ms(1), ms(1)], move |_| {
                r.fetch_add(1, Ordering::SeqCst);
                async { panic!("test: every arm crashes") }
            })
            .await;
        });
        tokio::time::sleep(ms(50)).await;
        assert!(!sup.is_finished(), "still running after {} crashed runs", runs.load(Ordering::SeqCst));
        assert!(runs.load(Ordering::SeqCst) > 3);
        cancel.cancel();
        tokio::time::timeout(Duration::from_secs(10), sup).await.expect("ends on cancel").expect("no panic escaped");
    }
}
