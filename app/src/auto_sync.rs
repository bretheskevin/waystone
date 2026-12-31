//! Automatic sync: pushes a source folder once its saves stopped changing, and runs one full
//! two-way sync when the service starts.

use crate::background;
use crate::commands::restore_into;
use crate::progress::TauriSink;
use crate::state::{AppState, HeldSession};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tokio::sync::Notify;
use waystone_desktop::SessionCreds;
use waystone_desktop::actions;
use waystone_desktop::config::{SyncTarget, WaystoneConfig};
use waystone_desktop::sync_run::{RunMode, Selection};
use waystone_sync::engine::SyncSummary;

/// The service's state, managed by Tauri: the scheduler, the folder watcher, and the runner's
/// wake-up (folder events, `reconfigure`, `retry_now`).
pub struct AutoSync {
    scheduler: Mutex<Scheduler>,
    watcher: Mutex<Option<RecommendedWatcher>>,
    /// Held through `reconfigure`, so a slower call never installs the watcher of an older config.
    reconfiguring: tokio::sync::Mutex<()>,
    wake: Notify,
}

/// Locks `mutex` even when a panic poisoned it: the scheduler and the watcher stay consistent.
fn relock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl AutoSync {
    fn scheduler(&self) -> MutexGuard<'_, Scheduler> {
        relock(&self.scheduler)
    }
}

/// Starts the service: manages its state and spawns the runner, which watches the configured
/// folders and runs the startup sync first.
pub fn start(app: AppHandle) {
    app.manage(AutoSync {
        scheduler: Mutex::new(Scheduler::new()),
        watcher: Mutex::new(None),
        reconfiguring: tokio::sync::Mutex::new(()),
        wake: Notify::new(),
    });
    log::info!("[sync] auto sync service starting");
    tauri::async_runtime::spawn(async move {
        reconfigure(&app).await;
        run(app).await;
    });
}

/// Follows the saved config: the auto sync switch, the watched folders, pending changes of
/// removed sources. Also lifts a retry delay: the server, the sources or the session may have
/// changed.
pub async fn reconfigure(app: &AppHandle) {
    let Some(service) = app.try_state::<AutoSync>() else {
        log::warn!("[sync] auto sync reconfigure: service not started");
        return;
    };
    let _reconfiguring = service.reconfiguring.lock().await;
    let state = app.state::<AppState>();
    let config = state.config.lock().await.clone();
    state.set_auto_sync(config.auto_sync);
    let watcher = if config.auto_sync {
        // Watching walks every folder tree: off the async workers.
        let handle = app.clone();
        let targets = config.targets.clone();
        match tauri::async_runtime::spawn_blocking(move || watch(&handle, &targets)).await {
            Ok(watcher) => watcher,
            Err(e) => {
                log::error!("[saves] the folder watcher task failed: {e}");
                None
            }
        }
    } else {
        log::info!("[saves] auto sync off: no folder watched");
        None
    };
    // The old watcher (if any) stops when dropped.
    *relock(&service.watcher) = watcher;
    let folders: BTreeSet<PathBuf> = config.targets.iter().map(|t| t.path.clone()).collect();
    {
        let mut scheduler = service.scheduler();
        scheduler.forget_except(&folders);
        scheduler.retry_now();
    }
    log::info!(
        "[sync] auto sync reconfigured (on={}, {} source(s))",
        config.auto_sync,
        folders.len()
    );
    service.wake.notify_one();
}

/// Lifts a retry delay and wakes the runner (a session was just unlocked).
pub fn retry_now(app: &AppHandle) {
    let Some(service) = app.try_state::<AutoSync>() else {
        return;
    };
    service.scheduler().retry_now();
    log::info!("[sync] auto sync: retrying now");
    service.wake.notify_one();
}

