//! UI-agnostic async actions: each returns its result instead of messaging a UI loop.
//! Blocking work (save walks, blocking WebDAV, Argon2) runs on `spawn_blocking`.

use crate::config::{SyncTarget, WaystoneConfig};
use crate::helpers;
use crate::keychain::SecretStore;
use crate::model::{
    ConflictEntry, HeadInfo, HistoryView, SaveRow, SetupOutcome, SnapshotView, TargetScan,
    TargetStatus,
};
use crate::net_status::{self, NoInternetReason};
use crate::sync_run::{self, NoProgress, RunMode, Selection};
use crate::webdav::{BlockingWebDav, WebDavClient, make_blocking_dav};
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;
use waystone_core::conflict::{self, ConflictPolicy, SyncDecision};
use waystone_core::crypto::Vault;
use waystone_core::model::{NormalizedSave, SystemId};
use waystone_core::url::redact_userinfo;
use waystone_sync::engine::{self, PlanAction, PlanEntry, SyncProgressSink, SyncSummary};
use zeroize::{Zeroize, Zeroizing};

/// An unlocked session. Drop the last `blocking_dav` on a blocking thread: reqwest's blocking
/// client panics when dropped inside the async runtime.
#[derive(Clone)]
pub struct SessionCreds {
    pub vault: Arc<Vault>,
    pub dav: Arc<WebDavClient>,
    pub blocking_dav: Arc<BlockingWebDav>,
}

/// Drops session creds on a blocking thread when called inside the async runtime (see
/// `SessionCreds`); outside any runtime they are dropped here.
pub fn drop_off_runtime(creds: SessionCreds) {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            handle.spawn_blocking(move || drop(creds));
        }
        Err(_) => drop(creds),
    }
}

/// A clone of the session held by a command or an automatic run; dropped off the runtime.
#[derive(Clone)]
pub struct HeldSession(Option<SessionCreds>);

impl HeldSession {
    pub fn new(creds: SessionCreds) -> Self {
        Self(Some(creds))
    }
}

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

pub fn failed_summary(message: String) -> SyncSummary {
    SyncSummary {
        errors: 1,
        error_messages: vec![message],
        ..Default::default()
    }
}

/// Probes the server (then the internet); None when the server answers.
pub async fn offline_reason(server_url: String) -> Option<NoInternetReason> {
    let reason = tokio::task::spawn_blocking(move || net_status::probe(&server_url))
        .await
        .unwrap_or_else(|e| {
            log::warn!("[net] probe task died: {e}");
            None
        });
    match reason {
        Some(r) => log::info!("[net] offline: {}", r.headline()),
        None => log::info!("[net] server reachable"),
    }
    reason
}

/// Plan + execute `selection` through the shared engine, streaming progress to `sink`.
/// Never fails: an error (or a dead task) becomes a one-error summary.
pub async fn run_sync(
    selection: Selection,
    mode: RunMode,
    targets: Vec<SyncTarget>,
    config: WaystoneConfig,
    creds: SessionCreds,
    sink: Arc<dyn SyncProgressSink + Send + Sync>,
) -> SyncSummary {
    log::info!(
        "[sync] run start: {selection:?} {mode:?} ({} target(s))",
        targets.len()
    );
    let result = tokio::task::spawn_blocking(move || -> Result<SyncSummary> {
        let vault = creds.vault;
        let dav = creds.blocking_dav;
        let dav_ref: &dyn waystone_sync::WebDav = dav.as_ref();
        let collected =
            sync_run::collect_saves_online(&targets, &selection, mode, &vault, dav_ref)?;
        let planned = sync_run::plan_run(
            &vault,
            collected,
            &config.device_id,
            config.conflict_policy,
            mode,
            dav_ref,
        );
        Ok(sync_run::execute_run(
            &vault,
            &planned,
            &targets,
            &config.device_id,
            config.safety_backup,
            helpers::default_backups_root()?,
            dav_ref,
            sink.as_ref(),
        ))
    })
    .await;
    let summary = match result {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            log::warn!("[sync] run failed: {e:#}");
            failed_summary(format!("{e:#}"))
        }
        Err(e) => {
            log::warn!("[sync] run task died: {e}");
            failed_summary(format!("sync task failed: {e}"))
        }
    };
    log::info!("[sync] run done: {}", summary.headline());
    summary
}

fn status_of(entry: &PlanEntry) -> TargetStatus {
    match entry.action {
        PlanAction::InSync => TargetStatus::InSync,
        PlanAction::Push => TargetStatus::Ahead,
        PlanAction::Pull => TargetStatus::Behind,
        PlanAction::Conflict => TargetStatus::Conflict,
        PlanAction::Error => TargetStatus::Error(entry.error.clone().unwrap_or_default()),
    }
}

/// Newest head written by another device.
fn newest_foreign_head<'a>(
    heads: &'a [conflict::DeviceHead],
    device_id: &str,
) -> Option<&'a conflict::DeviceHead> {
    heads
        .iter()
        .filter(|h| h.device_id != device_id)
        .max_by(|a, b| a.mtime.cmp(&b.mtime))
}

pub fn conflict_of(e: &PlanEntry, device_id: &str, target_id: usize) -> Option<ConflictEntry> {
    build_conflict_entry(
        &e.save,
        e.decision.as_ref()?,
        e.local_hash.as_deref().unwrap_or_default(),
        &e.save.mtime,
        &e.heads,
        device_id,
        target_id,
    )
}

