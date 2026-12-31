//! The shared sync lock: an OS file lock on `<config dir>/sync.lock`, held for one run by every
//! operation that writes saves or the server head (the app's busy slot, `waystone watch`
//! batches, writing CLI commands), so two Waystone processes never write the same saves at once.

use anyhow::Context;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

pub const LOCK_FILE: &str = "sync.lock";

/// The held lock; released on drop (closing the file).
pub struct SyncLock {
    file: File,
}

impl Drop for SyncLock {
    fn drop(&mut self) {
        // Closing the file releases the lock; unlocking first makes it explicit.
        let _ = self.file.unlock();
        log::info!("[sync] sync lock released");
    }
}

/// Takes the lock in `dir` (created if needed); None when another process holds it.
pub fn try_acquire(dir: &Path) -> anyhow::Result<Option<SyncLock>> {
    let path = dir.join(LOCK_FILE);
    std::fs::create_dir_all(dir)
        .with_context(|| format!("creating the sync lock folder {}", dir.display()))?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .with_context(|| format!("opening the sync lock {}", path.display()))?;
    match file.try_lock() {
        Ok(()) => {
            log::info!("[sync] sync lock acquired");
            Ok(Some(SyncLock { file }))
        }
        Err(TryLockError::WouldBlock) => {
            log::info!("[sync] sync lock held by another Waystone process");
            Ok(None)
        }
        Err(TryLockError::Error(e)) => {
            log::warn!("[sync] sync lock {} failed (err={e})", path.display());
            Err(e).with_context(|| format!("locking {}", path.display()))
        }
    }
}

/// `try_acquire` for a run that must not be blocked by the lock file itself: None when another
/// process holds the lock; Some(None) when the lock file cannot be used (warned, the run goes on
/// without it).
pub fn claim(dir: &Path) -> Option<Option<SyncLock>> {
    match try_acquire(dir) {
        Ok(lock) => lock.map(Some),
        Err(e) => {
            log::warn!("[sync] sync lock unavailable ({e:#}); going on without it");
            Some(None)
        }
    }
}

/// A writing operation found the sync lock held by another Waystone process.
#[derive(Debug)]
pub struct AnotherSyncRunning;

impl std::fmt::Display for AnotherSyncRunning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "Another Waystone (the app or `waystone watch`) is syncing right now. \
             Try again in a moment.",
        )
    }
}

impl std::error::Error for AnotherSyncRunning {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_acquire_waits_for_the_first_to_drop() {
        let dir = tempfile::tempdir().unwrap();
        let first = try_acquire(dir.path()).unwrap();
        assert!(first.is_some());
        assert!(
            try_acquire(dir.path()).unwrap().is_none(),
            "held by the first"
        );
        drop(first);
        assert!(try_acquire(dir.path()).unwrap().is_some(), "released");
    }

    #[test]
    fn a_missing_dir_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a/b");
        assert!(try_acquire(&nested).unwrap().is_some());
        assert!(nested.join(LOCK_FILE).is_file());
    }

    #[test]
    fn claim_is_none_while_held_and_goes_on_without_an_unusable_lock_file() {
        let dir = tempfile::tempdir().unwrap();
        let held = claim(dir.path())
            .expect("free")
            .expect("the lock file is usable");
        assert!(claim(dir.path()).is_none(), "held by the first claim");
        drop(held);
        let blocker = dir.path().join("a-file");
        std::fs::write(&blocker, b"").unwrap();
        assert!(
            matches!(claim(&blocker), Some(None)),
            "a lock folder that cannot be created does not block the run"
        );
    }

    #[test]
    fn another_sync_running_explains_itself() {
        assert_eq!(
            AnotherSyncRunning.to_string(),
            "Another Waystone (the app or `waystone watch`) is syncing right now. Try again in a moment."
        );
    }
}
