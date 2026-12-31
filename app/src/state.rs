//! Process-wide GUI state managed by Tauri.
//!
//! reqwest's blocking client panics when its last handle is dropped inside the async runtime,
//! so every `SessionCreds` leaving this state (replaced, cleared, or a command's clone going out
//! of scope through `HeldSession`) is dropped on a blocking thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use waystone_desktop::SessionCreds;
use waystone_desktop::config::{SyncTarget, WaystoneConfig};
use waystone_desktop::keychain::{self, SecretStore};
use waystone_desktop::sync_lock::{self, SyncLock};

pub struct AppState {
    pub config: tokio::sync::Mutex<WaystoneConfig>,
    pub config_path: PathBuf,
    pub session: tokio::sync::RwLock<Option<SessionCreds>>,
    pub store: Arc<dyn SecretStore>,
    pub sync_cancel: Arc<AtomicBool>,
    /// Held while a keychain session is restored or forgotten, so the auto sync service and the
    /// window's `session_restore` never restore at the same time, nor over a logout.
    pub restore_lock: tokio::sync::Mutex<()>,
    busy: Arc<AtomicBool>,
    auto_sync: AtomicBool,
    art_cache: Mutex<HashMap<ArtKey, Option<String>>>,
}

/// What a game's art depends on: the target's adapter and folder, and the save. Not the target
/// id, an index that another target takes over when one is removed.
type ArtKey = (String, PathBuf, String);

fn art_key(target: &SyncTarget, group_key: &str) -> ArtKey {
    (
        target.adapter.clone(),
        target.path.clone(),
        group_key.to_string(),
    )
}

/// Drops session creds off the async runtime (see the module doc).
pub fn drop_off_runtime(creds: SessionCreds) {
    tauri::async_runtime::spawn_blocking(move || drop(creds));
}

/// A command's clone of the session; dropped on a blocking thread.
#[derive(Clone)]
pub struct HeldSession(Option<SessionCreds>);

impl std::ops::Deref for HeldSession {
    type Target = SessionCreds;
    fn deref(&self) -> &SessionCreds {
        // Only `drop` empties the option.
        self.0
            .as_ref()
            .expect("HeldSession is filled until dropped")
    }
}

impl Drop for HeldSession {
    fn drop(&mut self) {
        if let Some(creds) = self.0.take() {
            drop_off_runtime(creds);
        }
    }
}

/// The claimed one-at-a-time slot (`AppState::claim_busy`) and the cross-process sync lock it
/// holds (None when the lock file could not be used); dropping it frees both.
pub struct BusyGuard {
    busy: Arc<AtomicBool>,
    _lock: Option<SyncLock>,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.busy.store(false, Ordering::SeqCst);
        log::info!("[sync] busy slot released");
    }
}

impl AppState {
    pub fn new(config: WaystoneConfig, config_path: PathBuf, store: Arc<dyn SecretStore>) -> Self {
        let auto_sync = config.auto_sync;
        Self {
            config: tokio::sync::Mutex::new(config),
            config_path,
            session: tokio::sync::RwLock::new(None),
            store,
            sync_cancel: Arc::new(AtomicBool::new(false)),
            restore_lock: tokio::sync::Mutex::new(()),
            busy: Arc::new(AtomicBool::new(false)),
            auto_sync: AtomicBool::new(auto_sync),
            art_cache: Mutex::new(HashMap::new()),
        }
    }

    /// Syncs, conflict resolutions and restores write the same local saves and server heads, so
    /// one runs at a time (the TUI blocked every action while one ran), in this process and
    /// across Waystone processes (`waystone watch`, through the sync lock in the config folder).
    /// None while one runs.
    pub fn claim_busy(&self) -> Option<BusyGuard> {
        if self
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            log::info!("[sync] busy: a sync or restore is already running here");
            return None;
        }
        let lock = match sync_lock::try_acquire(self.log_dir()) {
            Ok(Some(lock)) => Some(lock),
            Ok(None) => {
                self.busy.store(false, Ordering::SeqCst);
                log::info!("[sync] busy: another Waystone process is syncing");
                return None;
            }
            Err(e) => {
                // Never block the GUI on a lock-file I/O error.
                log::warn!("[sync] sync lock unavailable ({e:#}); continuing without it");
                None
            }
        };
        log::info!(
            "[sync] busy slot claimed (sync lock held: {})",
            lock.is_some()
        );
        Some(BusyGuard {
            busy: Arc::clone(&self.busy),
            _lock: lock,
        })
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    pub fn auto_sync_on(&self) -> bool {
        self.auto_sync.load(Ordering::SeqCst)
    }

    pub fn set_auto_sync(&self, on: bool) {
        let was = self.auto_sync.swap(on, Ordering::SeqCst);
        log::info!(
            "[sync] auto sync {} (was {was})",
            if on { "on" } else { "off" }
        );
    }

    pub fn log_dir(&self) -> &Path {
        self.config_path.parent().unwrap_or(Path::new("."))
    }

    pub async fn held_session(&self) -> Option<HeldSession> {
        self.session
            .read()
            .await
            .clone()
            .map(|c| HeldSession(Some(c)))
    }