/// Newest head on the server, this device's own included.
fn newest_head(heads: &[conflict::DeviceHead]) -> Option<&conflict::DeviceHead> {
    heads.iter().max_by(|a, b| a.mtime.cmp(&b.mtime))
}

fn save_row(e: &PlanEntry, device_id: &str, target_id: usize) -> SaveRow {
    let remote_only = engine::is_remote_only(&e.save);
    let remote = newest_head(&e.heads);
    SaveRow {
        target_id,
        group_key: e.save.group_key.clone(),
        name: e.save.id.game.display_name.clone(),
        slot: e.save.id.slot.clone(),
        system: e.save.id.system.to_string(),
        status: status_of(e),
        remote_only,
        local_mtime: (!remote_only && !e.save.mtime.is_empty()).then(|| e.save.mtime.clone()),
        remote_mtime: remote.map(|h| h.mtime.clone()),
        remote_device: remote
            .filter(|h| h.device_id != device_id)
            .map(|h| h.device_id.clone()),
    }
}

/// Per-save rows + conflict inbox entries from a decided plan (all entries belong to `target_id`).
pub fn rows_from_plan(
    entries: &[PlanEntry],
    device_id: &str,
    target_id: usize,
) -> (Vec<SaveRow>, Vec<ConflictEntry>) {
    let rows = entries
        .iter()
        .map(|e| save_row(e, device_id, target_id))
        .collect();
    let conflicts = entries
        .iter()
        .filter_map(|e| conflict_of(e, device_id, target_id))
        .collect();
    (rows, conflicts)
}

/// Scans one target (local + remote-only) into per-save rows; a scan failure lands in `error`.
pub async fn scan_target(
    target: &SyncTarget,
    target_id: usize,
    creds: &SessionCreds,
    config: &WaystoneConfig,
) -> Result<TargetScan> {
    log::info!("[sync] scan target {target_id} ({})", target.name);
    let vault = Arc::clone(&creds.vault);
    let dav = Arc::clone(&creds.blocking_dav);
    let device_id = config.device_id.clone();
    let target = target.clone();

    let scanned = tokio::task::spawn_blocking(move || -> Result<_> {
        let dav_ref: &dyn waystone_sync::WebDav = dav.as_ref();
        let targets = [target];
        let collected = sync_run::collect_saves_online(
            &targets,
            &Selection::Target(0),
            RunMode::Sync,
            &vault,
            dav_ref,
        )?;
        let scan_errors = collected.scan_errors.clone();
        let saves: Vec<NormalizedSave> = collected.saves.into_iter().map(|(_, s)| s).collect();
        let entries = engine::plan(&vault, &saves, &device_id, ConflictPolicy::Prompt, dav_ref);
        let (rows, conflicts) = rows_from_plan(&entries, &device_id, target_id);
        Ok((rows, conflicts, scan_errors))
    })
    .await
    .context("scan task failed")?;

    let failed = |error: String| TargetScan {
        target_id,
        rows: Vec::new(),
        conflicts: Vec::new(),
        error: Some(error),
    };
    let scan = match scanned {
        Err(e) => {
            log::warn!("[sync] scan target {target_id} failed: {e:#}");
            failed(format!("{e:#}"))
        }
        Ok((_, _, errors)) if !errors.is_empty() => {
            let err = errors.into_iter().next().unwrap_or_default();
            log::warn!("[sync] scan target {target_id} error: {err}");
            failed(err)
        }
        Ok((rows, conflicts, _)) => {
            log::info!(
                "[sync] scan target {target_id} done: {} save(s), {} conflict(s)",
                rows.len(),
                conflicts.len()
            );
            TargetScan {
                target_id,
                rows,
                conflicts,
                error: None,
            }
        }
    };
    Ok(scan)
}

/// "<game> (<slot>)" label of a save in conflicts, history and snapshots; the GUI shows the
/// source beside it.
fn save_label(save: &NormalizedSave) -> String {
    format!("{} ({})", save.id.game.display_name, save.id.slot)
}

pub fn build_conflict_entry(
    save: &NormalizedSave,
    decision: &SyncDecision,
    local_hash: &str,
    local_mtime: &str,
    all_heads: &[conflict::DeviceHead],
    device_id: &str,
    target_id: usize,
) -> Option<ConflictEntry> {
    match decision {
        SyncDecision::ConflictNeedsInput { remote_hash, .. } => {
            let winning_head = newest_foreign_head(all_heads, device_id)?;
            Some(ConflictEntry {
                target_id,
                label: save_label(save),
                save_key: save.group_key.clone(),
                local: HeadInfo {
                    hash: local_hash.to_owned(),
                    mtime: local_mtime.to_owned(),
                    device_id: None,
                },
                remote: HeadInfo {
                    hash: winning_head.hash.clone(),
                    mtime: winning_head.mtime.clone(),
                    device_id: Some(winning_head.device_id.clone()),
                },
                remote_hash: remote_hash.clone(),
                head_mtime: winning_head.mtime.clone(),
            })
        }
        _ => None,
    }
}

