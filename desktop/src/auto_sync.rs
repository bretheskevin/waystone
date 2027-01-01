//! Automatic sync, shared by the app and `waystone watch`: pushes a source folder once its saves
//! stopped changing, and runs one full two-way sync when the service starts. The shell provides
//! the session, the busy claim and the progress sink through `AutoSyncHost`.

use crate::SessionCreds;
use crate::actions;
use crate::config::{SyncTarget, WaystoneConfig};
use crate::sync_run::{RunMode, Selection};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::future::Future;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use waystone_core::adapters::watched_paths;
use waystone_sync::engine::{SyncProgressSink, SyncSummary};

/// What a shell (the app, `waystone watch`) provides to the runner.
pub trait AutoSyncHost: Send + Sync {
    /// Held for one batch and dropped inside the runtime, so it must drop `SessionCreds` off it
    /// (both shells: `HeldSession`).
    type Session: std::ops::Deref<Target = SessionCreds> + Send + Sync;
    /// The busy claim held while a batch writes (GUI: BusyGuard, CLI: Option<SyncLock>).
    type Claim: Send;
    type Sink: SyncProgressSink + Send + Sync + 'static;
    /// GUI: the auto_sync switch. Default true.
    fn enabled(&self) -> bool {
        true
    }
    /// Ok(None): locked or offline, retried with the backoff. Err: fatal, the runner returns it.
    fn session(&self) -> impl Future<Output = anyhow::Result<Option<Self::Session>>> + Send;
    /// None: another sync holds the slot (retried after BUSY_RETRY).
    fn claim(&self) -> Option<Self::Claim>;
    fn config(&self) -> impl Future<Output = WaystoneConfig> + Send;
    fn sink(&self) -> Arc<Self::Sink>;
    /// After each run, once the claim of the batch's last run is dropped (GUI: `sync://finished`).
    fn finished(&self, sink: &Self::Sink, summary: &SyncSummary);
    /// A run that `worth_noticing` (GUI: notification while hidden; CLI: a warn line).
    fn notice(&self, summary: &SyncSummary);
}

/// The service's state: the scheduler, the folder watcher, and the runner's wake-up (folder
/// events, `set_watched`, `retry_now`, `stop`).
pub struct AutoSync {
    scheduler: Mutex<Scheduler>,
    watcher: Mutex<Option<RecommendedWatcher>>,
    wake: Notify,
    stopping: AtomicBool,
}

