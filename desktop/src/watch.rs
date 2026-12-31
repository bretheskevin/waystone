//! `waystone watch`: automatic sync without the app (a systemd user service on a headless box).
//! The shared `AutoSync` engine with a host that unlocks from the keychain or the environment,
//! claims the cross-process sync lock, logs progress, and follows `config.json` edits.

use crate::SessionCreds;
use crate::auto_sync::{AutoSync, AutoSyncHost};
use crate::cli;
use crate::cli_session;
use crate::config::WaystoneConfig;
use crate::keychain::{NoKeychain, OsKeychain, SecretStore};
use crate::sync_lock::{self, SyncLock};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, mpsc};
use waystone_core::model::NormalizedSave;
use waystone_core::url::redact_userinfo;
use waystone_sync::engine::{SyncPhase, SyncProgressSink, SyncSummary};

const CONFIG_FILE: &str = "config.json";
/// Quiet time after the last `config.json` event before reloading it (editors write in steps).
const RELOAD_DEBOUNCE: Duration = Duration::from_millis(500);

/// What a `config.json` edit means for a running watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigChange {
    /// Nothing watch follows (other settings are stored silently).
    None,
    /// The sources changed: watch the new folders.
    Sources,
    /// Another server or user: the cached session is dropped too.
    Session,
}

pub fn config_change(old: &WaystoneConfig, new: &WaystoneConfig) -> ConfigChange {
    if old.server_url != new.server_url || old.username != new.username {
        ConfigChange::Session
    } else if old.targets != new.targets {
        ConfigChange::Sources
    } else {
        ConfigChange::None
    }
}

/// Drops `creds` on a blocking thread: reqwest's blocking client panics when dropped inside the
/// async runtime.
fn drop_off_runtime(creds: SessionCreds) {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            handle.spawn_blocking(move || drop(creds));
        }
        Err(_) => drop(creds),
    }
}

/// The session held for one batch; drops its creds off the runtime.
pub struct WatchSession(Option<SessionCreds>);

impl std::ops::Deref for WatchSession {
    type Target = SessionCreds;

    fn deref(&self) -> &SessionCreds {
        self.0
            .as_ref()
            .expect("a WatchSession holds creds until dropped")
    }
}

impl Drop for WatchSession {
    fn drop(&mut self) {
        if let Some(creds) = self.0.take() {
            drop_off_runtime(creds);
        }
    }
}

/// Progress of watch's runs, to the log (and so to stdout / the journal).
pub struct LogSink {
    auto: Arc<AutoSync>,
}

impl SyncProgressSink for LogSink {
    fn started(&self, total: usize) {
        log::info!("[sync] {total} item(s) to process");
    }

    fn item(&self, index: usize, total: usize, save: &NormalizedSave, phase: SyncPhase) {
        log::info!(
            "[sync] {}",
            cli::progress_line(index, total, &save.id.game.display_name, phase)
        );
    }

    fn is_cancelled(&self) -> bool {
        self.auto.is_stopping()
    }
}

struct CliHost {
    auto: Arc<AutoSync>,
    config: Mutex<WaystoneConfig>,
    session: Mutex<Option<SessionCreds>>,
    store: Box<dyn SecretStore>,
    config_dir: PathBuf,
}

impl AutoSyncHost for CliHost {
    type Session = WatchSession;
    type Claim = Option<SyncLock>;
    type Sink = LogSink;

    async fn session(&self) -> anyhow::Result<Option<WatchSession>> {
        // Held while opening: a config reload waits for it, then drops what it opened.
        let mut cached = self.session.lock().await;
        if let Some(creds) = cached.as_ref() {
            return Ok(Some(WatchSession(Some(creds.clone()))));
        }
        let cfg = self.config.lock().await.clone();
        log::info!("[vault] watch: opening a session");
        let Some(creds) = cli_session::open_headless(&cfg, self.store.as_ref()).await? else {
            return Ok(None);
        };
        log::info!("[vault] watch: session open and cached");
        *cached = Some(creds.clone());
        Ok(Some(WatchSession(Some(creds))))
    }

    fn claim(&self) -> Option<Option<SyncLock>> {
        match sync_lock::try_acquire(&self.config_dir) {
            Ok(Some(lock)) => Some(Some(lock)),
            Ok(None) => None,
            Err(e) => {
                log::warn!("[sync] watch: sync lock unavailable ({e:#}); syncing without it");
                Some(None)
            }
        }
    }

    async fn config(&self) -> WaystoneConfig {
        self.config.lock().await.clone()
    }