/// Every conflict (Prompt policy) across `targets`, plus the first scan error if any.
pub async fn scan_conflicts(
    targets: Vec<SyncTarget>,
    creds: &SessionCreds,
    config: &WaystoneConfig,
) -> Result<(Vec<ConflictEntry>, Option<String>)> {
    log::info!("[sync] conflict scan start ({} target(s))", targets.len());
    let vault = Arc::clone(&creds.vault);
    let dav = Arc::clone(&creds.blocking_dav);
    let device_id = config.device_id.clone();
    let result =
        tokio::task::spawn_blocking(move || -> Result<(Vec<ConflictEntry>, Option<String>)> {
            let dav_ref: &dyn waystone_sync::WebDav = dav.as_ref();
            let collected = sync_run::collect_saves(&targets, &Selection::All, None)?;
            let mut found = Vec::new();
            for (idx, save) in &collected.saves {
                let entry =
                    engine::plan_one(&vault, save, &device_id, ConflictPolicy::Prompt, dav_ref);
                if let Some(c) = conflict_of(&entry, &device_id, *idx) {
                    log::info!("[sync] conflict found: {}", c.save_key);
                    found.push(c);
                }
            }
            Ok((found, collected.scan_errors.into_iter().next()))
        })
        .await
        .context("conflict scan task failed")?;
    let (found, error) = match result {
        Ok(r) => r,
        Err(e) => (Vec::new(), Some(format!("{e:#}"))),
    };
    log::info!(
        "[sync] conflict scan done: {} conflict(s) (error={error:?})",
        found.len()
    );
    Ok((found, error))
}

/// Forced push of ONLY `save_key`.
pub async fn resolve_keep_local(
    target: &SyncTarget,
    save_key: &str,
    creds: &SessionCreds,
    config: &WaystoneConfig,
) -> Result<()> {
    log::info!("[sync] keep-local {save_key} ({})", target.name);
    let vault = Arc::clone(&creds.vault);
    let dav = Arc::clone(&creds.blocking_dav);
    let targets = vec![target.clone()];
    let selection = Selection::Save {
        target: 0,
        group_key: save_key.to_string(),
    };
    let device_id = config.device_id.clone();
    let summary = tokio::task::spawn_blocking(move || -> Result<SyncSummary> {
        let dav_ref: &dyn waystone_sync::WebDav = dav.as_ref();
        let collected = sync_run::collect_saves(&targets, &selection, None)?;
        let planned = sync_run::plan_run(
            &vault,
            collected,
            &device_id,
            ConflictPolicy::Prompt,
            RunMode::Push,
            dav_ref,
        );
        Ok(sync_run::execute_run(
            &vault,
            &planned,
            &targets,
            &device_id,
            false,
            PathBuf::new(),
            dav_ref,
            &NoProgress,
        ))
    })
    .await?
    .inspect_err(|e| log::warn!("[sync] keep-local {save_key} failed: {e:#}"))?;
    if summary.pushed == 0 && summary.errors == 0 {
        log::warn!("[sync] keep-local {save_key}: save not found locally, nothing pushed");
        anyhow::bail!("save {save_key} not found locally");
    }
    if summary.errors > 0 {
        log::warn!(
            "[sync] keep-local {save_key} failed: {}",
            summary.error_messages.join("; ")
        );
        anyhow::bail!(summary.error_messages.join("; "));
    }
    log::info!("[sync] keep-local {save_key} done");
    Ok(())
}

/// Pulls `remote_hash` over the local save (safety backup per config).
pub async fn resolve_keep_remote(
    target: &SyncTarget,
    save_key: &str,
    remote_hash: &str,
    head_mtime: &str,
    creds: &SessionCreds,
    config: &WaystoneConfig,
) -> Result<()> {
    log::info!(
        "[sync] keep-remote {save_key} ({}) <- {}",
        target.name,
        helpers::short_hash(remote_hash)
    );
    let safety_backup = config.safety_backup;
    let vault = Arc::clone(&creds.vault);
    let dav = Arc::clone(&creds.blocking_dav);
    let hash = remote_hash.to_string();
    let head_mtime = head_mtime.to_string();
    let target = target.clone();
    let key = save_key.to_string();
    let device_id = config.device_id.clone();
    tokio::task::spawn_blocking(move || {
        crate::save_io::restore_one(&target, &key, safety_backup, |save, io| {
            engine::pull_hash(
                &vault,
                0,
                save,
                &hash,
                &head_mtime,
                &device_id,
                dav.as_ref(),
                io,
            )
        })
    })
    .await?
    .inspect_err(|e| log::warn!("[sync] keep-remote {save_key} failed: {e:#}"))?;
    log::info!("[sync] keep-remote {save_key} done");
    Ok(())
}

/// Server history of every local save of `target`.
pub async fn load_history(
    target: &SyncTarget,
    target_id: usize,
    creds: &SessionCreds,
) -> Result<Vec<HistoryView>> {
    log::info!(
        "[sync] load history for target {target_id} ({})",
        target.name
    );
    let vault = Arc::clone(&creds.vault);
    let dav = Arc::clone(&creds.blocking_dav);
    let target = target.clone();
    let entries = tokio::task::spawn_blocking(move || -> Result<Vec<HistoryView>> {
        let saves = helpers::load_target_saves(&target)?;
        let mut result: Vec<HistoryView> = Vec::new();
        for save in &saves {
            let history = waystone_sync::list_history(&vault, save, dav.as_ref())?;
            for entry in history {
                result.push(HistoryView {
                    target_id,
                    save_key: save.group_key.clone(),
                    label: save_label(save),
                    timestamp: entry.timestamp,
                    device_id: entry.device_id,
                    hash: entry.hash,
                    mtime: entry.mtime,
                });
            }
        }
        Ok(result)
    })
    .await?
    .inspect_err(|e| log::warn!("[sync] load history for target {target_id} failed: {e:#}"))?;
    log::info!(
        "[sync] load history for target {target_id} done: {} entr(ies)",
        entries.len()
    );
    Ok(entries)
}