/// Locks `mutex` even when a panic poisoned it: the scheduler and the watcher stay consistent.
fn relock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl AutoSync {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            scheduler: Mutex::new(Scheduler::new()),
            watcher: Mutex::new(None),
            wake: Notify::new(),
            stopping: AtomicBool::new(false),
        })
    }

    fn scheduler(&self) -> MutexGuard<'_, Scheduler> {
        relock(&self.scheduler)
    }

    /// Follows the sources: watches their folders when `watching` (else none), drops pending
    /// changes of removed sources and lifts a retry delay (the server, the sources or the
    /// session may have changed). Blocking: it walks every folder tree.
    fn set_watched(self: &Arc<Self>, targets: &[SyncTarget], watching: bool) {
        let watcher = if watching {
            self.watch(targets)
        } else {
            log::info!("[saves] auto sync off: no folder watched");
            None
        };
        // The old watcher (if any) stops when dropped, outside the lock.
        let old = std::mem::replace(&mut *relock(&self.watcher), watcher);
        drop(old);
        let folders: BTreeSet<PathBuf> = targets.iter().map(|t| t.path.clone()).collect();
        self.scheduler().forget_except(&folders);
        self.retry_now();
    }

    /// `set_watched` from async code, on a blocking thread (it walks every folder tree).
    pub async fn follow(self: &Arc<Self>, targets: Vec<SyncTarget>, watching: bool) {
        let service = Arc::clone(self);
        let followed =
            tokio::task::spawn_blocking(move || service.set_watched(&targets, watching)).await;
        if let Err(e) = followed {
            log::error!("[saves] updating the folder watches failed: {e}");
        }
    }

    /// Lifts a retry delay and wakes the runner (a session was just unlocked).
    pub fn retry_now(&self) {
        self.scheduler().retry_now();
        log::info!("[sync] auto sync: retrying now");
        self.wake.notify_one();
    }

    /// Asks the runner to return once its current batch (if any) ends.
    pub fn stop(&self) {
        log::info!("[sync] auto sync: stop requested");
        self.stopping.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// Watches what every target's adapter reads in its folder, and its save folder
    /// (`watch_plan`); events outside it are dropped (`root_map`). None when no watcher could be
    /// built.
    fn watch(self: &Arc<Self>, targets: &[SyncTarget]) -> Option<RecommendedWatcher> {
        // Weak: the watcher lives in the service, a strong reference would keep it alive forever.
        let service: Weak<AutoSync> = Arc::downgrade(self);
        let roots = root_map(targets);
        let watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
                Ok(event) => {
                    if let Some(service) = service.upgrade() {
                        service.on_event(&roots, event);
                    }
                }
                Err(e) => log::warn!("[saves] folder watch error: {e}"),
            });
        let mut watcher = match watcher {
            Ok(w) => w,
            Err(e) => {
                log::error!("[saves] starting the folder watcher failed: {e}");
                return None;
            }
        };
        for (path, mode) in watch_plan(targets) {
            match watcher.watch(&path, mode) {
                Ok(()) => log::info!("[saves] watching {} ({mode:?})", path.display()),
                Err(e) => log::warn!("[saves] watching {} ({mode:?}) failed: {e}", path.display()),
            }
        }
        Some(watcher)
    }

    /// A file event (on the watcher's thread): marks its target folder changed and wakes the
    /// runner.
    fn on_event(&self, roots: &[(PathBuf, PathBuf)], event: notify::Event) {
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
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
            let mut scheduler = self.scheduler();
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
        self.wake.notify_one();
    }

    /// The runner: takes due batches one at a time, sleeping until the next one or a wake-up.
    /// Returns Ok once stopped, or the host's fatal session error.
    pub async fn run<H: AutoSyncHost>(&self, host: &H) -> anyhow::Result<()> {
        log::info!("[sync] auto sync runner started");
        // Sources whose conflicts were notified, until a run of theirs ends without conflicts.
        let mut notified_conflicts: HashSet<SyncTarget> = HashSet::new();
        loop {
            if self.is_stopping() {
                log::info!("[sync] auto sync stopped");
                return Ok(());
            }
            if !host.enabled() {
                log::info!("[sync] auto sync off: runner idle");
                self.wake.notified().await;
                continue;
            }
            let now = Instant::now();
            let batch = self.scheduler().next_batch(now);
            let Some(batch) = batch else {
                let wait = self.scheduler().next_wake(now);
                match wait {
                    Some(wait) => {
                        tokio::select! {
                            () = tokio::time::sleep(wait) => {}
                            () = self.wake.notified() => {}
                        }
                    }
                    None => self.wake.notified().await,
                }
                continue;
            };
            log::info!("[sync] auto sync batch start: {batch:?}");
            let outcome = match run_batch(host, &batch, &mut notified_conflicts).await {
                Ok(outcome) => outcome,
                Err(e) => {
                    log::error!("[sync] auto sync: fatal: {e:#}");
                    return Err(e);
                }
            };
            let retry = self.scheduler().finish(batch, outcome, Instant::now());
            match retry {
                None => log::info!("[sync] auto sync batch done ({outcome:?})"),
                Some(wait) => log::info!(
                    "[sync] auto sync batch {outcome:?}: retry in {}s",
                    wait.as_secs()
                ),
            }
        }
    }
}