    fn sink(&self) -> Arc<LogSink> {
        Arc::new(LogSink {
            auto: self.auto.clone(),
        })
    }

    fn finished(&self, _sink: &LogSink, summary: &SyncSummary) {
        log::info!("[sync] run summary: {}", summary.headline());
        for message in &summary.error_messages {
            log::info!("[sync]   {message}");
        }
    }

    fn notice(&self, summary: &SyncSummary) {
        log::warn!("[sync] needs attention: {}", summary.headline());
    }
}

impl CliHost {
    /// Re-reads `config.json` after an edit (`waystone source add`, the app's settings).
    async fn reload(&self) {
        let new = match WaystoneConfig::load() {
            Ok(c) => c,
            Err(e) => {
                log::warn!("[saves] config.json unreadable ({e:#}); keeping the previous config");
                return;
            }
        };
        let change = {
            let mut cfg = self.config.lock().await;
            let change = config_change(&cfg, &new);
            *cfg = new.clone();
            change
        };
        log::info!(
            "[saves] config reloaded: {change:?}, {} source(s)",
            new.targets.len()
        );
        if change == ConfigChange::None {
            return;
        }
        if change == ConfigChange::Session {
            if let Some(old) = self.session.lock().await.take() {
                log::info!("[vault] watch: server or user changed, session dropped");
                drop_off_runtime(old);
            }
            log::info!(
                "[vault] watch: now syncing with {}",
                redact_userinfo(&new.server_url)
            );
        }
        watch_sources(&self.auto, new.targets).await;
        self.auto.retry_now();
    }
}

/// `set_watched` off the async workers (it walks every folder tree).
async fn watch_sources(auto: &Arc<AutoSync>, targets: Vec<crate::config::SyncTarget>) {
    let auto = auto.clone();
    if let Err(e) = tokio::task::spawn_blocking(move || auto.set_watched(&targets, true)).await {
        log::error!("[saves] watch: updating the folder watches failed: {e}");
    }
}

/// Watches the config folder; sends one message per `config.json` event. None when no watcher
/// could be built (watch then keeps its first config).
fn watch_config(dir: &Path, tx: mpsc::UnboundedSender<()>) -> Option<RecommendedWatcher> {
    let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // No log for other files: the log file itself lives in this folder.
        let Ok(event) = event else { return };
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        if event
            .paths
            .iter()
            .any(|p| p.file_name().is_some_and(|n| n == CONFIG_FILE))
        {
            let _ = tx.send(());
        }
    });
    let mut watcher = match watcher {
        Ok(w) => w,
        Err(e) => {
            log::warn!(
                "[saves] watch: config watcher failed ({e}); config.json edits need a restart"
            );
            return None;
        }
    };
    match watcher.watch(dir, RecursiveMode::NonRecursive) {
        Ok(()) => {
            log::info!(
                "[saves] watch: following {}",
                dir.join(CONFIG_FILE).display()
            );
            Some(watcher)
        }
        Err(e) => {
            log::warn!(
                "[saves] watch: watching {} failed ({e}); config.json edits need a restart",
                dir.display()
            );
            None
        }
    }
}

/// Reloads the config once its events stopped for `RELOAD_DEBOUNCE`.
async fn reload_loop(host: Arc<CliHost>, mut rx: mpsc::UnboundedReceiver<()>) {
    while rx.recv().await.is_some() {
        loop {
            match tokio::time::timeout(RELOAD_DEBOUNCE, rx.recv()).await {
                Ok(Some(())) => continue,
                Ok(None) => return,
                Err(_) => break,
            }
        }
        log::info!("[saves] watch: config.json changed, reloading");
        host.reload().await;
    }
}

/// Waits for Ctrl-C, logging (and pending forever) when it cannot be listened to.
async fn ctrl_c() {
    if let Err(e) = tokio::signal::ctrl_c().await {
        log::warn!("[sync] watch: cannot listen for Ctrl-C ({e})");
        std::future::pending::<()>().await;
    }
}

#[cfg(unix)]
async fn next_signal(term: &mut Option<tokio::signal::unix::Signal>) -> &'static str {
    match term {
        Some(term) => tokio::select! {
            () = ctrl_c() => "SIGINT",
            _ = term.recv() => "SIGTERM",
        },
        None => {
            ctrl_c().await;
            "SIGINT"
        }
    }
}