/// Restores the history version `hash` of `save_key`.
pub async fn restore_history(
    target: &SyncTarget,
    save_key: String,
    hash: String,
    creds: &SessionCreds,
    safety_backup: bool,
) -> Result<()> {
    log::info!(
        "[sync] restore history {save_key} <- {} (backup={safety_backup})",
        helpers::short_hash(&hash)
    );
    let vault = Arc::clone(&creds.vault);
    let dav = Arc::clone(&creds.blocking_dav);
    let target = target.clone();
    let key = save_key.clone();
    tokio::task::spawn_blocking(move || {
        crate::save_io::restore_one(&target, &key, safety_backup, |save, io| {
            engine::restore_hash(&vault, 0, save, &hash, dav.as_ref(), io)
        })
    })
    .await?
    .inspect_err(|e| log::warn!("[sync] restore history {save_key} failed: {e:#}"))?;
    log::info!("[sync] restore history {save_key} done");
    Ok(())
}

/// Local safety-backup snapshots of every local save of `target` (offline).
pub async fn load_snapshots(target: &SyncTarget, target_id: usize) -> Result<Vec<SnapshotView>> {
    log::info!(
        "[saves] load snapshots for target {target_id} ({})",
        target.name
    );
    let target = target.clone();
    let entries = tokio::task::spawn_blocking(move || -> Result<Vec<SnapshotView>> {
        let saves = helpers::load_target_saves(&target)?;
        let mut result: Vec<SnapshotView> = Vec::new();
        for save in &saves {
            for snap in helpers::list_snapshots(&save.group_key)? {
                result.push(SnapshotView {
                    target_id,
                    save_key: save.group_key.clone(),
                    label: save_label(save),
                    timestamp: snap.timestamp,
                    file_count: snap.file_count,
                    total_bytes: snap.total_bytes,
                });
            }
        }
        Ok(result)
    })
    .await?
    .inspect_err(|e| log::warn!("[saves] load snapshots for target {target_id} failed: {e:#}"))?;
    log::info!(
        "[saves] load snapshots for target {target_id} done: {} snapshot(s)",
        entries.len()
    );
    Ok(entries)
}

/// Restores the local snapshot `timestamp` of `save_key`.
pub async fn restore_snapshot(
    target: &SyncTarget,
    save_key: String,
    timestamp: String,
    safety_backup: bool,
) -> Result<()> {
    log::info!("[saves] restore snapshot {save_key} <- {timestamp} (backup={safety_backup})");
    let target = target.clone();
    let (key, ts) = (save_key.clone(), timestamp.clone());
    tokio::task::spawn_blocking(move || -> Result<()> {
        let save = helpers::find_target_save(&target, &key)?;
        let rt = helpers::restore_target_for(&target, &save)?;
        helpers::restore_from_snapshot(&key, &ts, &rt, safety_backup)?;
        Ok(())
    })
    .await?
    .inspect_err(|e| log::warn!("[saves] restore snapshot {save_key} failed: {e:#}"))?;
    log::info!("[saves] restore snapshot {save_key} <- {timestamp} done");
    Ok(())
}

/// Rebuilds the session from the keychain (no prompt); None when absent/other server/unusable.
pub async fn restore_session(
    store: &dyn SecretStore,
    server_url: &str,
    config_username: Option<String>,
) -> Option<SessionCreds> {
    log::info!(
        "[vault] restoring keychain session for {}",
        redact_userinfo(server_url)
    );
    let (vault, session) = crate::cli_session::keychain_vault(store, server_url)?;
    let (username, password) =
        crate::cli_session::known_webdav_identity(Some(&session), config_username);
    if crate::cli_session::needs_webdav_password(username.as_deref(), password.as_deref()) {
        log::info!("[vault] keychain session has no WebDAV password for {username:?}; prompting");
        return None;
    }
    let blocking = match make_blocking_dav(server_url, username.clone(), password.clone()).await {
        Ok(b) => b,
        Err(e) => {
            log::warn!("[vault] keychain session restore: WebDAV client failed ({e:#})");
            return None;
        }
    };
    log::info!("[vault] keychain session restored");
    Some(SessionCreds {
        vault: Arc::new(vault),
        dav: Arc::new(WebDavClient::new(server_url, username, password)),
        blocking_dav: Arc::new(blocking),
    })
}

/// New WebDAV clients with `password` for the same vault; persists it in the keychain session.
pub async fn rebuild_creds(
    server_url: &str,
    username: Option<String>,
    password: Zeroizing<String>,
    vault: Arc<Vault>,
    store: &dyn SecretStore,
) -> Result<SessionCreds> {
    let typed = || Some(password.to_string());
    match make_blocking_dav(server_url, username.clone(), typed()).await {
        Ok(blocking) => {
            log::info!("[vault] WebDAV clients rebuilt with the new password");
            let dav = WebDavClient::new(server_url, username.clone(), typed());
            crate::cli_session::remember(store, server_url, username, &vault, typed());
            Ok(SessionCreds {
                vault,
                dav: Arc::new(dav),
                blocking_dav: Arc::new(blocking),
            })
        }
        Err(e) => {
            log::warn!("[vault] rebuilding WebDAV client failed: {e:#}");
            Err(e)
        }
    }
}