    /// Swaps the session; the previous one is dropped on a blocking thread.
    pub async fn replace_session(&self, next: Option<SessionCreds>) {
        let unlocked = next.is_some();
        let old = std::mem::replace(&mut *self.session.write().await, next);
        log::info!(
            "[vault] session {} (had one: {})",
            if unlocked { "set" } else { "cleared" },
            old.is_some()
        );
        if let Some(old) = old {
            drop_off_runtime(old);
        }
    }

    /// Clears the keychain session and drops the in-memory one. Waits for a restore in progress
    /// (`restore_lock`), which would otherwise bring the forgotten session back once it ends.
    pub async fn forget_session(&self) {
        let _restoring = self.restore_lock.lock().await;
        if let Err(e) = keychain::clear_session(self.store.as_ref()) {
            log::warn!("[vault] clearing the keychain session failed: {e:#}");
        }
        self.replace_session(None).await;
    }

    pub fn save_config(&self, config: &WaystoneConfig) -> anyhow::Result<()> {
        match config.save_to(&self.config_path) {
            Ok(()) => {
                log::info!("[ui] config saved to {}", self.config_path.display());
                Ok(())
            }
            Err(e) => {
                log::warn!(
                    "[ui] saving config to {} failed: {e:#}",
                    self.config_path.display()
                );
                Err(e)
            }
        }
    }

    pub fn cached_art(&self, target: &SyncTarget, group_key: &str) -> Option<Option<String>> {
        self.art_cache
            .lock()
            .ok()?
            .get(&art_key(target, group_key))
            .cloned()
    }

    pub fn cache_art(&self, target: &SyncTarget, group_key: &str, art: Option<String>) {
        if let Ok(mut cache) = self.art_cache.lock() {
            cache.insert(art_key(target, group_key), art);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use waystone_desktop::keychain::OsKeychain;

    /// A keychain holding nothing, so a test never touches the OS one.
    struct EmptyStore;

    impl SecretStore for EmptyStore {
        fn get(&self, _key: &str) -> anyhow::Result<Option<String>> {
            Ok(None)
        }
        fn set(&self, _key: &str, _value: &str) -> anyhow::Result<()> {
            Ok(())
        }
        fn delete(&self, _key: &str) -> anyhow::Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn forgetting_the_session_waits_for_a_restore_in_progress() {
        let state = Arc::new(AppState::new(
            WaystoneConfig::default(),
            PathBuf::from("/c/config.json"),
            Arc::new(EmptyStore),
        ));
        let restoring = state.restore_lock.lock().await;
        let forgetting = tokio::spawn({
            let state = Arc::clone(&state);
            async move { state.forget_session().await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!forgetting.is_finished(), "waits until the restore ends");
        drop(restoring);
        forgetting.await.unwrap();
    }

    #[test]
    fn art_is_cached_per_target_folder_not_per_target_id() {
        let state = AppState::new(
            WaystoneConfig::default(),
            PathBuf::from("/c/config.json"),
            Arc::new(OsKeychain),
        );
        let ds = SyncTarget::plain("DS", Path::new("/roms/ds"), "rom_keyed", "");
        let other = SyncTarget::plain("DS", Path::new("/roms/other"), "rom_keyed", "");
        state.cache_art(&ds, "nds/A/battery", Some("data:a".into()));
        assert_eq!(
            state.cached_art(&ds, "nds/A/battery"),
            Some(Some("data:a".into()))
        );
        assert_eq!(state.cached_art(&other, "nds/A/battery"), None);
    }

    #[test]
    fn auto_sync_starts_from_the_config_and_can_be_switched() {
        let off = WaystoneConfig {
            auto_sync: false,
            ..Default::default()
        };
        let state = AppState::new(off, PathBuf::from("/c/config.json"), Arc::new(OsKeychain));
        assert!(!state.auto_sync_on());
        state.set_auto_sync(true);
        assert!(state.auto_sync_on());
        let on = AppState::new(
            WaystoneConfig::default(),
            PathBuf::from("/c/config.json"),
            Arc::new(OsKeychain),
        );
        assert!(on.auto_sync_on(), "on by default");
    }

    #[test]
    fn one_busy_claim_at_a_time_until_it_is_dropped() {
        let state = AppState::new(
            WaystoneConfig::default(),
            PathBuf::from("/c/config.json"),
            Arc::new(OsKeychain),
        );
        let first = state.claim_busy().expect("the slot starts free");
        assert!(state.is_busy());
        assert!(state.claim_busy().is_none(), "a second claim must wait");
        drop(first);
        assert!(!state.is_busy());
        assert!(
            state.claim_busy().is_some(),
            "a dropped claim frees the slot"
        );
    }

    #[test]
    fn a_claim_waits_while_another_process_holds_the_sync_lock() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(
            WaystoneConfig::default(),
            dir.path().join("config.json"),
            Arc::new(EmptyStore),
        );
        let other = waystone_desktop::sync_lock::try_acquire(dir.path())
            .unwrap()
            .expect("the lock starts free");
        assert!(state.claim_busy().is_none(), "the other process syncs");
        assert!(!state.is_busy(), "a refused claim frees the slot");
        drop(other);
        let claim = state.claim_busy().expect("the lock was released");
        assert!(state.is_busy());
        drop(claim);
        assert!(
            waystone_desktop::sync_lock::try_acquire(dir.path())
                .unwrap()
                .is_some(),
            "a dropped claim releases the sync lock"
        );
    }
}