/// First SIGINT/SIGTERM: stop after the current run. Second: exit now.
fn handle_signals(auto: Arc<AutoSync>) {
    tokio::spawn(async move {
        #[cfg(unix)]
        let mut term =
            match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                Ok(s) => Some(s),
                Err(e) => {
                    log::warn!("[sync] watch: cannot listen for SIGTERM ({e})");
                    None
                }
            };
        let mut stopping = false;
        loop {
            #[cfg(unix)]
            let name = next_signal(&mut term).await;
            #[cfg(not(unix))]
            let name = {
                ctrl_c().await;
                "SIGINT"
            };
            if stopping {
                log::warn!("[sync] watch: {name} again, exiting now");
                std::process::exit(130);
            }
            stopping = true;
            log::info!("[sync] watch: stop requested ({name}), finishing the current run");
            auto.stop();
        }
    });
}

/// `waystone watch`: a full sync at start, then pushes changed saves until stopped. Err: a fatal
/// problem (no server, missing or wrong credentials); offline is retried.
pub async fn run(no_keychain: bool) -> anyhow::Result<()> {
    let config_dir = WaystoneConfig::config_dir()?;
    let cfg = WaystoneConfig::load()?;
    if cfg.server_url.is_empty() {
        log::error!("[sync] watch: no server configured");
        anyhow::bail!(cli_session::NO_SERVER);
    }
    log::info!(
        "[sync] watch start: {} source(s), server {}, keychain {}",
        cfg.targets.len(),
        redact_userinfo(&cfg.server_url),
        if no_keychain { "off" } else { "on" }
    );
    log::info!(
        "[sync] watch: the auto_sync setting ({}) is the app's; watch syncs regardless",
        cfg.auto_sync
    );
    if cfg.targets.is_empty() {
        log::warn!("[saves] no sources yet: add one with `waystone source add --path <folder>`");
    }
    let auto = AutoSync::new();
    let store: Box<dyn SecretStore> = if no_keychain {
        Box::new(NoKeychain)
    } else {
        Box::new(OsKeychain)
    };
    let targets = cfg.targets.clone();
    let host = Arc::new(CliHost {
        auto: auto.clone(),
        config: Mutex::new(cfg),
        session: Mutex::new(None),
        store,
        config_dir: config_dir.clone(),
    });
    handle_signals(auto.clone());
    let (tx, rx) = mpsc::unbounded_channel();
    let config_watcher = watch_config(&config_dir, tx);
    let reloader = tokio::spawn(reload_loop(host.clone(), rx));
    watch_sources(&auto, targets).await;

    let result = auto.run(host.as_ref()).await;

    drop(config_watcher);
    reloader.abort();
    if let Some(creds) = host.session.lock().await.take() {
        drop_off_runtime(creds);
    }
    match &result {
        Ok(()) => log::info!("[sync] watch stopped"),
        Err(e) => log::error!("[sync] watch stopped: {e:#}"),
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{SyncTarget, WaystoneConfig};
    use std::path::Path;

    fn config() -> WaystoneConfig {
        WaystoneConfig {
            server_url: "http://a".into(),
            username: Some("bob".into()),
            targets: vec![SyncTarget::plain("GBA", Path::new("/gba"), "mgba", "gba")],
            ..Default::default()
        }
    }

    #[test]
    fn the_same_config_is_no_change() {
        let c = config();
        assert_eq!(config_change(&c, &c.clone()), ConfigChange::None);
    }

    #[test]
    fn an_added_source_changes_the_sources() {
        let old = config();
        let mut new = old.clone();
        new.targets.push(SyncTarget::plain(
            "Lichii",
            Path::new("/l"),
            "lichii",
            "switch",
        ));
        assert_eq!(config_change(&old, &new), ConfigChange::Sources);
    }

    #[test]
    fn another_server_or_user_changes_the_session() {
        let old = config();
        let mut server = old.clone();
        server.server_url = "http://b".into();
        server.targets.clear();
        assert_eq!(config_change(&old, &server), ConfigChange::Session);
        let mut user = old.clone();
        user.username = None;
        assert_eq!(config_change(&old, &user), ConfigChange::Session);
    }

    #[test]
    fn other_settings_are_no_change() {
        let old = config();
        let mut new = old.clone();
        new.safety_backup = !old.safety_backup;
        new.auto_sync = !old.auto_sync;
        assert_eq!(config_change(&old, &new), ConfigChange::None);
    }

    #[test]
    fn the_log_sink_is_cancelled_once_watch_stops() {
        let auto = AutoSync::new();
        let sink = LogSink { auto: auto.clone() };
        assert!(!sink.is_cancelled());
        auto.stop();
        assert!(sink.is_cancelled());
    }
}