/// Unlocks with a passphrase or recovery key (`secret`, unused on an unencrypted server) and
/// remembers the session in the keychain.
pub async fn unlock(
    server_url: &str,
    username: Option<String>,
    mut secret: Option<String>,
    webdav_password: Option<String>,
    recovery: bool,
    store: &dyn SecretStore,
) -> Result<SessionCreds> {
    log::info!(
        "[vault] unlock for {} (recovery={recovery})",
        redact_userinfo(server_url)
    );
    let result = try_unlock(
        server_url,
        username.clone(),
        secret.as_deref(),
        webdav_password.clone(),
        recovery,
    )
    .await;
    secret.zeroize();
    match result {
        Ok((vault, dav, blocking_dav)) => {
            log::info!("[vault] unlock ok (recovery={recovery})");
            crate::cli_session::remember(store, server_url, username, &vault, webdav_password);
            Ok(SessionCreds {
                vault: Arc::new(vault),
                dav: Arc::new(dav),
                blocking_dav: Arc::new(blocking_dav),
            })
        }
        Err(e) => {
            log::warn!("[vault] unlock failed (recovery={recovery}): {e:#}");
            Err(e)
        }
    }
}

async fn try_unlock(
    server_url: &str,
    username: Option<String>,
    secret: Option<&str>,
    webdav_password: Option<String>,
    recovery: bool,
) -> Result<(Vault, WebDavClient, BlockingWebDav)> {
    let vault = crate::cli_session::unlock_from_server(
        server_url,
        &username,
        &webdav_password,
        recovery,
        || {
            secret.map(str::to_owned).ok_or_else(|| {
                log::warn!("[vault] unlock: encrypted server but no passphrase entered");
                anyhow::anyhow!(crate::vault_ops::PASSPHRASE_REQUIRED)
            })
        },
    )
    .await?;
    let dav = WebDavClient::new(server_url, username.clone(), webdav_password.clone());
    let blocking_dav = make_blocking_dav(server_url, username, webdav_password).await?;
    Ok((vault, dav, blocking_dav))
}

/// First-run setup: joins a plain server or creates one (encrypted with `passphrase`).
/// An existing encrypted server fails with `vault_ops::VaultExists` (downcast it to offer unlock).
pub async fn setup(
    server_url: &str,
    username: &str,
    mut password: String,
    mut passphrase: Option<String>,
    store: &dyn SecretStore,
) -> Result<(SessionCreds, SetupOutcome)> {
    log::info!(
        "[vault] setup for {} (encrypt={})",
        redact_userinfo(server_url),
        passphrase.is_some()
    );
    let result = try_setup(server_url, username, &password, passphrase.as_deref()).await;
    passphrase.zeroize();
    let remembered_password = (!password.is_empty()).then(|| password.clone());
    password.zeroize();

    match result {
        Ok((vault, dav, blocking_dav, recovery_key, joined)) => {
            let encrypted = vault.is_encrypted();
            log::info!(
                "[vault] setup ok for {} (encrypted={encrypted}, joined={joined})",
                redact_userinfo(server_url)
            );
            crate::cli_session::remember(
                store,
                server_url,
                (!username.is_empty()).then(|| username.to_owned()),
                &vault,
                remembered_password,
            );
            let creds = SessionCreds {
                vault: Arc::new(vault),
                dav: Arc::new(dav),
                blocking_dav: Arc::new(blocking_dav),
            };
            let outcome = SetupOutcome {
                recovery_key,
                joined,
                encrypted,
            };
            Ok((creds, outcome))
        }
        Err(e) => {
            log::warn!(
                "[vault] setup failed for {}: {e:#}",
                redact_userinfo(server_url)
            );
            Err(e)
        }
    }
}

async fn try_setup(
    server_url: &str,
    username: &str,
    password: &str,
    passphrase: Option<&str>,
) -> Result<(Vault, WebDavClient, BlockingWebDav, Option<String>, bool)> {
    let user = (!username.is_empty()).then(|| username.to_owned());
    let pass = (!password.is_empty()).then(|| password.to_owned());
    let dav = WebDavClient::new(server_url, user.clone(), pass.clone());

    let (vault, recovery_key, joined) = crate::vault_ops::init_vault(&dav, passphrase)
        .await?
        .into_parts();

    let blocking_dav = make_blocking_dav(server_url, user, pass).await?;
    Ok((vault, dav, blocking_dav, recovery_key, joined))
}

fn recovery_file_name(device_id: &str) -> String {
    format!("recovery-{device_id}.txt")
}

/// Writes the recovery key next to the config (0600 on unix); returns the file path.
pub fn save_recovery_file(key: &str, device_id: &str) -> Result<PathBuf> {
    let result = write_recovery_file(key, device_id);
    match &result {
        Ok(p) => log::info!("[vault] recovery key saved to {}", p.display()),
        Err(e) => log::warn!("[vault] saving the recovery key failed: {e:#}"),
    }
    result
}