/// Watches every target's folder and save folder; None when no watcher could be built.
fn watch(app: &AppHandle, targets: &[SyncTarget]) -> Option<RecommendedWatcher> {
    let handle = app.clone();
    let roots = root_map(targets);
    let watcher =
        notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
            Ok(event) => on_event(&handle, &roots, event),
            Err(e) => log::warn!("[saves] folder watch error: {e}"),
        });
    let mut watcher = match watcher {
        Ok(w) => w,
        Err(e) => {
            log::error!("[saves] starting the folder watcher failed: {e}");
            return None;
        }
    };
    let configured: BTreeSet<&PathBuf> = targets.iter().flat_map(roots_of).collect();
    for root in configured {
        if !root.is_dir() {
            log::warn!("[saves] not watching {}: no such folder", root.display());
            continue;
        }
        match watcher.watch(root, RecursiveMode::Recursive) {
            Ok(()) => log::info!("[saves] watching {}", root.display()),
            Err(e) => log::warn!("[saves] watching {} failed: {e}", root.display()),
        }
    }
    Some(watcher)
}

/// A file event (on the watcher's thread): marks its target folder changed and wakes the runner.
fn on_event(app: &AppHandle, roots: &[(PathBuf, PathBuf)], event: notify::Event) {
    if matches!(event.kind, EventKind::Access(_)) {
        return;
    }
    let Some(service) = app.try_state::<AutoSync>() else {
        return;
    };
    let now = Instant::now();
    let folders: BTreeSet<PathBuf> = event
        .paths
        .iter()
        .flat_map(|p| folders_of(roots, p))
        .collect();
    if folders.is_empty() {
        return;
    }
    {
        let mut scheduler = service.scheduler();
        for folder in folders {
            // Logged once per quiet period, not once per write.
            if scheduler.on_change(folder.clone(), now) {
                log::info!(
                    "[saves] change in {} ({:?}); push once it is quiet for {}s",
                    folder.display(),
                    event.kind,
                    QUIET.as_secs()
                );
            }
        }
    }
    service.wake.notify_one();
}

/// The runner: takes due batches one at a time, sleeping until the next one or a wake-up.
async fn run(app: AppHandle) {
    let service = app.state::<AutoSync>();
    let state = app.state::<AppState>();
    // Sources whose conflicts were notified, until a run of theirs ends without conflicts.
    let mut notified_conflicts: HashSet<SyncTarget> = HashSet::new();
    loop {
        if !state.auto_sync_on() {
            log::info!("[sync] auto sync off: runner idle");
            service.wake.notified().await;
            continue;
        }
        let now = Instant::now();
        let batch = service.scheduler().next_batch(now);
        let Some(batch) = batch else {
            let wait = service.scheduler().next_wake(now);
            match wait {
                Some(wait) => {
                    tokio::select! {
                        () = tokio::time::sleep(wait) => {}
                        () = service.wake.notified() => {}
                    }
                }
                None => service.wake.notified().await,
            }
            continue;
        };
        log::info!("[sync] auto sync batch start: {batch:?}");
        let outcome = run_batch(&app, &state, &batch, &mut notified_conflicts).await;
        let retry = service.scheduler().finish(batch, outcome, Instant::now());
        match retry {
            None => log::info!("[sync] auto sync batch done ({outcome:?})"),
            Some(wait) => log::info!(
                "[sync] auto sync batch {outcome:?}: retry in {}s",
                wait.as_secs()
            ),
        }
    }
}

/// The session to run with: the unlocked one, else the keychain's; None when locked or offline.
async fn session(state: &AppState) -> Option<HeldSession> {
    if let Some(held) = state.held_session().await {
        return Some(held);
    }
    match restore_into(state).await {
        Ok(s) if s.unlocked => state.held_session().await,
        Ok(_) => None,
        Err(e) => {
            log::warn!("[net] auto sync: session restore failed: {e}");
            None
        }
    }
}

/// One run of a batch: the source it covers (None for the startup sync of every source), what it
/// selects and how it syncs.
type Run = (Option<SyncTarget>, Selection, RunMode);

