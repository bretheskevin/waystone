//! UI-agnostic async actions: each returns its result instead of messaging a UI loop.
//! Blocking work (save walks, blocking WebDAV) runs on `spawn_blocking`.

use crate::config::{SyncTarget, WaystoneConfig};
use crate::helpers;
use crate::keychain::SecretStore;
use crate::model::{
    ConflictEntry, HeadInfo, HistoryView, LichiiProfileView, SaveRow, SnapshotView, TargetScan,
    TargetStatus,
};
use crate::net_status::{self, NoInternetReason};
use crate::sync_run::{self, NoProgress, RunMode, Selection};
use crate::webdav::{BlockingWebDav, WebDavClient, make_blocking_dav};
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;
use waystone_core::conflict::{self, ConflictPolicy, SyncDecision};
use waystone_core::model::{NormalizedSave, SystemId};
use waystone_core::url::redact_userinfo;
use waystone_core::users::{User, user_base_url};
use waystone_sync::engine::{self, PlanAction, PlanEntry, SyncProgressSink, SyncSummary};
use waystone_sync::users::{create_user, ensure_user_space};
use zeroize::{Zeroize, Zeroizing};

/// A signed-in session. Drop the last `blocking_dav` on a blocking thread: reqwest's blocking
/// client panics when dropped inside the async runtime.
#[derive(Clone)]
pub struct SessionCreds {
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
        let dav = creds.blocking_dav;
        let dav_ref: &dyn waystone_sync::WebDav = dav.as_ref();
        let collected = sync_run::collect_saves_online(&targets, &selection, mode, dav_ref)?;
        let planned = sync_run::plan_run(
            collected,
            &config.device_id,
            config.conflict_policy,
            mode,
            dav_ref,
        );
        Ok(sync_run::execute_run(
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
            dav_ref,
        )?;
        let scan_errors = collected.scan_errors.clone();
        let saves: Vec<NormalizedSave> = collected.saves.into_iter().map(|(_, s)| s).collect();
        let entries = engine::plan(&saves, &device_id, ConflictPolicy::Prompt, dav_ref);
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
    let dav = Arc::clone(&creds.blocking_dav);
    let device_id = config.device_id.clone();
    let result =
        tokio::task::spawn_blocking(move || -> Result<(Vec<ConflictEntry>, Option<String>)> {
            let dav_ref: &dyn waystone_sync::WebDav = dav.as_ref();
            let collected = sync_run::collect_saves(&targets, &Selection::All, None)?;
            let mut found = Vec::new();
            for (idx, save) in &collected.saves {
                let entry = engine::plan_one(save, &device_id, ConflictPolicy::Prompt, dav_ref);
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
            collected,
            &device_id,
            ConflictPolicy::Prompt,
            RunMode::Push,
            dav_ref,
        );
        Ok(sync_run::execute_run(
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
    let dav = Arc::clone(&creds.blocking_dav);
    let hash = remote_hash.to_string();
    let head_mtime = head_mtime.to_string();
    let target = target.clone();
    let key = save_key.to_string();
    let device_id = config.device_id.clone();
    tokio::task::spawn_blocking(move || {
        crate::save_io::restore_one(&target, &key, safety_backup, |save, io| {
            engine::pull_hash(0, save, &hash, &head_mtime, &device_id, dav.as_ref(), io)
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
    let dav = Arc::clone(&creds.blocking_dav);
    let target = target.clone();
    let entries = tokio::task::spawn_blocking(move || -> Result<Vec<HistoryView>> {
        let saves = helpers::load_target_saves(&target)?;
        let mut result: Vec<HistoryView> = Vec::new();
        for save in &saves {
            let history = waystone_sync::list_history(save, dav.as_ref())?;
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
    let dav = Arc::clone(&creds.blocking_dav);
    let target = target.clone();
    let key = save_key.clone();
    tokio::task::spawn_blocking(move || {
        crate::save_io::restore_one(&target, &key, safety_backup, |save, io| {
            engine::restore_hash(0, save, &hash, dav.as_ref(), io)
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

/// Base URL of a session's sync clients: the user's save space (`users/<slug>`), or the server
/// root before a user is picked (then nothing syncs: `config::require_user`).
pub fn session_base_url(server_url: &str, user: Option<&str>) -> String {
    match user {
        Some(slug) => user_base_url(server_url, slug),
        None => server_url.trim_end_matches('/').to_string(),
    }
}

/// Sync clients on `user`'s save space (or the root without one).
async fn session_creds(
    server_url: &str,
    user: Option<&str>,
    username: Option<String>,
    password: Option<String>,
) -> Result<SessionCreds> {
    let base = session_base_url(server_url, user);
    let blocking = make_blocking_dav(&base, username.clone(), password.clone()).await?;
    log::info!(
        "[session] WebDAV clients on {} (user={user:?})",
        redact_userinfo(&base)
    );
    Ok(SessionCreds {
        dav: Arc::new(WebDavClient::new(&base, username, password)),
        blocking_dav: Arc::new(blocking),
    })
}

/// A blocking client on the server root (login check, users), dropped on the blocking thread.
async fn with_root_dav<T: Send + 'static>(
    server_url: &str,
    username: Option<String>,
    password: Option<String>,
    work: impl FnOnce(&BlockingWebDav) -> Result<T> + Send + 'static,
) -> Result<T> {
    let url = server_url.to_owned();
    tokio::task::spawn_blocking(move || {
        let root = BlockingWebDav::new(&url, username, password);
        work(&root)
    })
    .await
    .context("root WebDAV task")?
}

/// Makes sure the user's space exists on the server, once per opened session; a failure is
/// only logged (the session still opens, the next write reports it).
async fn prepare_user_space(
    server_url: &str,
    user: Option<&str>,
    username: Option<String>,
    password: Option<String>,
) {
    let Some(slug) = user.map(str::to_owned) else {
        return;
    };
    log::info!("[user] ensuring the space of {slug}");
    let outcome = with_root_dav(server_url, username, password, move |root| {
        ensure_user_space(root, &slug).map_err(anyhow::Error::from)
    })
    .await;
    if let Err(e) = outcome {
        log::warn!("[user] ensuring the user space failed (session kept): {e:#}");
    }
}

/// A session on `user`'s space with a known login (no login check): ensures the space first.
pub async fn open_session(
    server_url: &str,
    user: Option<&str>,
    username: Option<String>,
    password: Option<String>,
) -> Result<SessionCreds> {
    prepare_user_space(server_url, user, username.clone(), password.clone()).await;
    session_creds(server_url, user, username, password).await
}

/// Rebuilds the session from the keychain (no prompt) on `user`'s space; None when
/// absent/other server/unusable. The user space is ensured in the background (an offline start
/// must not wait for it).
pub async fn restore_session(
    store: &dyn SecretStore,
    server_url: &str,
    user: Option<&str>,
    config_username: Option<String>,
) -> Option<SessionCreds> {
    log::info!(
        "[session] restoring keychain session for {} (user={user:?})",
        redact_userinfo(server_url)
    );
    let session = crate::keychain::load_session(store, server_url)?;
    let (username, password) =
        crate::cli_session::known_webdav_identity(Some(&session), config_username);
    if crate::cli_session::needs_webdav_password(username.as_deref(), password.as_deref()) {
        log::info!("[session] keychain session has no WebDAV password for {username:?}; prompting");
        return None;
    }
    let creds = match session_creds(server_url, user, username.clone(), password.clone()).await {
        Ok(c) => c,
        Err(e) => {
            log::warn!("[session] keychain session restore: WebDAV client failed ({e:#})");
            return None;
        }
    };
    if let Some(slug) = user.map(str::to_owned) {
        let url = server_url.to_owned();
        tokio::spawn(async move {
            prepare_user_space(&url, Some(&slug), username, password).await;
        });
    }
    log::info!("[session] keychain session restored");
    Some(creds)
}

/// New WebDAV clients on `user`'s space with `password`; persists it in the keychain session.
pub async fn rebuild_creds(
    server_url: &str,
    user: Option<&str>,
    username: Option<String>,
    password: Zeroizing<String>,
    store: &dyn SecretStore,
) -> Result<SessionCreds> {
    let typed = || Some(password.to_string());
    match session_creds(server_url, user, username.clone(), typed()).await {
        Ok(creds) => {
            log::info!("[session] WebDAV clients rebuilt with the new password");
            crate::cli_session::remember(store, server_url, username, typed());
            Ok(creds)
        }
        Err(e) => {
            log::warn!("[session] rebuilding WebDAV client failed: {e:#}");
            Err(e)
        }
    }
}

/// The session's login on `user`'s space (a user change: same password, new base URL).
pub async fn rebase_creds(
    creds: &SessionCreds,
    server_url: &str,
    user: Option<&str>,
) -> Result<SessionCreds> {
    let (username, password) = creds.dav.login();
    session_creds(server_url, user, username, password)
        .await
        .inspect(|_| log::info!("[session] session moved to user {user:?}"))
        .inspect_err(|e| log::warn!("[session] moving the session to user {user:?} failed: {e:#}"))
}

/// Checks the login with a PROPFIND of the server root (a refused login fails with its status).
async fn check_login(dav: &WebDavClient, server_url: &str) -> Result<()> {
    log::info!(
        "[net] checking the login on {} (PROPFIND /)",
        redact_userinfo(server_url)
    );
    match dav.propfind("/").await {
        Ok(entries) => {
            log::info!(
                "[net] login ok on {} ({} entr(ies) at the root)",
                redact_userinfo(server_url),
                entries.len()
            );
            Ok(())
        }
        Err(e) => {
            log::warn!(
                "[net] login check on {} failed: {e:#}",
                redact_userinfo(server_url)
            );
            Err(e)
        }
    }
}

/// Signs in with the WebDAV password (checks the login on the server root), ensures `user`'s
/// space and remembers the session in the keychain. Without a user the session's clients sit on
/// the root and nothing syncs until one is picked.
pub async fn sign_in(
    server_url: &str,
    user: Option<&str>,
    username: Option<String>,
    webdav_password: Option<String>,
    store: &dyn SecretStore,
) -> Result<SessionCreds> {
    log::info!(
        "[session] sign in to {} (login={username:?}, user={user:?})",
        redact_userinfo(server_url)
    );
    match try_sign_in(server_url, user, username.clone(), webdav_password.clone()).await {
        Ok(creds) => {
            log::info!("[session] signed in to {}", redact_userinfo(server_url));
            crate::cli_session::remember(store, server_url, username, webdav_password);
            Ok(creds)
        }
        Err(e) => {
            log::warn!(
                "[session] sign in to {} failed: {e:#}",
                redact_userinfo(server_url)
            );
            Err(e)
        }
    }
}

async fn try_sign_in(
    server_url: &str,
    user: Option<&str>,
    username: Option<String>,
    webdav_password: Option<String>,
) -> Result<SessionCreds> {
    let root = WebDavClient::new(server_url, username.clone(), webdav_password.clone());
    check_login(&root, server_url).await?;
    drop(root);
    prepare_user_space(server_url, user, username.clone(), webdav_password.clone()).await;
    session_creds(server_url, user, username, webdav_password).await
}

/// The server's users, listed from its root.
pub async fn list_users(
    server_url: &str,
    username: Option<String>,
    webdav_password: Option<String>,
) -> Result<Vec<User>> {
    log::info!(
        "[user] listing the users of {}",
        redact_userinfo(server_url)
    );
    with_root_dav(server_url, username, webdav_password, |root| {
        waystone_sync::users::list_users(root).map_err(anyhow::Error::from)
    })
    .await
    .inspect(|users| log::info!("[user] {} user(s) on the server", users.len()))
    .inspect_err(|e| log::warn!("[user] listing users failed: {e:#}"))
}

/// Creates the user called `name`, or joins it when it exists; the caller saves it in the
/// config and moves the session to its space.
pub async fn choose_user(
    server_url: &str,
    username: Option<String>,
    webdav_password: Option<String>,
    name: &str,
) -> Result<User> {
    log::info!("[user] choosing user {name:?}");
    let name = name.to_owned();
    with_root_dav(server_url, username, webdav_password, move |root| {
        create_user(root, &name).map_err(anyhow::Error::from)
    })
    .await
    .inspect(|u| log::info!("[user] chose {} ({})", u.name, u.slug))
    .inspect_err(|e| log::warn!("[user] choosing a user failed: {e:#}"))
}

/// `list_users` with the session's login.
pub async fn list_users_in(creds: &SessionCreds, server_url: &str) -> Result<Vec<User>> {
    let (username, password) = creds.dav.login();
    list_users(server_url, username, password).await
}

/// `choose_user` with the session's login.
pub async fn choose_user_in(creds: &SessionCreds, server_url: &str, name: &str) -> Result<User> {
    let (username, password) = creds.dav.login();
    choose_user(server_url, username, password, name).await
}

/// The profiles of the Lichii data dir `path` (blocking: reads `profiles.dat`).
pub fn lichii_profiles(path: &std::path::Path) -> Result<Vec<LichiiProfileView>> {
    let profiles = helpers::read_lichii_profiles(path)?;
    Ok(profiles
        .into_iter()
        .map(|p| LichiiProfileView {
            id: p.raw_id(),
            name: p.username,
        })
        .collect())
}

/// First-run setup: the same login check as `sign_in` (a PROPFIND of the root), from the setup
/// form's fields, where an empty `username` / `password` means none. No user is picked yet: the
/// session sits on the root until `choose_user` + `rebase_creds`.
pub async fn setup(
    server_url: &str,
    username: &str,
    mut password: String,
    store: &dyn SecretStore,
) -> Result<SessionCreds> {
    log::info!("[session] setup for {}", redact_userinfo(server_url));
    let user = (!username.is_empty()).then(|| username.to_owned());
    let pass = (!password.is_empty()).then(|| password.clone());
    password.zeroize();
    sign_in(server_url, None, user, pass, store).await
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
        crate::cli_session::remember(&store, "http://nopw", Some("bob".into()), None);
        assert!(
            restore_session(&store, "http://nopw", None, None)
                .await
                .is_none(),
            "a user without a stored WebDAV password must be prompted"
        );
        crate::cli_session::remember(&store, "http://srv", Some("bob".into()), Some("pw".into()));
        let creds = restore_session(&store, "http://srv", None, None)
            .await
            .expect("session restored");
        tokio::task::spawn_blocking(move || drop(creds))
            .await
            .unwrap();
        assert!(
            restore_session(&store, "http://other", None, None)
                .await
                .is_none()
        );
        assert!(
            restore_session(&store, "http://srv", None, None)
                .await
                .is_none(),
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
}