fn write_recovery_file(key: &str, device_id: &str) -> Result<PathBuf> {
    let dir = WaystoneConfig::config_dir()?;
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(recovery_file_name(device_id));
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)?;
        file.write_all(key.as_bytes())?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&path, key)?;
    }
    Ok(path)
}

/// PNG of the 32x32 banner icon of the NDS ROM behind `group_key`; None when the target is not
/// rom-keyed, the save is not NDS, or no ROM / banner matches. Blocking (walks the ROM folder).
pub fn nds_icon_png(target: &SyncTarget, group_key: &str) -> Result<Option<Vec<u8>>> {
    if !helpers::is_rom_keyed(&target.adapter) {
        return Ok(None);
    }
    let Some(rest) = group_key.strip_prefix(&format!("{}/", SystemId::Nds)) else {
        return Ok(None);
    };
    let Some((rom_id, _slot)) = rest.rsplit_once('/') else {
        return Ok(None);
    };
    let roms = helpers::scan_target_roms_where(target, |s| s == SystemId::Nds)
        .inspect_err(|e| log::warn!("[titles] icon {group_key}: ROM scan failed: {e:#}"))?;
    let Some(rom) = roms.iter().find(|r| r.rom_id == rom_id) else {
        log::info!("[titles] icon {group_key}: no matching ROM");
        return Ok(None);
    };
    let icon = read_nds_icon_rgba(&rom.rom_path)
        .inspect_err(|e| log::warn!("[titles] icon {group_key}: banner read failed: {e:#}"))?;
    let Some(rgba) = icon else {
        log::info!("[titles] icon {group_key}: ROM has no banner");
        return Ok(None);
    };
    let png = encode_icon_png(&rgba)?;
    log::info!("[titles] icon {group_key}: {} byte PNG", png.len());
    Ok(Some(png))
}

fn read_nds_icon_rgba(path: &std::path::Path) -> Result<Option<Vec<u8>>> {
    use std::io::{Read, Seek, SeekFrom};
    use waystone_core::nds_banner::{NDS_BANNER_LEN, nds_banner_icon_rgba, nds_banner_offset};
    let mut f =
        std::fs::File::open(path).with_context(|| format!("[titles] open {}", path.display()))?;
    let mut header = Vec::with_capacity(0x70);
    (&mut f).take(0x70).read_to_end(&mut header)?;
    let Some(offset) = nds_banner_offset(&header) else {
        return Ok(None);
    };
    f.seek(SeekFrom::Start(u64::from(offset)))?;
    let mut banner = Vec::with_capacity(NDS_BANNER_LEN);
    (&mut f)
        .take(NDS_BANNER_LEN as u64)
        .read_to_end(&mut banner)?;
    Ok(nds_banner_icon_rgba(&banner))
}