/// The runs of a batch: every source for the startup sync, else one push-only run per source of
/// each folder still configured (looked up by folder, since ids shift when a source is removed;
/// several sources may share a folder).
fn runs_of(batch: &Batch, config: &WaystoneConfig) -> Vec<Run> {
    match batch {
        Batch::Startup => vec![(None, Selection::All, RunMode::Sync)],
        Batch::Push(folders) => folders
            .iter()
            .flat_map(|folder| {
                let runs: Vec<Run> = config
                    .targets
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| &t.path == folder)
                    .map(|(i, t)| (Some(t.clone()), Selection::Target(i), RunMode::AutoPush))
                    .collect();
                if runs.is_empty() {
                    log::info!(
                        "[sync] auto sync: {} is no longer a source, skipped",
                        folder.display()
                    );
                }
                runs
            })
            .collect(),
    }
}

/// Whether a run ends its batch: a cancel (Done, not retried) or an unreachable server
/// (Offline, retried); None to go on with the next run.
async fn batch_end(summary: &SyncSummary, server_url: &str) -> Option<Outcome> {
    if summary.cancelled {
        log::info!("[sync] auto sync batch cancelled");
        return Some(Outcome::Done);
    }
    if summary.errors == 0 {
        return None;
    }
    let reason = actions::offline_reason(server_url.to_string()).await?;
    log::info!(
        "[net] auto sync: server unreachable ({}), will retry",
        reason.headline()
    );
    Some(Outcome::Offline)
}

async fn run_batch(
    app: &AppHandle,
    state: &AppState,
    batch: &Batch,
    notified_conflicts: &mut HashSet<SyncTarget>,
) -> Outcome {
    let Some(creds) = session(state).await else {
        log::info!("[net] auto sync: no session (locked or offline), will retry");
        return Outcome::Locked;
    };
    let Some(busy) = state.claim_busy() else {
        log::info!("[sync] auto sync: another sync or restore is running, will retry");
        return Outcome::Busy;
    };
    let config = state.config.lock().await.clone();
    let runs = runs_of(batch, &config);
    let total = runs.len();
    let mut busy = Some(busy);
    for (n, (source, selection, mode)) in runs.into_iter().enumerate() {
        let sink = TauriSink::for_run(app.clone(), &state.sync_cancel, true);
        log::info!(
            "[sync] auto sync run {}/{total}: {selection:?} {mode:?}",
            n + 1
        );
        // run_sync drops its clone on a blocking thread; `creds` drops through HeldSession.
        let summary = actions::run_sync(
            selection,
            mode,
            config.targets.clone(),
            config.clone(),
            SessionCreds::clone(&creds),
            sink.clone(),
        )
        .await;
        log::info!("[sync] auto sync run finished: {}", summary.headline());
        let end = batch_end(&summary, &config.server_url).await;
        if end.is_some() || n + 1 == total {
            // Freed before the batch's last `finished`: the window may start a sync as soon as
            // it hears it.
            drop(busy.take());
        }
        sink.finished(&summary);
        if let Some(outcome) = end {
            return outcome;
        }
        notice(app, source.as_ref(), &summary, notified_conflicts);
    }
    Outcome::Done
}

/// Notifies errors and skipped conflicts while the window is hidden (`worth_noticing`).
fn notice(
    app: &AppHandle,
    source: Option<&SyncTarget>,
    summary: &SyncSummary,
    notified_conflicts: &mut HashSet<SyncTarget>,
) {
    if !worth_noticing(source, summary, notified_conflicts) {
        if summary.conflicts > 0 {
            log::info!("[sync] auto sync: conflicts already notified, not again");
        }
        return;
    }
    if let Some((title, body)) = background::notice_of(summary) {
        background::notify_if_hidden(app, &title, &body);
    }
}

