//! Automatic sync in the GUI: the shared engine (`waystone_desktop::auto_sync`) run with the
//! app's session, busy slot, progress events and notifications.

use crate::background;
use crate::commands::restore_into;
use crate::progress::TauriSink;
use crate::state::{AppState, BusyGuard, HeldSession};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use waystone_desktop::auto_sync::{AutoSync, AutoSyncHost};
use waystone_desktop::config::WaystoneConfig;
use waystone_sync::engine::SyncSummary;

/// The service's state, managed by Tauri.
pub struct GuiAutoSync {
    engine: Arc<AutoSync>,
    /// Held through `reconfigure`, so a slower call never installs the watcher of an older config.
    reconfiguring: tokio::sync::Mutex<()>,
}

/// What the engine runs with in the GUI.
struct GuiHost(AppHandle);

impl GuiHost {
    fn state(&self) -> tauri::State<'_, AppState> {
        self.0.state::<AppState>()
    }
}

impl AutoSyncHost for GuiHost {
    type Session = HeldSession;
    type Claim = BusyGuard;
    type Sink = TauriSink;

    fn enabled(&self) -> bool {
        self.state().auto_sync_on()
    }

    /// The unlocked session, else the keychain's; None when locked or offline (never fatal).
    async fn session(&self) -> anyhow::Result<Option<HeldSession>> {
        let state = self.state();
        if let Some(held) = state.held_session().await {
            return Ok(Some(held));
        }
        match restore_into(&state).await {
            Ok(s) if s.unlocked => Ok(state.held_session().await),
            Ok(_) => Ok(None),
            Err(e) => {
                log::warn!("[net] auto sync: session restore failed: {e}");
                Ok(None)
            }
        }
    }

    fn claim(&self) -> Option<BusyGuard> {
        self.state().claim_busy()
    }

    async fn config(&self) -> WaystoneConfig {
        self.state().config.lock().await.clone()
    }

    fn sink(&self) -> Arc<TauriSink> {
        TauriSink::for_run(self.0.clone(), &self.state().sync_cancel, true)
    }

    fn finished(&self, sink: &TauriSink, summary: &SyncSummary) {
        sink.finished(summary);
    }

    /// Notifies errors and skipped conflicts while the window is hidden.
    fn notice(&self, summary: &SyncSummary) {
        if let Some((title, body)) = background::notice_of(summary) {
            background::notify_if_hidden(&self.0, &title, &body);
        }
    }
}

/// Starts the service: manages its state and spawns the runner, which watches the configured
/// folders and runs the startup sync first.
pub fn start(app: AppHandle) {
    let engine = AutoSync::new();
    app.manage(GuiAutoSync {
        engine: Arc::clone(&engine),
        reconfiguring: tokio::sync::Mutex::new(()),
    });
    log::info!("[sync] auto sync service starting");
    tauri::async_runtime::spawn(async move {
        reconfigure(&app).await;
        match engine.run(&GuiHost(app)).await {
            Ok(()) => log::info!("[sync] auto sync runner ended"),
            Err(e) => log::error!("[sync] auto sync runner ended: {e:#}"),
        }
    });
}

/// Follows the saved config: the auto sync switch, the watched folders, pending changes of
/// removed sources. Also lifts a retry delay: the server, the sources or the session may have
/// changed.
pub async fn reconfigure(app: &AppHandle) {
    let Some(service) = app.try_state::<GuiAutoSync>() else {
        log::warn!("[sync] auto sync reconfigure: service not started");
        return;
    };
    let _reconfiguring = service.reconfiguring.lock().await;
    let state = app.state::<AppState>();
    let config = state.config.lock().await.clone();
    state.set_auto_sync(config.auto_sync);
    let folders: BTreeSet<PathBuf> = config.targets.iter().map(|t| t.path.clone()).collect();
    // Watching walks every folder tree: off the async workers.
    let engine = Arc::clone(&service.engine);
    let targets = config.targets.clone();
    let watching = config.auto_sync;
    let watched =
        tauri::async_runtime::spawn_blocking(move || engine.set_watched(&targets, watching)).await;
    if let Err(e) = watched {
        log::error!("[saves] the folder watcher task failed: {e}");
    }
    log::info!(
        "[sync] auto sync reconfigured (on={}, {} source(s))",
        config.auto_sync,
        folders.len()
    );
}

/// Lifts a retry delay and wakes the runner (a session was just unlocked).
pub fn retry_now(app: &AppHandle) {
    let Some(service) = app.try_state::<GuiAutoSync>() else {
        log::info!("[sync] auto sync retry: service not started");
        return;
    };
    service.engine.retry_now();
}