fn encode_icon_png(rgba: &[u8]) -> Result<Vec<u8>> {
    use waystone_core::nds_banner::NDS_ICON_SIDE;
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, NDS_ICON_SIDE as u32, NDS_ICON_SIDE as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().context("[titles] PNG header")?;
    writer.write_image_data(rgba).context("[titles] PNG data")?;
    writer.finish().context("[titles] PNG finish")?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_run::NoProgress;
    use crate::webdav::make_blocking_dav;
    use waystone_core::conflict::DeviceHead;
    use waystone_core::model::{Confidence, GameRef, NormalizedSave, SaveId, SaveKind, SystemId};

    fn make_test_save(local_content: &[u8], mtime: &str) -> NormalizedSave {
        NormalizedSave {
            id: SaveId {
                source: "jksv".into(),
                system: SystemId::Switch,
                game: GameRef {
                    key: "GAME_001".into(),
                    display_name: "Test Game".into(),
                    confidence: Confidence::Strong,
                    title_id: Some("GAME_001".into()),
                    serial: None,
                    rom_crc: None,
                },
                slot: "main".into(),
                kind: SaveKind::Native,
            },
            group_key: "switch/GAME_001/main".into(),
            portable: true,
            mtime: mtime.into(),
            files: vec![("save.dat".into(), local_content.to_vec())],
        }
    }

    #[test]
    fn build_conflict_entry_returns_some_on_diverged_heads() {
        let save = make_test_save(b"local-data", "2026-01-02T00:00:00Z");
        let heads = vec![
            DeviceHead {
                device_id: "this-dev".into(),
                hash: "old_hash".into(),
                mtime: "2026-01-01T00:00:00Z".into(),
            },
            DeviceHead {
                device_id: "other-dev".into(),
                hash: "remote_hash_abc".into(),
                mtime: "2026-01-03T00:00:00Z".into(),
            },
        ];

        let decision = SyncDecision::ConflictNeedsInput {
            local_hash: "local_computed_hash".into(),
            remote_hash: "remote_hash_abc".into(),
        };
        let entry = build_conflict_entry(
            &save,
            &decision,
            "local_computed_hash",
            "2026-01-02T00:00:00Z",
            &heads,
            "this-dev",
            0,
        );

        assert!(entry.is_some());
        let entry = entry.unwrap();
        assert_eq!(entry.target_id, 0);
        assert_eq!(entry.save_key, "switch/GAME_001/main");
        assert_eq!(entry.remote_hash, "remote_hash_abc");
        assert_eq!(entry.remote.device_id, Some("other-dev".into()));
        assert_eq!(entry.remote.hash, "remote_hash_abc");
        assert_eq!(entry.local.device_id, None);
        assert_eq!(entry.local.hash, "local_computed_hash");
        assert_eq!(entry.local.mtime, "2026-01-02T00:00:00Z");
        assert_eq!(entry.label, "Test Game (main)");
    }

    #[test]
    fn build_conflict_entry_returns_none_when_in_sync() {
        let save = make_test_save(b"same-data", "2026-01-01T00:00:00Z");
        let heads = vec![DeviceHead {
            device_id: "this-dev".into(),
            hash: "some_hash".into(),
            mtime: "2026-01-01T00:00:00Z".into(),
        }];

        let decision = SyncDecision::InSync;
        let entry = build_conflict_entry(
            &save,
            &decision,
            "some_hash",
            "2026-01-01T00:00:00Z",
            &heads,
            "this-dev",
            0,
        );

        assert!(entry.is_none());
    }

    #[test]
    fn build_conflict_entry_returns_none_on_clean_pull() {
        let save = make_test_save(b"old-data", "2026-01-01T00:00:00Z");
        let heads = vec![
            DeviceHead {
                device_id: "this-dev".into(),
                hash: "old_hash".into(),
                mtime: "2026-01-01T00:00:00Z".into(),
            },
            DeviceHead {
                device_id: "other-dev".into(),
                hash: "newer_hash".into(),
                mtime: "2026-01-02T00:00:00Z".into(),
            },
        ];

        let decision = SyncDecision::Pull {
            head_hash: "newer_hash".into(),
        };
        let entry = build_conflict_entry(
            &save,
            &decision,
            "old_hash",
            "2026-01-01T00:00:00Z",
            &heads,
            "this-dev",
            0,
        );

        // local == base, remote is newer: this is a clean Pull, not a conflict
        assert!(entry.is_none());
    }

    fn entry(action: PlanAction, remote_only: bool) -> PlanEntry {
        let mut save = make_test_save(b"x", "2026-01-01T00:00:00Z");
        if remote_only {
            save.files.clear();
        }
        let mut e = engine::forced_push(make_test_save(b"x", "")).unwrap();
        e.save = save;
        e.action = action;
        if action == PlanAction::Error {
            e.error = Some("boom".into());
        }
        e
    }

    #[test]
    fn rows_from_plan_maps_actions_to_statuses_and_flags_remote_only() {
        let entries = [
            entry(PlanAction::InSync, false),
            entry(PlanAction::Push, false),
            entry(PlanAction::Pull, true),
            entry(PlanAction::Conflict, false),
            entry(PlanAction::Error, false),
        ];
        let (rows, conflicts) = rows_from_plan(&entries, "dev", 3);
        let statuses: Vec<_> = rows.iter().map(|r| r.status.clone()).collect();
        assert_eq!(
            statuses,
            vec![
                TargetStatus::InSync,
                TargetStatus::Ahead,
                TargetStatus::Behind,
                TargetStatus::Conflict,
                TargetStatus::Error("boom".into())
            ]
        );
        assert!(rows[2].remote_only && !rows[0].remote_only);
        assert!(rows.iter().all(|r| r.target_id == 3));
        assert!(conflicts.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn restore_session_uses_keychain_only_for_the_same_server() {
        use crate::keychain::MemoryStore;
        let store = MemoryStore::default();
        let vault = Vault::init("pw").unwrap().0;
        crate::cli_session::remember(&store, "http://nopw", Some("bob".into()), &vault, None);
        assert!(
            restore_session(&store, "http://nopw", None).await.is_none(),
            "a user without a stored WebDAV password must be prompted"
        );
        crate::cli_session::remember(
            &store,
            "http://srv",
            Some("bob".into()),
            &vault,
            Some("pw".into()),
        );
        let creds = restore_session(&store, "http://srv", None)
            .await
            .expect("session restored");
        assert_eq!(creds.vault.export_mdk(), vault.export_mdk());
        tokio::task::spawn_blocking(move || drop(creds))
            .await
            .unwrap();
        assert!(
            restore_session(&store, "http://other", None)
                .await
                .is_none()
        );
        assert!(
            restore_session(&store, "http://srv", None).await.is_none(),
            "stale entry cleared"
        );
    }

    fn head(device: &str, hash: &str, mtime: &str) -> DeviceHead {
        DeviceHead {
            device_id: device.into(),
            hash: hash.into(),
            mtime: mtime.into(),
        }
    }

    #[test]
    fn rows_from_plan_carries_system_local_mtime_and_the_newest_other_device_head() {
        let mut e = entry(PlanAction::Pull, false);
        e.heads = vec![
            head("dev", "own", "2026-01-01T00:00:00Z"),
            head("old-dev", "a", "2026-01-02T00:00:00Z"),
            head("new-dev", "b", "2026-01-03T00:00:00Z"),
        ];
        let (rows, _) = rows_from_plan(&[e], "dev", 0);
        let r = &rows[0];
        assert_eq!(r.system, "switch");
        assert_eq!(r.local_mtime.as_deref(), Some("2026-01-01T00:00:00Z"));
        assert_eq!(r.remote_mtime.as_deref(), Some("2026-01-03T00:00:00Z"));
        assert_eq!(r.remote_device.as_deref(), Some("new-dev"));
    }

    #[test]
    fn a_save_this_device_pushed_last_shows_its_own_head_without_a_device() {
        let mut e = entry(PlanAction::InSync, false);
        e.heads = vec![
            head("other", "a", "2026-01-02T00:00:00Z"),
            head("dev", "own", "2026-01-05T00:00:00Z"),
        ];
        let (rows, _) = rows_from_plan(&[e], "dev", 0);
        assert_eq!(
            rows[0].remote_mtime.as_deref(),
            Some("2026-01-05T00:00:00Z")
        );
        assert_eq!(
            rows[0].remote_device, None,
            "this device's own head has no device"
        );
    }

    #[test]
    fn rows_from_plan_has_no_local_mtime_for_remote_only_and_no_remote_without_heads() {
        let mut remote_only = entry(PlanAction::Pull, true);
        remote_only.heads = vec![head("other", "h", "2026-02-01T00:00:00Z")];
        let mut unsynced = entry(PlanAction::Push, false);
        unsynced.save.mtime = String::new();
        let (rows, _) = rows_from_plan(&[remote_only, unsynced], "dev", 0);
        assert_eq!(rows[0].local_mtime, None);
        assert_eq!(rows[0].remote_device.as_deref(), Some("other"));
        assert_eq!(rows[1].local_mtime, None, "an unknown mtime is null");
        assert_eq!(rows[1].remote_mtime, None);
        assert_eq!(rows[1].remote_device, None);
    }

    async fn test_creds() -> SessionCreds {
        let url = "http://127.0.0.1:9";
        SessionCreds {
            vault: Arc::new(Vault::plain()),
            dav: Arc::new(WebDavClient::new(url, None, None)),
            blocking_dav: Arc::new(make_blocking_dav(url, None, None).await.unwrap()),
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn run_sync_turns_a_failure_into_a_failed_summary() {
        let creds = test_creds().await;
        let summary = run_sync(
            Selection::Target(3),
            RunMode::Sync,
            vec![],
            WaystoneConfig::default(),
            creds.clone(),
            Arc::new(NoProgress),
        )
        .await;
        assert_eq!(summary.errors, 1);
        assert!(
            summary.error_messages[0].contains("no target at index 3"),
            "got: {:?}",
            summary.error_messages
        );
        tokio::task::spawn_blocking(move || drop(creds))
            .await
            .unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn scan_target_reports_a_scan_error_in_the_result() {
        let creds = test_creds().await;
        let target = SyncTarget::plain("Bad", std::path::Path::new("/nonexistent"), "nope", "gba");
        let scan = scan_target(&target, 4, &creds, &WaystoneConfig::default())
            .await
            .unwrap();
        assert_eq!(scan.target_id, 4);
        assert!(scan.rows.is_empty() && scan.conflicts.is_empty());
        assert!(
            scan.error.as_deref().is_some_and(|e| e.contains("Bad")),
            "got: {:?}",
            scan.error
        );
        tokio::task::spawn_blocking(move || drop(creds))
            .await
            .unwrap();
    }

    #[test]
    fn nds_icon_png_is_none_for_a_folder_adapter_target() {
        let dir = tempfile::tempdir().unwrap();
        let target = SyncTarget::plain("JKSV", dir.path(), "jksv", "switch");
        assert_eq!(nds_icon_png(&target, "switch/game/main").unwrap(), None);
    }

    fn write(p: &std::path::Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    /// NDS ROM `AMCE` (crc16 0x1A2B) whose banner at 0x400 paints palette 1 = pure red everywhere.
    fn nds_rom_with_red_icon() -> Vec<u8> {
        use waystone_core::nds_banner::NDS_BANNER_LEN;
        let mut rom = vec![0u8; 0x400 + NDS_BANNER_LEN];
        rom[0x0C..0x10].copy_from_slice(b"AMCE");
        rom[0x15E..0x160].copy_from_slice(&0x1A2Bu16.to_le_bytes());
        rom[0x68..0x6C].copy_from_slice(&0x400u32.to_le_bytes());
        let banner = 0x400;
        rom[banner + 0x222..banner + 0x224].copy_from_slice(&0x001Fu16.to_le_bytes());
        for b in &mut rom[banner + 0x20..banner + 0x220] {
            *b = 0x11;
        }
        rom
    }

    #[test]
    fn nds_icon_png_encodes_the_banner_icon_of_a_rom_keyed_nds_save() {
        let root = tempfile::tempdir().unwrap();
        write(&root.path().join("nds/Mario.nds"), &nds_rom_with_red_icon());
        write(&root.path().join("nds/Mario.sav"), b"save");
        let target = SyncTarget::plain("DS", root.path(), "rom_keyed", "");
        let png = nds_icon_png(&target, "nds/AMCE-1A2B/battery")
            .unwrap()
            .expect("icon");
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (32, 32));
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(&buf[..4], &[255, 0, 0, 255]);
        assert_eq!(
            nds_icon_png(&target, "nds/OTHER-0000/battery").unwrap(),
            None
        );
        assert_eq!(
            nds_icon_png(&target, "gba/AMCE-1A2B/battery").unwrap(),
            None
        );
    }

    #[test]
    fn save_recovery_file_name_uses_the_device_id() {
        assert_eq!(recovery_file_name("dev-1"), "recovery-dev-1.txt");
    }
}