/// Whether a run's summary deserves a notification: errors always; a source's conflicts once,
/// until a run of that source (or a full sync, `source` None) ends without any.
fn worth_noticing<K: Eq + Hash + Clone>(
    source: Option<&K>,
    summary: &SyncSummary,
    notified_conflicts: &mut HashSet<K>,
) -> bool {
    let new_conflicts = match source {
        Some(source) if summary.conflicts > 0 => notified_conflicts.insert(source.clone()),
        Some(source) => {
            notified_conflicts.remove(source);
            false
        }
        None if summary.conflicts > 0 => true,
        None => {
            notified_conflicts.clear();
            false
        }
    };
    summary.errors > 0 || new_conflicts
}

/// How long a folder must stay quiet before its push: emulators write a save in several steps.
pub const QUIET: Duration = Duration::from_secs(8);
/// Retry delay while a manual sync, conflict resolution or restore holds the busy slot.
pub const BUSY_RETRY: Duration = Duration::from_secs(5);
/// First retry delay when the server is unreachable or no session is available; doubles.
pub const BACKOFF_BASE: Duration = Duration::from_secs(30);
pub const BACKOFF_MAX: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Batch {
    /// The full two-way sync of every source, once per service start.
    Startup,
    /// Push-only runs of these target folders.
    Push(Vec<PathBuf>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Busy,
    Offline,
    Locked,
}

/// Retry delay after `failures` earlier unreachable/locked attempts in a row.
pub fn backoff(failures: u32) -> Duration {
    let factor = 2u32.checked_pow(failures).unwrap_or(u32::MAX);
    BACKOFF_BASE.saturating_mul(factor).min(BACKOFF_MAX)
}

/// When automatic runs are due. Folders are keyed by the target's folder path, never by its id
/// (a list position that shifts when a source is removed). Pure: the caller passes the time.
#[derive(Debug)]
pub struct Scheduler {
    startup_pending: bool,
    changed: BTreeMap<PathBuf, Instant>,
    /// Last change time of the folders a running batch took, to requeue them unchanged.
    in_flight: BTreeMap<PathBuf, Instant>,
    retry_at: Option<Instant>,
    failures: u32,
}

impl Scheduler {
    pub fn new() -> Self {
        Self {
            startup_pending: true,
            changed: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            retry_at: None,
            failures: 0,
        }
    }

    /// Records a change in `folder`; true when the folder was not pending yet.
    pub fn on_change(&mut self, folder: PathBuf, now: Instant) -> bool {
        self.changed.insert(folder, now).is_none()
    }

    pub fn next_batch(&mut self, now: Instant) -> Option<Batch> {
        if self.retry_at.is_some_and(|at| now < at) {
            return None;
        }
        if self.startup_pending {
            self.startup_pending = false;
            return Some(Batch::Startup);
        }
        let due: Vec<PathBuf> = self
            .changed
            .iter()
            .filter(|(_, at)| now.saturating_duration_since(**at) >= QUIET)
            .map(|(folder, _)| folder.clone())
            .collect();
        if due.is_empty() {
            return None;
        }
        self.in_flight.clear();
        for folder in &due {
            if let Some(at) = self.changed.remove(folder) {
                self.in_flight.insert(folder.clone(), at);
            }
        }
        Some(Batch::Push(due))
    }

    /// Ends a batch; returns the retry delay when it is requeued.
    pub fn finish(&mut self, batch: Batch, outcome: Outcome, now: Instant) -> Option<Duration> {
        let delay = match outcome {
            Outcome::Done => {
                self.failures = 0;
                self.retry_at = None;
                self.in_flight.clear();
                return None;
            }
            Outcome::Busy => BUSY_RETRY,
            Outcome::Offline | Outcome::Locked => {
                let delay = backoff(self.failures);
                self.failures = self.failures.saturating_add(1);
                delay
            }
        };
        self.retry_at = Some(now + delay);
        match batch {
            Batch::Startup => self.startup_pending = true,
            Batch::Push(folders) => {
                for folder in folders {
                    let taken = self.in_flight.remove(&folder).unwrap_or(now);
                    let at = self.changed.entry(folder).or_insert(taken);
                    *at = (*at).max(taken);
                }
            }
        }
        self.in_flight.clear();
        Some(delay)
    }

    /// How long until a batch can be due; None when nothing is pending.
    pub fn next_wake(&self, now: Instant) -> Option<Duration> {
        let due_at = if self.startup_pending {
            now
        } else {
            *self.changed.values().min()? + QUIET
        };
        let at = match self.retry_at {
            Some(retry) => due_at.max(retry),
            None => due_at,
        };
        Some(at.saturating_duration_since(now))
    }

    /// Drops the changes of folders no longer configured.
    pub fn forget_except(&mut self, folders: &BTreeSet<PathBuf>) {
        self.changed.retain(|folder, _| folders.contains(folder));
    }

    /// Lifts the retry delay and restarts the backoff (the config or the session changed).
    pub fn retry_now(&mut self) {
        self.retry_at = None;
        self.failures = 0;
    }
}

/// The folders a target's saves live in: its `path`, and its `save_dir` when it has one.
fn roots_of(target: &SyncTarget) -> impl Iterator<Item = &PathBuf> {
    std::iter::once(&target.path).chain(target.save_dir.as_ref())
}

/// Every watched root paired with its target's folder, also under the root's canonical path:
/// macOS reports events under canonical paths (symlinks resolved).
pub fn root_map(targets: &[SyncTarget]) -> Vec<(PathBuf, PathBuf)> {
    targets
        .iter()
        .flat_map(|t| roots_of(t).map(move |root| (root, &t.path)))
        .flat_map(|(root, folder)| {
            let canonical = root.canonicalize().ok().filter(|c| c != root);
            std::iter::once(root.clone())
                .chain(canonical)
                .map(move |r| (r, folder.clone()))
        })
        .collect()
}

/// The folders (each target's `path`) of every target whose root (`root_map`) holds an event
/// path: a source's tree is read recursively, so nested sources may all hold the changed save.
pub fn folders_of(roots: &[(PathBuf, PathBuf)], path: &Path) -> BTreeSet<PathBuf> {
    roots
        .iter()
        .filter(|(root, _)| path.starts_with(root))
        .map(|(_, folder)| folder.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// A scheduler whose startup sync already ran.
    fn started(t0: Instant) -> Scheduler {
        let mut sched = Scheduler::new();
        assert_eq!(sched.next_batch(t0), Some(Batch::Startup));
        sched.finish(Batch::Startup, Outcome::Done, t0);
        sched
    }

    #[test]
    fn startup_goes_first_then_only_once() {
        let t0 = Instant::now();
        let mut sched = Scheduler::new();
        sched.on_change(p("/a"), t0);
        assert_eq!(sched.next_wake(t0), Some(Duration::ZERO));
        assert_eq!(sched.next_batch(t0 + QUIET), Some(Batch::Startup));
        sched.finish(Batch::Startup, Outcome::Done, t0 + QUIET);
        assert_eq!(
            sched.next_batch(t0 + QUIET),
            Some(Batch::Push(vec![p("/a")]))
        );
        assert_eq!(sched.next_batch(t0 + QUIET), None);
    }

    #[test]
    fn a_folder_is_due_only_after_the_quiet_period() {
        let t0 = Instant::now();
        let mut sched = started(t0);
        assert!(sched.on_change(p("/a"), t0));
        assert_eq!(sched.next_batch(t0 + QUIET - s(1)), None);
        assert_eq!(
            sched.next_batch(t0 + QUIET),
            Some(Batch::Push(vec![p("/a")]))
        );
        assert_eq!(sched.next_batch(t0 + QUIET * 2), None, "taken once");
    }

    #[test]
    fn a_new_change_resets_the_folder_timer() {
        let t0 = Instant::now();
        let mut sched = started(t0);
        assert!(sched.on_change(p("/a"), t0));
        assert!(
            !sched.on_change(p("/a"), t0 + s(5)),
            "already pending: not newly pending"
        );
        assert_eq!(sched.next_batch(t0 + QUIET), None);
        assert_eq!(
            sched.next_batch(t0 + s(5) + QUIET),
            Some(Batch::Push(vec![p("/a")]))
        );
    }

    #[test]
    fn only_quiet_folders_are_taken() {
        let t0 = Instant::now();
        let mut sched = started(t0);
        sched.on_change(p("/a"), t0);
        sched.on_change(p("/b"), t0 + s(4));
        assert_eq!(
            sched.next_batch(t0 + QUIET),
            Some(Batch::Push(vec![p("/a")]))
        );
        assert_eq!(
            sched.next_batch(t0 + s(4) + QUIET),
            Some(Batch::Push(vec![p("/b")]))
        );
    }

    #[test]
    fn busy_retries_after_five_seconds() {
        let t0 = Instant::now();
        let mut sched = started(t0);
        sched.on_change(p("/a"), t0);
        let at = t0 + QUIET;
        let batch = sched.next_batch(at).unwrap();
        assert_eq!(sched.finish(batch, Outcome::Busy, at), Some(BUSY_RETRY));
        assert_eq!(sched.next_batch(at + s(4)), None);
        assert_eq!(sched.next_wake(at), Some(BUSY_RETRY));
        assert_eq!(
            sched.next_batch(at + BUSY_RETRY),
            Some(Batch::Push(vec![p("/a")]))
        );
    }

    #[test]
    fn a_busy_startup_is_requeued() {
        let t0 = Instant::now();
        let mut sched = Scheduler::new();
        let batch = sched.next_batch(t0).unwrap();
        sched.finish(batch, Outcome::Busy, t0);
        assert_eq!(sched.next_batch(t0 + BUSY_RETRY), Some(Batch::Startup));
    }

    #[test]
    fn offline_backs_off_doubling_up_to_ten_minutes_and_resets_after_done() {
        assert_eq!(backoff(0), s(30));
        assert_eq!(backoff(1), s(60));
        assert_eq!(backoff(2), s(120));
        assert_eq!(backoff(4), s(480));
        assert_eq!(backoff(5), BACKOFF_MAX);
        assert_eq!(backoff(40), BACKOFF_MAX);

        let mut now = Instant::now();
        let mut sched = Scheduler::new();
        for expected in [30, 60, 120, 240, 480, 600, 600] {
            let batch = sched.next_batch(now).expect("due after the backoff");
            assert_eq!(
                sched.finish(batch, Outcome::Offline, now),
                Some(s(expected))
            );
            assert_eq!(sched.next_batch(now + s(expected) - s(1)), None);
            now += s(expected);
        }
        let batch = sched.next_batch(now).unwrap();
        assert_eq!(sched.finish(batch, Outcome::Done, now), None);
        sched.on_change(p("/a"), now);
        let batch = sched.next_batch(now + QUIET).unwrap();
        assert_eq!(
            sched.finish(batch, Outcome::Locked, now + QUIET),
            Some(s(30)),
            "the backoff starts over after a success"
        );
    }

    #[test]
    fn a_requeued_folder_is_due_when_the_retry_passes_unless_it_changed_again() {
        let t0 = Instant::now();
        let mut sched = started(t0);
        sched.on_change(p("/a"), t0);
        sched.on_change(p("/b"), t0);
        let at = t0 + QUIET;
        let batch = sched.next_batch(at).unwrap();
        sched.on_change(p("/b"), at + s(1));
        sched.finish(batch, Outcome::Offline, at + s(2));
        let retry = at + s(2) + BACKOFF_BASE;
        assert_eq!(
            sched.next_batch(retry),
            Some(Batch::Push(vec![p("/a"), p("/b")])),
            "both quiet by then"
        );

        let mut sched = started(t0);
        sched.on_change(p("/a"), t0);
        let batch = sched.next_batch(at).unwrap();
        sched.finish(batch, Outcome::Busy, at);
        sched.on_change(p("/a"), at + s(3));
        assert_eq!(
            sched.next_batch(at + BUSY_RETRY),
            None,
            "the newer change keeps its own quiet period"
        );
        assert_eq!(
            sched.next_batch(at + s(3) + QUIET),
            Some(Batch::Push(vec![p("/a")]))
        );
    }

    #[test]
    fn forget_except_drops_removed_folders() {
        let t0 = Instant::now();
        let mut sched = started(t0);
        sched.on_change(p("/a"), t0);
        sched.on_change(p("/b"), t0);
        sched.forget_except(&BTreeSet::from([p("/b")]));
        assert_eq!(
            sched.next_batch(t0 + QUIET),
            Some(Batch::Push(vec![p("/b")]))
        );
    }

    #[test]
    fn next_wake_waits_for_the_earliest_quiet_folder_and_the_retry() {
        let t0 = Instant::now();
        let mut sched = started(t0);
        assert_eq!(sched.next_wake(t0), None, "nothing pending");
        sched.on_change(p("/a"), t0);
        sched.on_change(p("/b"), t0 + s(3));
        assert_eq!(sched.next_wake(t0 + s(2)), Some(QUIET - s(2)));
        assert_eq!(sched.next_wake(t0 + s(20)), Some(Duration::ZERO));

        let batch = sched.next_batch(t0 + s(20)).unwrap();
        sched.finish(batch, Outcome::Offline, t0 + s(20));
        assert_eq!(sched.next_wake(t0 + s(20)), Some(BACKOFF_BASE));
    }

    #[test]
    fn retry_now_lifts_the_backoff() {
        let t0 = Instant::now();
        let mut sched = Scheduler::new();
        let batch = sched.next_batch(t0).unwrap();
        sched.finish(batch, Outcome::Locked, t0);
        assert_eq!(sched.next_batch(t0), None);
        sched.retry_now();
        assert_eq!(sched.next_batch(t0), Some(Batch::Startup));
        sched.finish(Batch::Startup, Outcome::Offline, t0);
        assert_eq!(
            sched.next_wake(t0),
            Some(BACKOFF_BASE),
            "retry_now also restarts the backoff"
        );
    }

    fn conflicts(n: usize) -> SyncSummary {
        SyncSummary {
            conflicts: n,
            ..Default::default()
        }
    }

    #[test]
    fn a_folder_conflict_is_noticed_once_until_a_clean_run() {
        let mut seen = HashSet::new();
        let a = p("/a");
        assert!(worth_noticing(Some(&a), &conflicts(1), &mut seen));
        assert!(!worth_noticing(Some(&a), &conflicts(1), &mut seen));
        assert!(
            worth_noticing(Some(&p("/b")), &conflicts(1), &mut seen),
            "another folder is noticed"
        );
        assert!(!worth_noticing(Some(&a), &conflicts(0), &mut seen));
        assert!(
            worth_noticing(Some(&a), &conflicts(1), &mut seen),
            "noticed again after a clean run"
        );
    }

    #[test]
    fn errors_are_always_noticed_and_clean_runs_never() {
        let mut seen = HashSet::new();
        let a = p("/a");
        let failed = SyncSummary {
            conflicts: 1,
            errors: 1,
            ..Default::default()
        };
        assert!(worth_noticing(Some(&a), &failed, &mut seen));
        assert!(worth_noticing(Some(&a), &failed, &mut seen));
        assert!(!worth_noticing(Some(&a), &conflicts(0), &mut seen));
    }

    #[test]
    fn a_full_sync_notices_its_conflicts_and_a_clean_one_resets_every_folder() {
        let mut seen = HashSet::new();
        let a = p("/a");
        assert!(worth_noticing(Some(&a), &conflicts(1), &mut seen));
        assert!(worth_noticing(None, &conflicts(2), &mut seen));
        assert!(!worth_noticing(None, &conflicts(0), &mut seen));
        assert!(worth_noticing(Some(&a), &conflicts(1), &mut seen));
    }

    #[test]
    fn push_runs_follow_the_folder_to_its_current_index() {
        let config = WaystoneConfig {
            targets: vec![target("/x", None), target("/a", None)],
            ..Default::default()
        };
        assert_eq!(
            runs_of(&Batch::Push(vec![p("/a"), p("/gone")]), &config),
            vec![(
                Some(target("/a", None)),
                Selection::Target(1),
                RunMode::AutoPush
            )]
        );
        assert_eq!(
            runs_of(&Batch::Startup, &config),
            vec![(None, Selection::All, RunMode::Sync)]
        );
    }

    #[test]
    fn every_source_of_a_shared_folder_is_pushed() {
        let gba = target("/emu", Some("/emu/gba"));
        let nds = target("/emu", Some("/emu/nds"));
        let config = WaystoneConfig {
            targets: vec![gba.clone(), target("/x", None), nds.clone()],
            ..Default::default()
        };
        assert_eq!(
            runs_of(&Batch::Push(vec![p("/emu")]), &config),
            vec![
                (Some(gba), Selection::Target(0), RunMode::AutoPush),
                (Some(nds), Selection::Target(2), RunMode::AutoPush),
            ]
        );
    }

    #[test]
    fn conflicts_of_sources_sharing_a_folder_are_noticed_apart() {
        let mut seen = HashSet::new();
        let gba = target("/emu", Some("/emu/gba"));
        let nds = target("/emu", Some("/emu/nds"));
        assert!(worth_noticing(Some(&gba), &conflicts(1), &mut seen));
        assert!(!worth_noticing(Some(&nds), &conflicts(0), &mut seen));
        assert!(
            !worth_noticing(Some(&gba), &conflicts(1), &mut seen),
            "a clean run of the other source keeps this one notified"
        );
    }

    fn target(path: &str, save_dir: Option<&str>) -> SyncTarget {
        let mut t = SyncTarget::plain("T", Path::new(path), "rom_keyed", "");
        t.save_dir = save_dir.map(PathBuf::from);
        t
    }

    #[cfg(unix)]
    #[test]
    fn folders_of_maps_canonical_event_paths_of_a_symlinked_folder() {
        let dir = std::env::temp_dir().join(format!("waystone-roots-{}", std::process::id()));
        let real = dir.join("real");
        let link = dir.join("link");
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let roots = root_map(&[target(link.to_str().unwrap(), None)]);
        let canonical_event = real.canonicalize().unwrap().join("zelda.sav");
        assert_eq!(
            folders_of(&roots, &canonical_event),
            BTreeSet::from([link.clone()]),
            "an event under the resolved path maps to the configured folder"
        );
        assert_eq!(
            folders_of(&roots, &link.join("zelda.sav")),
            BTreeSet::from([link])
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folders_of_maps_a_path_to_every_target_folder_holding_it() {
        let targets = root_map(&[
            target("/roms", None),
            target("/roms/gba", None),
            target("/games/ds", Some("/emu/saves/ds")),
            target("/emu", None),
        ]);
        assert_eq!(
            folders_of(&targets, Path::new("/roms/gba/zelda.sav")),
            BTreeSet::from([p("/roms"), p("/roms/gba")]),
            "nested sources both read the file"
        );
        assert_eq!(
            folders_of(&targets, Path::new("/roms/snes/mario.srm")),
            BTreeSet::from([p("/roms")])
        );
        assert_eq!(
            folders_of(&targets, Path::new("/emu/saves/ds/pokemon.sav")),
            BTreeSet::from([p("/emu"), p("/games/ds")]),
            "a save_dir outside the folder maps to the target's folder"
        );
        assert!(folders_of(&targets, Path::new("/home/user/notes.txt")).is_empty());
        assert!(
            folders_of(&targets, Path::new("/romsextra/x.sav")).is_empty(),
            "a prefix is a whole path component"
        );
    }
}