/// One batch; Err only for the host's fatal session error.
async fn run_batch<H: AutoSyncHost>(
    host: &H,
    batch: &Batch,
    notified_conflicts: &mut HashSet<SyncTarget>,
) -> anyhow::Result<Outcome> {
    let Some(creds) = host.session().await? else {
        log::info!("[net] auto sync: no session (locked or offline), will retry");
        return Ok(Outcome::Locked);
    };
    let Some(claim) = host.claim() else {
        log::info!("[sync] auto sync: another sync or restore is running, will retry");
        return Ok(Outcome::Busy);
    };
    let config = host.config().await;
    let runs = runs_of(batch, &config);
    let total = runs.len();
    let mut claim = Some(claim);
    for (n, (source, selection, mode)) in runs.into_iter().enumerate() {
        let sink = host.sink();
        log::info!(
            "[sync] auto sync run {}/{total}: {selection:?} {mode:?}",
            n + 1
        );
        // run_sync drops its clone on a blocking thread; the host's session type drops `creds`.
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
            // Freed before the batch's last `finished`: a shell may start a sync as soon as it
            // hears it.
            drop(claim.take());
        }
        host.finished(&sink, &summary);
        if let Some(outcome) = end {
            return Ok(outcome);
        }
        if worth_noticing(source.as_ref(), &summary, notified_conflicts) {
            host.notice(&summary);
        } else if summary.conflicts > 0 {
            log::info!("[sync] auto sync: conflicts already notified, not again");
        }
    }
    Ok(Outcome::Done)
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
const QUIET: Duration = Duration::from_secs(8);
/// Retry delay while a manual sync, conflict resolution or restore holds the busy slot.
const BUSY_RETRY: Duration = Duration::from_secs(5);
/// First retry delay when the server is unreachable or no session is available; doubles.
const BACKOFF_BASE: Duration = Duration::from_secs(30);
const BACKOFF_MAX: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Batch {
    /// The full two-way sync of every source, once per service start.
    Startup,
    /// Push-only runs of these target folders.
    Push(Vec<PathBuf>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Done,
    Busy,
    Offline,
    Locked,
}

/// Retry delay after `failures` earlier unreachable/locked attempts in a row.
fn backoff(failures: u32) -> Duration {
    let factor = 2u32.checked_pow(failures).unwrap_or(u32::MAX);
    BACKOFF_BASE.saturating_mul(factor).min(BACKOFF_MAX)
}

/// When automatic runs are due. Folders are keyed by the target's folder path, never by its id
/// (a list position that shifts when a source is removed). Pure: the caller passes the time.
#[derive(Debug)]
struct Scheduler {
    startup_pending: bool,
    changed: BTreeMap<PathBuf, Instant>,
    /// Last change time of the folders a running batch took, to requeue them unchanged.
    in_flight: BTreeMap<PathBuf, Instant>,
    retry_at: Option<Instant>,
    failures: u32,
}

impl Scheduler {
    fn new() -> Self {
        Self {
            startup_pending: true,
            changed: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            retry_at: None,
            failures: 0,
        }
    }

    /// Records a change in `folder`; true when the folder was not pending yet.
    fn on_change(&mut self, folder: PathBuf, now: Instant) -> bool {
        self.changed.insert(folder, now).is_none()
    }

    fn next_batch(&mut self, now: Instant) -> Option<Batch> {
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
    fn finish(&mut self, batch: Batch, outcome: Outcome, now: Instant) -> Option<Duration> {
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
    fn next_wake(&self, now: Instant) -> Option<Duration> {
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
    fn forget_except(&mut self, folders: &BTreeSet<PathBuf>) {
        self.changed.retain(|folder, _| folders.contains(folder));
    }

    /// Lifts the retry delay and restarts the backoff (the config or the session changed).
    fn retry_now(&mut self) {
        self.retry_at = None;
        self.failures = 0;
    }
}

/// The folders a target's saves live in, each with the paths under it its adapter reads (empty:
/// the whole folder): its `path`, and its whole `save_dir` when it has one.
fn roots_of(target: &SyncTarget) -> Vec<(&Path, &'static [&'static str])> {
    let mut roots = vec![(target.path.as_path(), watched_paths(&target.adapter))];
    roots.extend(target.save_dir.as_deref().map(|dir| (dir, &[][..])));
    roots
}

/// The paths read under `base`: each of `rels`, or `base` itself when there are none.
fn under(base: &Path, rels: &[&str]) -> Vec<PathBuf> {
    if rels.is_empty() {
        vec![base.to_path_buf()]
    } else {
        rels.iter().map(|rel| base.join(rel)).collect()
    }
}

/// Every read path (`roots_of`) paired with its target's folder, also under its folder's
/// canonical path and its own (a read path may sit behind a symlink of its own, e.g. Lichii's
/// `nand` moved to another disk): macOS reports events under canonical paths (symlinks resolved).
fn root_map(targets: &[SyncTarget]) -> Vec<(PathBuf, PathBuf)> {
    targets
        .iter()
        .flat_map(|t| {
            roots_of(t).into_iter().flat_map(move |(base, rels)| {
                let mut roots = under(base, rels);
                if let Some(canonical) = base.canonicalize().ok().filter(|c| c != base) {
                    roots.extend(under(&canonical, rels));
                }
                let resolved: Vec<PathBuf> =
                    roots.iter().filter_map(|r| r.canonicalize().ok()).collect();
                roots.extend(resolved);
                roots.sort();
                roots.dedup();
                roots.into_iter().map(move |root| (root, t.path.clone()))
            })
        })
        .collect()
}

/// What to watch for the read paths (`roots_of`), sorted: a folder recursively, a file through
/// its parent folder (a rename would drop a watch on the file), a missing path through its
/// deepest existing folder inside its base (recursively, until the next `set_watched`). A base
/// folder that doesn't exist is skipped; a path inside a recursive one is dropped.
fn watch_plan(targets: &[SyncTarget]) -> Vec<(PathBuf, RecursiveMode)> {
    let configured: BTreeSet<(&Path, &[&str])> = targets.iter().flat_map(roots_of).collect();
    let mut wanted: BTreeMap<PathBuf, RecursiveMode> = BTreeMap::new();
    for (base, rels) in configured {
        if !base.is_dir() {
            log::warn!("[saves] not watching {}: no such folder", base.display());
            continue;
        }
        for root in under(base, rels) {
            let (path, mode) = if root.is_dir() {
                (root, RecursiveMode::Recursive)
            } else if root.exists() {
                let Some(parent) = root.parent() else {
                    continue;
                };
                (parent.to_path_buf(), RecursiveMode::NonRecursive)
            } else {
                let ancestor = root
                    .ancestors()
                    .skip(1)
                    .take_while(|a| a.starts_with(base))
                    .find(|a| a.is_dir())
                    .unwrap_or(base);
                log::info!(
                    "[saves] {} missing yet: watching {} until it exists",
                    root.display(),
                    ancestor.display()
                );
                (ancestor.to_path_buf(), RecursiveMode::Recursive)
            };
            let entry = wanted.entry(path).or_insert(mode);
            if mode == RecursiveMode::Recursive {
                *entry = mode;
            }
        }
    }
    let recursive: Vec<PathBuf> = wanted
        .iter()
        .filter(|(_, mode)| **mode == RecursiveMode::Recursive)
        .map(|(path, _)| path.clone())
        .collect();
    wanted
        .into_iter()
        .filter(|(path, _)| !recursive.iter().any(|r| r != path && path.starts_with(r)))
        .collect()
}

/// The folders (each target's `path`) of every target whose read path (`root_map`) holds an
/// event path: nested sources may all read the changed save. Other paths (an emulator's logs)
/// are none of the adapters' business.
fn folders_of(roots: &[(PathBuf, PathBuf)], path: &Path) -> BTreeSet<PathBuf> {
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

    #[cfg(unix)]
    #[test]
    fn folders_of_maps_canonical_event_paths_of_a_symlinked_read_path() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let disk = dir.path().join("disk/nand");
        std::fs::create_dir_all(disk.join("user/save")).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::os::unix::fs::symlink(&disk, data.join("nand")).unwrap();
        let roots = root_map(&[lichii(&data)]);
        let canonical_event = disk
            .canonicalize()
            .unwrap()
            .join("user/save/0000000000000000/x");
        assert_eq!(
            folders_of(&roots, &canonical_event),
            BTreeSet::from([data]),
            "an event under the resolved save root maps to the configured folder"
        );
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

    fn lichii(path: &Path) -> SyncTarget {
        SyncTarget::plain("Lichii", path, "lichii", "switch")
    }

    #[test]
    fn folders_of_a_lichii_source_keeps_only_its_saves_and_profiles() {
        let roots = root_map(&[lichii(Path::new("/data"))]);
        for ignored in [
            "/data/log/lichii.log",
            "/data/shader/x.bin",
            "/data/sdmc/a",
            "/data/nand/system/save/8000000000000010/su/avators/other.dat",
            "/data/nand/user/saveextra/x",
        ] {
            assert!(
                folders_of(&roots, Path::new(ignored)).is_empty(),
                "{ignored} is not read by the adapter"
            );
        }
        for read in [
            "/data/nand/user/save/0000000000000000/0123456789abcdef0123456789abcdef/0100000000010000/file",
            "/data/nand/user/save/account/00112233445566778899aabbccddeeff/0100000000010000/0/file",
            "/data/nand/user/save/account",
            "/data/nand/system/save/8000000000000010/su/avators/profiles.dat",
        ] {
            assert_eq!(
                folders_of(&roots, Path::new(read)),
                BTreeSet::from([p("/data")]),
                "{read} is read by the adapter"
            );
        }
    }

    const AVATORS: &str = "nand/system/save/8000000000000010/su/avators";

    #[test]
    fn watch_plan_narrows_a_lichii_source_to_its_save_root_and_profiles_folder() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(data.join("nand/user/save")).unwrap();
        std::fs::create_dir_all(data.join(AVATORS)).unwrap();
        std::fs::write(data.join(AVATORS).join("profiles.dat"), b"p").unwrap();
        assert_eq!(
            watch_plan(&[lichii(&data)]),
            vec![
                (data.join(AVATORS), RecursiveMode::NonRecursive),
                (data.join("nand/user/save"), RecursiveMode::Recursive),
            ]
        );
    }

    #[test]
    fn watch_plan_watches_the_deepest_existing_folder_of_a_missing_save_root() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(data.join("log")).unwrap();
        assert_eq!(
            watch_plan(&[lichii(&data)]),
            vec![(data.clone(), RecursiveMode::Recursive)]
        );
    }

    #[test]
    fn watch_plan_drops_a_root_inside_another_recursive_one() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(data.join("nand/user/save")).unwrap();
        assert_eq!(
            watch_plan(&[lichii(&data)]),
            vec![(data.join("nand"), RecursiveMode::Recursive)],
            "the profiles' deepest existing folder also holds the save root"
        );
    }

    #[test]
    fn watch_plan_watches_a_whole_folder_and_skips_a_missing_one() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("roms");
        std::fs::create_dir_all(&folder).unwrap();
        let missing = dir.path().join("missing");
        assert_eq!(
            watch_plan(&[
                target(folder.to_str().unwrap(), None),
                lichii(&missing),
                target(missing.to_str().unwrap(), None),
            ]),
            vec![(folder, RecursiveMode::Recursive)]
        );
    }

    /// Waits up to 5 s for a pending change, calling `write` between polls (a new folder's
    /// watch is added asynchronously: a write racing it may go unseen, a game writes again).
    fn wait_pending(auto: &AutoSync, write: impl Fn()) {
        let deadline = Instant::now() + s(5);
        while auto.scheduler().next_wake(Instant::now()).is_none() {
            assert!(Instant::now() < deadline, "no change seen");
            write();
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn stays_quiet(auto: &AutoSync) {
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(auto.scheduler().next_wake(Instant::now()), None);
    }

    const SAVE: &str = "nand/user/save/account/00112233445566778899aabbccddeeff/0100000000010000/0";

    #[test]
    fn a_lichii_save_is_pending_while_its_log_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().canonicalize().unwrap().join("data");
        std::fs::create_dir_all(data.join("log")).unwrap();
        std::fs::create_dir_all(data.join("nand/user/save")).unwrap();
        let auto = AutoSync::new();
        *auto.scheduler() = started(Instant::now());
        auto.set_watched(&[lichii(&data)], true);
        std::fs::write(data.join("log/lichii.log"), b"log").unwrap();
        stays_quiet(&auto);
        std::fs::create_dir_all(data.join(SAVE)).unwrap();
        wait_pending(&auto, || {
            std::fs::write(data.join(SAVE).join("file"), b"save").unwrap()
        });
        let later = Instant::now() + QUIET;
        assert_eq!(
            auto.scheduler().next_batch(later),
            Some(Batch::Push(vec![data]))
        );
    }

    #[test]
    fn a_first_lichii_save_is_seen_before_its_save_root_existed() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().canonicalize().unwrap().join("data");
        std::fs::create_dir_all(data.join("log")).unwrap();
        let auto = AutoSync::new();
        *auto.scheduler() = started(Instant::now());
        auto.set_watched(&[lichii(&data)], true);
        std::fs::write(data.join("log/x"), b"log").unwrap();
        stays_quiet(&auto);
        std::fs::create_dir_all(data.join(SAVE)).unwrap();
        wait_pending(&auto, || {
            std::fs::write(data.join(SAVE).join("file"), b"save").unwrap()
        });
    }

    #[test]
    fn set_watched_drops_pending_changes_of_folders_no_longer_listed() {
        let auto = AutoSync::new();
        let t0 = Instant::now();
        {
            let mut sched = auto.scheduler();
            *sched = started(t0);
            sched.on_change(p("/a"), t0);
            sched.on_change(p("/b"), t0);
        }
        auto.set_watched(&[target("/b", None)], false);
        assert_eq!(
            auto.scheduler().next_batch(t0 + QUIET),
            Some(Batch::Push(vec![p("/b")]))
        );
    }

    #[test]
    fn set_watched_lifts_the_backoff() {
        let auto = AutoSync::new();
        let t0 = Instant::now();
        {
            let mut sched = auto.scheduler();
            let batch = sched.next_batch(t0).unwrap();
            sched.finish(batch, Outcome::Locked, t0);
        }
        auto.set_watched(&[], false);
        assert_eq!(auto.scheduler().next_batch(t0), Some(Batch::Startup));
    }

    #[test]
    fn a_watched_folder_change_becomes_pending() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_path_buf();
        let auto = AutoSync::new();
        *auto.scheduler() = started(Instant::now());
        auto.set_watched(&[target(folder.to_str().unwrap(), None)], true);
        std::fs::write(folder.join("zelda.sav"), b"save").unwrap();
        let deadline = Instant::now() + s(5);
        while auto.scheduler().next_wake(Instant::now()).is_none() {
            assert!(Instant::now() < deadline, "no change seen");
            std::thread::sleep(Duration::from_millis(20));
        }
        let later = Instant::now() + QUIET;
        assert_eq!(
            auto.scheduler().next_batch(later),
            Some(Batch::Push(vec![folder]))
        );
    }

    /// A host whose session is always locked (`fatal`: always a fatal error).
    struct FakeHost {
        fatal: bool,
        enabled: bool,
    }

    impl AutoSyncHost for FakeHost {
        type Session = Box<SessionCreds>;
        type Claim = ();
        type Sink = crate::sync_run::NoProgress;

        fn enabled(&self) -> bool {
            self.enabled
        }

        async fn session(&self) -> anyhow::Result<Option<Self::Session>> {
            if self.fatal {
                anyhow::bail!("wrong WebDAV password");
            }
            Ok(None)
        }

        fn claim(&self) -> Option<()> {
            Some(())
        }

        async fn config(&self) -> WaystoneConfig {
            WaystoneConfig::default()
        }

        fn sink(&self) -> Arc<Self::Sink> {
            Arc::new(crate::sync_run::NoProgress)
        }

        fn finished(&self, _: &Self::Sink, _: &SyncSummary) {}

        fn notice(&self, _: &SyncSummary) {}
    }

    #[tokio::test]
    async fn stop_ends_a_runner_waiting_out_its_backoff() {
        let auto = AutoSync::new();
        let host = FakeHost {
            fatal: false,
            enabled: true,
        };
        let runner = {
            let auto = auto.clone();
            tokio::spawn(async move { auto.run(&host).await })
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!runner.is_finished(), "locked: waits for the retry");
        auto.stop();
        assert!(auto.is_stopping());
        let ended = tokio::time::timeout(s(2), runner).await;
        assert!(ended.expect("stopped in time").unwrap().is_ok());
    }

    #[tokio::test]
    async fn stop_ends_an_idle_runner() {
        let auto = AutoSync::new();
        let host = FakeHost {
            fatal: false,
            enabled: false,
        };
        let runner = {
            let auto = auto.clone();
            tokio::spawn(async move { auto.run(&host).await })
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!runner.is_finished(), "off: waits for a wake-up");
        auto.stop();
        let ended = tokio::time::timeout(s(2), runner).await;
        assert!(ended.expect("stopped in time").unwrap().is_ok());
    }

    #[tokio::test]
    async fn a_fatal_session_error_ends_the_runner_with_it() {
        let auto = AutoSync::new();
        let host = FakeHost {
            fatal: true,
            enabled: true,
        };
        let err = tokio::time::timeout(s(2), auto.run(&host))
            .await
            .expect("returned in time")
            .unwrap_err();
        assert_eq!(err.to_string(), "wrong WebDAV password");
    }
}
