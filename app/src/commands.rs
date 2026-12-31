//! The `#[tauri::command]` layer: thin wrappers over `waystone_desktop` returning its DTOs.
//! The mapping logic sits in plain functions (tested below); commands only wire state + logs.

use crate::error::CmdError;
use crate::progress::TauriSink;
use crate::state::{AppState, BusyGuard};
use crate::{auto_sync, background};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, State};
use waystone_core::conflict::ConflictPolicy;
use waystone_core::url::redact_userinfo;
use waystone_desktop::actions::{HeldSession, drop_off_runtime};
use waystone_desktop::config::{ConfigUser, SyncTarget, WaystoneConfig};
use waystone_desktop::helpers::non_empty;
use waystone_desktop::model::{
    ConflictEntry, DetectedSource, FolderLayout, HistoryView, LichiiProfileView, SnapshotView,
    SourceCatalog, TargetInput, TargetScan,
};
use waystone_desktop::net_status::NoInternetReason;
use waystone_desktop::settings::{SettingsChange, SettingsEffect, apply_settings};
use waystone_desktop::sources::{SourceError, target_at, with_upserted_target, without_target};
use waystone_desktop::sync_run::{RunMode, Selection};
use waystone_desktop::{SessionCreds, actions, cli_session, keychain};
use zeroize::Zeroize;

type CmdResult<T> = Result<T, CmdError>;

const LOG_UI_MAX: usize = 2000;
const SCAN_CONCURRENCY: usize = 2;

// ---------- DTOs ----------

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineInfo {
    pub headline: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub device_id: String,
    pub configured: bool,
    pub server_url: String,
    pub username: Option<String>,
    /// The save space this install syncs; None until one is picked.
    pub user: Option<ConfigUser>,
    pub unlocked: bool,
    pub log_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    pub unlocked: bool,
    pub offline: Option<OfflineInfo>,
}

impl SessionState {
    fn locked(offline: Option<OfflineInfo>) -> Self {
        Self {
            unlocked: false,
            offline,
        }
    }

    const UNLOCKED: Self = Self {
        unlocked: true,
        offline: None,
    };
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInInfo {
    pub needs_webdav_password: bool,
    pub offline: Option<OfflineInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetView {
    pub id: usize,
    pub name: String,
    pub path: String,
    pub adapter: String,
    pub system: String,
    pub preset: Option<String>,
    pub save_dir: Option<String>,
    pub profile: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SelectionInput {
    All,
    Target {
        id: usize,
    },
    #[serde(rename_all = "camelCase")]
    Save {
        id: usize,
        group_key: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModeInput {
    Sync,
    Push,
    Pull,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeepSide {
    Local,
    Remote,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictScan {
    pub conflicts: Vec<ConflictEntry>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyOption {
    pub id: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub server_url: String,
    pub username: Option<String>,
    pub conflict_policy: &'static str,
    pub safety_backup: bool,
    pub auto_sync: bool,
    pub start_at_login: bool,
    pub user: Option<ConfigUser>,
    pub conflict_policies: Vec<PolicyOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsResult {
    pub effect: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

// ---------- pure mapping ----------

pub const POLICIES: [(ConflictPolicy, &str, &str); 2] = [
    (
        ConflictPolicy::NewestWins,
        "newestWins",
        "Newest save wins (older one kept in history)",
    ),
    (ConflictPolicy::Prompt, "prompt", "Ask me"),
];

pub fn policy_id(policy: ConflictPolicy) -> &'static str {
    POLICIES
        .iter()
        .find(|(p, _, _)| *p == policy)
        .map_or("newestWins", |(_, id, _)| id)
}

pub fn policy_from_id(id: &str) -> Result<ConflictPolicy, CmdError> {
    POLICIES
        .iter()
        .find(|(_, pid, _)| *pid == id)
        .map(|(p, _, _)| *p)
        .ok_or_else(|| CmdError::invalid(format!("Unknown conflict policy '{id}'.")))
}

pub fn selection_of(input: SelectionInput) -> Selection {
    match input {
        SelectionInput::All => Selection::All,
        SelectionInput::Target { id } => Selection::Target(id),
        SelectionInput::Save { id, group_key } => Selection::Save {
            target: id,
            group_key,
        },
    }
}

pub fn run_mode_of(mode: ModeInput) -> RunMode {
    match mode {
        ModeInput::Sync => RunMode::Sync,
        ModeInput::Push => RunMode::Push,
        ModeInput::Pull => RunMode::Pull,
    }
}

pub fn offline_info(reason: NoInternetReason) -> OfflineInfo {
    OfflineInfo {
        headline: reason.headline().to_string(),
        detail: reason.detail().to_string(),
    }
}

pub fn target_view(id: usize, target: &SyncTarget) -> TargetView {
    TargetView {
        id,
        name: target.name.clone(),
        path: target.path.display().to_string(),
        adapter: target.adapter.clone(),
        system: target.system.clone(),
        preset: target.preset.clone(),
        save_dir: target.save_dir.as_ref().map(|d| d.display().to_string()),
        profile: target.profile.clone(),
    }
}

pub fn target_views(targets: &[SyncTarget]) -> Vec<TargetView> {
    targets
        .iter()
        .enumerate()
        .map(|(i, t)| target_view(i, t))
        .collect()
}

/// Saves `next` as the config and lists its targets.
fn commit_targets(
    state: &AppState,
    config: &mut WaystoneConfig,
    next: WaystoneConfig,
) -> CmdResult<Vec<TargetView>> {
    state.save_config(&next)?;
    *config = next;
    Ok(target_views(&config.targets))
}

/// Every target id a selection refers to must exist.
pub fn check_selection(selection: &Selection, targets: usize) -> Result<(), CmdError> {
    let id = match selection {
        Selection::All => return Ok(()),
        Selection::Target(id) => *id,
        Selection::Save { target, .. } => *target,
    };
    if id < targets {
        Ok(())
    } else {
        Err(SourceError::NotFound(id).into())
    }
}

pub fn settings_view(config: &WaystoneConfig) -> SettingsView {
    SettingsView {
        server_url: config.server_url.clone(),
        username: config.username.clone(),
        conflict_policy: policy_id(config.conflict_policy),
        safety_backup: config.safety_backup,
        auto_sync: config.auto_sync,
        start_at_login: config.start_at_login,
        user: config.user.clone(),
        conflict_policies: POLICIES
            .iter()
            .map(|(_, id, label)| PolicyOption { id, label })
            .collect(),
    }
}

pub fn effect_id(effect: &SettingsEffect) -> &'static str {
    match effect {
        SettingsEffect::None => "none",
        SettingsEffect::ClearSession => "clearSession",
        SettingsEffect::RebuildCreds(_) => "rebuildCreds",
        SettingsEffect::PasswordNotApplied => "passwordNotApplied",
    }
}

pub fn png_data_url(png: &[u8]) -> String {
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    )
}

pub fn truncate_chars(message: &str, max: usize) -> &str {
    match message.char_indices().nth(max) {
        Some((cut, _)) => &message[..cut],
        None => message,
    }
}

// ---------- logging helpers ----------

fn done<T>(cmd: &str, result: CmdResult<T>, detail: impl FnOnce(&T) -> String) -> CmdResult<T> {
    match &result {
        Ok(v) => log::info!("[ui] cmd {cmd} done ({})", detail(v)),
        Err(e) => log::warn!("[ui] cmd {cmd} failed: {e}"),
    }
    result
}

fn ok_unit(_: &()) -> String {
    "ok".into()
}

/// `f` on a blocking thread; a task that panicked or was cancelled fails as `what`.
async fn run_blocking<T: Send + 'static>(
    what: &str,
    f: impl FnOnce() -> T + Send + 'static,
) -> CmdResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| CmdError::from(anyhow::anyhow!("{what}: {e}")))
}

/// A dialog's pick as a local path; one that is not (a mobile content URI) is logged and dropped.
fn picked_path(picked: Option<tauri_plugin_dialog::FilePath>, what: &str) -> Option<String> {
    picked
        .and_then(|p| {
            p.into_path()
                .inspect_err(|e| log::warn!("[ui] picked {what} is not a local path: {e}"))
                .ok()
        })
        .map(|p: PathBuf| p.display().to_string())
}

/// The session of a command that syncs: signed in (else `locked`) with a user picked (else
/// `no_user`, the sync clients would sit on the server root).
async fn require_session(state: &AppState) -> CmdResult<HeldSession> {
    let held = state.held_session().await.ok_or_else(CmdError::locked)?;
    if state.config.lock().await.user.is_none() {
        log::warn!("[user] no user picked; command refused");
        return Err(CmdError::no_user());
    }
    Ok(held)
}

/// The one-at-a-time slot syncs, conflict resolutions and restores share (`AppState::claim_busy`).
fn claim_busy(state: &AppState) -> CmdResult<BusyGuard> {
    state.claim_busy().ok_or_else(|| {
        CmdError::invalid("A sync or restore is already running. Try again when it finishes.")
    })
}

// ---------- commands ----------

#[tauri::command]
pub async fn app_info(state: State<'_, AppState>) -> CmdResult<AppInfo> {
    log::info!("[ui] cmd app_info");
    let config = state.config.lock().await.clone();
    let unlocked = state.session.read().await.is_some();
    let info = AppInfo {
        version: waystone_desktop::APP_VERSION.to_string(),
        device_id: config.device_id.clone(),
        configured: !config.server_url.is_empty(),
        server_url: config.server_url.clone(),
        username: config.username.clone(),
        user: config.user.clone(),
        unlocked,
        log_dir: state.log_dir().display().to_string(),
    };
    done("app_info", Ok(info), |i| {
        format!(
            "configured={}, unlocked={}, user={:?}",
            i.configured,
            i.unlocked,
            i.user.as_ref().map(|u| &u.slug)
        )
    })
}

#[tauri::command]
pub async fn session_restore(state: State<'_, AppState>) -> CmdResult<SessionState> {
    log::info!("[ui] cmd session_restore");
    let result = restore_into(&state).await;
    done("session_restore", result, |s| {
        format!("unlocked={}, offline={}", s.unlocked, s.offline.is_some())
    })
}

/// Restores the keychain session into `state` when there is none yet. The window's
/// `session_restore` and the auto sync service both call it; `restore_lock` makes the second
/// caller wait and then find the session the first one restored.
pub async fn restore_into(state: &AppState) -> CmdResult<SessionState> {
    let _restoring = state.restore_lock.lock().await;
    if state.session.read().await.is_some() {
        log::info!("[session] session restore: already signed in");
        return Ok(SessionState::UNLOCKED);
    }
    let config = state.config.lock().await.clone();
    if config.server_url.is_empty() {
        log::info!("[session] session restore: no server configured");
        return Ok(SessionState::locked(None));
    }
    let restored = actions::restore_session(
        state.store.as_ref(),
        &config.server_url,
        config.user.as_ref().map(|u| u.slug.as_str()),
        config.username.clone(),
    )
    .await;
    if let Some(creds) = restored {
        state.replace_session(Some(creds)).await;
        return Ok(SessionState::UNLOCKED);
    }
    let offline = actions::offline_reason(config.server_url.clone())
        .await
        .map(offline_info);
    Ok(SessionState::locked(offline))
}

/// The WebDAV username and the password known without asking (`known_webdav_identity`), for the
/// configured server.
fn webdav_identity(state: &AppState, config: &WaystoneConfig) -> (Option<String>, Option<String>) {
    let stored = keychain::load_session(state.store.as_ref(), &config.server_url);
    cli_session::known_webdav_identity(stored.as_ref(), config.username.clone())
}

#[tauri::command]
pub async fn sign_in_info(state: State<'_, AppState>) -> CmdResult<SignInInfo> {
    log::info!("[ui] cmd sign_in_info");
    let config = state.config.lock().await.clone();
    let (username, password) = webdav_identity(&state, &config);
    let needs_webdav_password =
        cli_session::needs_webdav_password(username.as_deref(), password.as_deref());
    let offline = if config.server_url.is_empty() {
        None
    } else {
        actions::offline_reason(config.server_url.clone()).await
    };
    let info = SignInInfo {
        needs_webdav_password,
        offline: offline.map(offline_info),
    };
    done("sign_in_info", Ok(info), |i| {
        format!(
            "needs_webdav_password={}, offline={}",
            i.needs_webdav_password,
            i.offline.is_some()
        )
    })
}

#[tauri::command]
pub async fn sign_in(
    app: AppHandle,
    state: State<'_, AppState>,
    webdav_password: Option<String>,
) -> CmdResult<()> {
    log::info!(
        "[ui] cmd sign_in (webdav_password={})",
        webdav_password.is_some()
    );
    let config = state.config.lock().await.clone();
    let result = async {
        // The sign-in form asks for the WebDAV password only when none is known (`sign_in_info`).
        let (username, known_password) = webdav_identity(&state, &config);
        let creds = actions::sign_in(
            &config.server_url,
            config.user.as_ref().map(|u| u.slug.as_str()),
            username,
            non_empty(webdav_password).or(known_password),
            state.store.as_ref(),
        )
        .await?;
        state.replace_session(Some(creds)).await;
        Ok(())
    }
    .await;
    if result.is_ok() {
        auto_sync::retry_now(&app);
    }
    done("sign_in", result, ok_unit)
}

/// The setup form's first step checks the server URL with the same rule `setup` applies.
#[tauri::command]
pub async fn check_server_url(server_url: String) -> CmdResult<()> {
    log::info!("[ui] cmd check_server_url {}", redact_userinfo(&server_url));
    done("check_server_url", server_url_rule(&server_url), ok_unit)
}

fn server_url_rule(server_url: &str) -> CmdResult<()> {
    waystone_desktop::settings::validate_server_url(server_url.trim()).map_err(CmdError::invalid)
}

#[tauri::command]
pub async fn setup(
    app: AppHandle,
    state: State<'_, AppState>,
    server_url: String,
    username: String,
    mut webdav_password: String,
) -> CmdResult<()> {
    log::info!(
        "[ui] cmd setup server={} user={:?}",
        redact_userinfo(&server_url),
        username
    );
    let result = async {
        if let Err(e) = server_url_rule(&server_url) {
            webdav_password.zeroize();
            return Err(e);
        }
        let server_url = server_url.trim().to_string();
        let creds = actions::setup(
            &server_url,
            &username,
            webdav_password,
            state.store.as_ref(),
        )
        .await?;
        let mut config = state.config.lock().await;
        let next = with_server(&config, server_url, username);
        if let Err(e) = state.save_config(&next) {
            // The new session must not be dropped here, on the async runtime.
            drop_off_runtime(creds);
            return Err(e.into());
        }
        *config = next.clone();
        drop(config);
        // `setup` signs in on the root; a kept user (same server) syncs in its space.
        let creds = match next.user.as_ref() {
            Some(user) => {
                let rebased =
                    actions::rebase_creds(&creds, &next.server_url, Some(&user.slug)).await;
                drop_off_runtime(creds);
                rebased?
            }
            None => creds,
        };
        state.replace_session(Some(creds)).await;
        Ok(())
    }
    .await;
    // The server (and so the session the service can use) may have changed.
    auto_sync::reconfigure(&app).await;
    done("setup", result, ok_unit)
}

/// The config pointed at `server_url`, with `username` (empty for an anonymous server). The
/// user is kept on the same server only: another server has other users.
pub fn with_server(
    config: &WaystoneConfig,
    server_url: String,
    username: String,
) -> WaystoneConfig {
    let user = if server_url == config.server_url {
        config.user.clone()
    } else {
        None
    };
    WaystoneConfig {
        server_url,
        username: non_empty(Some(username)),
        user,
        ..config.clone()
    }
}

/// The config syncing in `user`'s space.
pub fn with_user(config: &WaystoneConfig, user: waystone_core::users::User) -> WaystoneConfig {
    WaystoneConfig {
        user: Some(ConfigUser::from(user)),
        ..config.clone()
    }
}

/// The server's users, for the setup's user step and the settings' picker: on `server_url` with
/// the given login when it is passed, else on the configured server with the session's login.
#[tauri::command]
pub async fn list_users(
    state: State<'_, AppState>,
    server_url: Option<String>,
    username: Option<String>,
    mut webdav_password: Option<String>,
) -> CmdResult<Vec<waystone_core::users::User>> {
    log::info!(
        "[user] cmd list_users server={:?} login={username:?}",
        server_url.as_deref().map(redact_userinfo)
    );
    let result = async {
        match non_empty(server_url) {
            Some(url) => {
                let password = webdav_password.take();
                server_url_rule(&url)?;
                Ok(
                    actions::list_users(url.trim(), non_empty(username), non_empty(password))
                        .await?,
                )
            }
            None => {
                let held = state.held_session().await.ok_or_else(CmdError::locked)?;
                let server_url = state.config.lock().await.server_url.clone();
                Ok(actions::list_users_in(&held, &server_url).await?)
            }
        }
    }
    .await;
    webdav_password.zeroize();
    done("list_users", result, |u| format!("users={}", u.len()))
}

/// Creates or joins the user `name`, saves it in the config and moves the session to its space.
#[tauri::command]
pub async fn choose_user(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> CmdResult<waystone_core::users::User> {
    log::info!("[user] cmd choose_user {name:?}");
    let result = async {
        if name.trim().is_empty() {
            return Err(CmdError::invalid("Name the user."));
        }
        let held = state.held_session().await.ok_or_else(CmdError::locked)?;
        // A sync or restore running now writes to the current user's space: wait for it.
        let _busy = claim_busy(&state)?;
        let server_url = state.config.lock().await.server_url.clone();
        let user = actions::choose_user_in(&held, &server_url, &name).await?;
        let creds = actions::rebase_creds(&held, &server_url, Some(&user.slug)).await?;
        drop(held);
        {
            let mut config = state.config.lock().await;
            let next = with_user(&config, user.clone());
            if let Err(e) = state.save_config(&next) {
                drop_off_runtime(creds);
                return Err(e.into());
            }
            *config = next;
        }
        state.replace_session(Some(creds)).await;
        log::info!("[user] now syncing as {} ({})", user.name, user.slug);
        Ok(user)
    }
    .await;
    auto_sync::reconfigure(&app).await;
    if result.is_ok() {
        auto_sync::retry_now(&app);
    }
    done("choose_user", result, |u| format!("user={}", u.slug))
}

/// The profiles of the Lichii data folder `path` (for the source form's profile select).
#[tauri::command]
pub async fn lichii_profiles(path: String) -> CmdResult<Vec<LichiiProfileView>> {
    log::info!("[saves] cmd lichii_profiles {path}");
    let result = async {
        let folder = PathBuf::from(path);
        Ok(run_blocking("lichii profiles task", move || {
            actions::lichii_profiles(&folder)
        })
        .await??)
    }
    .await;
    done("lichii_profiles", result, |p| {
        format!("profiles={}", p.len())
    })
}

#[tauri::command]
pub async fn list_targets(state: State<'_, AppState>) -> CmdResult<Vec<TargetView>> {
    log::info!("[ui] cmd list_targets");
    let views = target_views(&state.config.lock().await.targets);
    done("list_targets", Ok(views), |v| {
        format!("targets={}", v.len())
    })
}

#[tauri::command]
pub async fn upsert_target(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<usize>,
    target: TargetInput,
) -> CmdResult<Vec<TargetView>> {
    log::info!(
        "[ui] cmd upsert_target id={id:?} name={:?} adapter={} system={} preset={:?}",
        target.name,
        target.adapter,
        target.system,
        target.preset
    );
    let result = async {
        let mut config = state.config.lock().await;
        let next = with_upserted_target(&config, id, target)?;
        commit_targets(&state, &mut config, next)
    }
    .await;
    if result.is_ok() {
        auto_sync::reconfigure(&app).await;
    }
    done("upsert_target", result, |v| format!("targets={}", v.len()))
}

#[tauri::command]
pub async fn remove_target(
    app: AppHandle,
    state: State<'_, AppState>,
    id: usize,
) -> CmdResult<Vec<TargetView>> {
    log::info!("[ui] cmd remove_target id={id}");
    let result = async {
        let mut config = state.config.lock().await;
        let next = without_target(&config, id)?;
        commit_targets(&state, &mut config, next)
    }
    .await;
    if result.is_ok() {
        auto_sync::reconfigure(&app).await;
    }
    done("remove_target", result, |v| format!("targets={}", v.len()))
}

#[tauri::command]
pub async fn source_catalog() -> CmdResult<SourceCatalog> {
    log::info!("[ui] cmd source_catalog");
    done(
        "source_catalog",
        Ok(waystone_desktop::source_catalog()),
        |c| format!("adapters={}, presets={}", c.adapters.len(), c.presets.len()),
    )
}

#[tauri::command]
pub async fn scan_target(state: State<'_, AppState>, id: usize) -> CmdResult<TargetScan> {
    log::info!("[ui] cmd scan_target id={id}");
    let result = async {
        let creds = require_session(&state).await?;
        let config = state.config.lock().await.clone();
        let target = target_at(&config, id)?;
        Ok(actions::scan_target(&target, id, &creds, &config).await?)
    }
    .await;
    done(&format!("scan_target id={id}"), result, scan_detail)
}

fn scan_detail(s: &TargetScan) -> String {
    format!(
        "rows={}, conflicts={}, error={}",
        s.rows.len(),
        s.conflicts.len(),
        s.error.is_some()
    )
}

#[tauri::command]
pub async fn scan_all(state: State<'_, AppState>) -> CmdResult<Vec<TargetScan>> {
    log::info!("[ui] cmd scan_all");
    let result = async {
        let creds = require_session(&state).await?;
        let config = Arc::new(state.config.lock().await.clone());
        let gate = Arc::new(tokio::sync::Semaphore::new(SCAN_CONCURRENCY));
        let mut tasks = tokio::task::JoinSet::new();
        for (id, target) in config.targets.iter().cloned().enumerate() {
            let (creds, config, gate) = (creds.clone(), Arc::clone(&config), Arc::clone(&gate));
            tasks.spawn(async move {
                let _permit = gate.acquire_owned().await;
                let scan = actions::scan_target(&target, id, &creds, &config)
                    .await
                    .unwrap_or_else(|e| {
                        log::warn!("[sync] scan target {id} task failed: {e:#}");
                        TargetScan {
                            target_id: id,
                            rows: vec![],
                            conflicts: vec![],
                            error: Some(format!("{e:#}")),
                        }
                    });
                drop(creds);
                scan
            });
        }
        let mut scans = Vec::with_capacity(config.targets.len());
        while let Some(joined) = tasks.join_next().await {
            scans.push(joined.map_err(|e| CmdError::from(anyhow::anyhow!("scan task: {e}")))?);
        }
        scans.sort_by_key(|s| s.target_id);
        Ok(scans)
    }
    .await;
    done("scan_all", result, |v| {
        format!(
            "targets={}, rows={}, errors={}",
            v.len(),
            v.iter().map(|s| s.rows.len()).sum::<usize>(),
            v.iter().filter(|s| s.error.is_some()).count()
        )
    })
}

#[tauri::command]
pub async fn start_sync(
    app: AppHandle,
    state: State<'_, AppState>,
    selection: SelectionInput,
    mode: ModeInput,
) -> CmdResult<()> {
    log::info!("[ui] cmd start_sync selection={selection:?} mode={mode:?}");
    let result = async {
        let creds = require_session(&state).await?;
        let config = state.config.lock().await.clone();
        let selection = selection_of(selection);
        check_selection(&selection, config.targets.len())?;
        let busy = claim_busy(&state)?;
        let sink = TauriSink::for_run(app, &state.sync_cancel, false);
        let mode = run_mode_of(mode);
        // run_sync drops its clone on a blocking thread; `creds` drops through HeldSession.
        let creds = SessionCreds::clone(&creds);
        tauri::async_runtime::spawn(async move {
            let targets = config.targets.clone();
            let summary =
                actions::run_sync(selection, mode, targets, config, creds, sink.clone()).await;
            log::info!("[sync] gui run finished: {}", summary.headline());
            // Freed before `finished`: the window may start the next sync as soon as it hears it.
            drop(busy);
            sink.finished(&summary);
        });
        Ok(())
    }
    .await;
    done("start_sync", result, |_| "spawned".into())
}

#[tauri::command]
pub async fn cancel_sync(state: State<'_, AppState>) -> CmdResult<()> {
    log::info!("[ui] cmd cancel_sync (busy={})", state.is_busy());
    state.sync_cancel.store(true, Ordering::SeqCst);
    done("cancel_sync", Ok(()), ok_unit)
}

#[tauri::command]
pub async fn scan_conflicts(state: State<'_, AppState>) -> CmdResult<ConflictScan> {
    log::info!("[ui] cmd scan_conflicts");
    let result = async {
        let creds = require_session(&state).await?;
        let config = state.config.lock().await.clone();
        let (conflicts, error) =
            actions::scan_conflicts(config.targets.clone(), &creds, &config).await?;
        Ok(ConflictScan { conflicts, error })
    }
    .await;
    done("scan_conflicts", result, |c| {
        format!(
            "conflicts={}, error={}",
            c.conflicts.len(),
            c.error.is_some()
        )
    })
}

#[tauri::command]
pub async fn resolve_conflict(
    state: State<'_, AppState>,
    target_id: usize,
    group_key: String,
    keep: KeepSide,
    remote_hash: String,
    head_mtime: String,
) -> CmdResult<()> {
    log::info!("[ui] cmd resolve_conflict target={target_id} key={group_key} keep={keep:?}");
    let result = async {
        let creds = require_session(&state).await?;
        let config = state.config.lock().await.clone();
        let target = target_at(&config, target_id)?;
        let _busy = claim_busy(&state)?;
        match keep {
            KeepSide::Local => {
                actions::resolve_keep_local(&target, &group_key, &creds, &config).await?
            }
            KeepSide::Remote => {
                actions::resolve_keep_remote(
                    &target,
                    &group_key,
                    &remote_hash,
                    &head_mtime,
                    &creds,
                    &config,
                )
                .await?
            }
        }
        Ok(())
    }
    .await;
    done("resolve_conflict", result, ok_unit)
}

#[tauri::command]
pub async fn load_history(state: State<'_, AppState>, id: usize) -> CmdResult<Vec<HistoryView>> {
    log::info!("[ui] cmd load_history id={id}");
    let result = async {
        let creds = require_session(&state).await?;
        let target = target_at(&*state.config.lock().await, id)?;
        Ok(actions::load_history(&target, id, &creds).await?)
    }
    .await;
    done("load_history", result, |v| format!("entries={}", v.len()))
}

#[tauri::command]
pub async fn restore_history(
    state: State<'_, AppState>,
    id: usize,
    save_key: String,
    hash: String,
) -> CmdResult<()> {
    log::info!("[ui] cmd restore_history id={id} key={save_key}");
    let result = async {
        let creds = require_session(&state).await?;
        let config = state.config.lock().await.clone();
        let target = target_at(&config, id)?;
        let _busy = claim_busy(&state)?;
        actions::restore_history(&target, save_key, hash, &creds, config.safety_backup).await?;
        Ok(())
    }
    .await;
    done("restore_history", result, ok_unit)
}

#[tauri::command]
pub async fn load_snapshots(state: State<'_, AppState>, id: usize) -> CmdResult<Vec<SnapshotView>> {
    log::info!("[ui] cmd load_snapshots id={id}");
    let result = async {
        let target = target_at(&*state.config.lock().await, id)?;
        Ok(actions::load_snapshots(&target, id).await?)
    }
    .await;
    done("load_snapshots", result, |v| {
        format!("snapshots={}", v.len())
    })
}

#[tauri::command]
pub async fn restore_snapshot(
    state: State<'_, AppState>,
    id: usize,
    save_key: String,
    timestamp: String,
) -> CmdResult<()> {
    log::info!("[ui] cmd restore_snapshot id={id} key={save_key} ts={timestamp}");
    let result = async {
        let config = state.config.lock().await.clone();
        let target = target_at(&config, id)?;
        let _busy = claim_busy(&state)?;
        actions::restore_snapshot(&target, save_key, timestamp, config.safety_backup).await?;
        Ok(())
    }
    .await;
    done("restore_snapshot", result, ok_unit)
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CmdResult<SettingsView> {
    log::info!("[ui] cmd get_settings");
    let view = settings_view(&*state.config.lock().await);
    done("get_settings", Ok(view), |v| {
        format!(
            "policy={}, safety_backup={}, auto_sync={}, start_at_login={}",
            v.conflict_policy, v.safety_backup, v.auto_sync, v.start_at_login
        )
    })
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "Tauri maps each setting to a top-level command argument"
)]
pub async fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    server_url: String,
    username: Option<String>,
    mut webdav_password: Option<String>,
    conflict_policy: String,
    safety_backup: bool,
    auto_sync: bool,
    start_at_login: bool,
) -> CmdResult<SettingsResult> {
    log::info!(
        "[ui] cmd save_settings server={} user={username:?} password={} policy={conflict_policy} safety_backup={safety_backup} auto_sync={auto_sync} start_at_login={start_at_login}",
        redact_userinfo(&server_url),
        webdav_password.is_some()
    );
    let result = async {
        let conflict_policy = match policy_from_id(&conflict_policy) {
            Ok(policy) => policy,
            Err(e) => {
                webdav_password.zeroize();
                return Err(e);
            }
        };
        let change = SettingsChange {
            server_url: server_url.trim().to_string(),
            username,
            webdav_password,
            conflict_policy,
            safety_backup,
            auto_sync,
            start_at_login,
            // The user changes through `choose_user`.
            user: None,
        };
        let unlocked = state.session.read().await.is_some();
        let (effect, config) = {
            let mut config = state.config.lock().await;
            let mut next = config.clone();
            let effect = apply_settings(&mut next, change, unlocked)
                .map_err(|e| CmdError::invalid(format!("{e:#}")))?;
            state.save_config(&next)?;
            *config = next.clone();
            (effect, next)
        };
        background::apply_login_item(&app, config.start_at_login);
        let id = effect_id(&effect);
        match effect {
            SettingsEffect::ClearSession => state.forget_session().await,
            SettingsEffect::RebuildCreds(password) => {
                // Signed out since `apply_settings` saw a session: no new session behind its back.
                let held = state.held_session().await.ok_or_else(CmdError::locked)?;
                let user = config.user.as_ref().map(|u| u.slug.as_str());
                let creds = match password {
                    Some(password) => {
                        actions::rebuild_creds(
                            &config.server_url,
                            user,
                            config.username.clone(),
                            password,
                            state.store.as_ref(),
                        )
                        .await?
                    }
                    None => actions::rebase_creds(&held, &config.server_url, user).await?,
                };
                drop(held);
                state.replace_session(Some(creds)).await;
            }
            SettingsEffect::None | SettingsEffect::PasswordNotApplied => {}
        }
        Ok(SettingsResult { effect: id })
    }
    .await;
    // Also after a failed credentials rebuild: the config was saved by then.
    auto_sync::reconfigure(&app).await;
    done("save_settings", result, |r| format!("effect={}", r.effect))
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> CmdResult<()> {
    log::info!("[ui] cmd logout");
    state.forget_session().await;
    done("logout", Ok(()), ok_unit)
}

#[tauri::command]
pub async fn game_art(
    state: State<'_, AppState>,
    id: usize,
    group_key: String,
) -> CmdResult<Option<String>> {
    log::info!("[ui] cmd game_art id={id} key={group_key}");
    let result = async {
        let target = target_at(&*state.config.lock().await, id)?;
        if let Some(hit) = state.cached_art(&target, &group_key) {
            log::info!("[ui] game_art id={id}: cached");
            return Ok(hit);
        }
        let (blocking_target, key) = (target.clone(), group_key.clone());
        let png = run_blocking("icon task", move || {
            actions::nds_icon_png(&blocking_target, &key)
        })
        .await??;
        let url = png.as_deref().map(png_data_url);
        state.cache_art(&target, &group_key, url.clone());
        Ok(url)
    }
    .await;
    done("game_art", result, |a| format!("found={}", a.is_some()))
}

#[tauri::command]
pub async fn open_path(app: AppHandle, path: String) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    log::info!("[ui] cmd open_path {path}");
    let result = check_folder(&path).and_then(|()| {
        app.opener()
            .open_path(path.clone(), None::<&str>)
            .map_err(|e| CmdError::from(anyhow::anyhow!("opening {path} failed: {e}")))
    });
    done("open_path", result, ok_unit)
}

/// `open_path` only opens folders: opening a file would launch it (an executable runs).
pub fn check_folder(path: &str) -> CmdResult<()> {
    if std::path::Path::new(path).is_dir() {
        Ok(())
    } else {
        Err(CmdError::invalid(format!("{path} is not a folder.")))
    }
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> CmdResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    log::info!("[ui] cmd pick_folder");
    let result = run_blocking("folder picker", move || {
        picked_path(app.dialog().file().blocking_pick_folder(), "folder")
    })
    .await;
    done("pick_folder", result, |p| format!("picked={}", p.is_some()))
}

#[tauri::command]
pub async fn detect_sources(state: State<'_, AppState>) -> CmdResult<Vec<DetectedSource>> {
    log::info!("[ui] cmd detect_sources");
    let config = state.config.lock().await.clone();
    let result = run_blocking("emulator detection", move || {
        waystone_desktop::detect_installed(&config)
    })
    .await;
    done("detect_sources", result, |found| {
        let fresh = found.iter().filter(|d| !d.already_added).count();
        format!("found={}, new={fresh}", found.len())
    })
}

#[tauri::command]
pub async fn pick_emulator_app(app: AppHandle) -> CmdResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    log::info!("[ui] cmd pick_emulator_app");
    let result = run_blocking("emulator app picker", move || {
        let mut dialog = app.dialog().file();
        if cfg!(windows) {
            dialog = dialog.add_filter("Applications", &["exe"]);
        }
        picked_path(dialog.blocking_pick_file(), "app")
    })
    .await;
    done("pick_emulator_app", result, |p| {
        format!("picked={}", p.is_some())
    })
}

#[tauri::command]
pub async fn detect_from_executable(
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<DetectedSource> {
    log::info!("[ui] cmd detect_from_executable path={path}");
    let config = state.config.lock().await.clone();
    let result = run_blocking("emulator detection", move || {
        waystone_desktop::detect_from_executable(std::path::Path::new(&path), &config)
    })
    .await
    .and_then(|r| r.map_err(CmdError::from));
    done("detect_from_executable", result, |d| {
        format!(
            "emulator={} origin={} saves={:?}",
            d.emulator, d.origin, d.save_count
        )
    })
}

/// What the chosen source folder holds: the form's adapter and system, from the folder alone.
#[tauri::command]
pub async fn detect_folder_layout(path: String) -> CmdResult<FolderLayout> {
    log::info!("[ui] cmd detect_folder_layout path={path}");
    let result = run_blocking("folder layout detection", move || {
        waystone_desktop::detect_folder_layout(std::path::Path::new(&path))
    })
    .await;
    done("detect_folder_layout", result, |l| match l {
        FolderLayout::Detected { adapter, .. } => format!("detected adapter={adapter}"),
        FolderLayout::Empty => "empty".into(),
        FolderLayout::Missing => "missing".into(),
        FolderLayout::Unreadable { .. } => "unreadable".into(),
    })
}

#[tauri::command]
pub async fn log_ui(level: LogLevel, message: String) -> CmdResult<()> {
    let message = truncate_chars(&message, LOG_UI_MAX);
    match level {
        LogLevel::Info => log::info!("[ui] {message}"),
        LogLevel::Warn => log::warn!("[ui] {message}"),
        LogLevel::Error => log::error!("[ui] {message}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;
    use serde_json::json;
    use std::path::Path;

    fn sel(v: serde_json::Value) -> Selection {
        selection_of(serde_json::from_value(v).unwrap())
    }

    #[test]
    fn selection_json_maps_to_selection() {
        assert_eq!(sel(json!({"kind": "all"})), Selection::All);
        assert_eq!(
            sel(json!({"kind": "target", "id": 3})),
            Selection::Target(3)
        );
        assert_eq!(
            sel(json!({"kind": "save", "id": 1, "groupKey": "k"})),
            Selection::Save {
                target: 1,
                group_key: "k".into()
            }
        );
    }

    #[test]
    fn mode_strings_map_to_run_mode() {
        let m = |s: &str| run_mode_of(serde_json::from_value(json!(s)).unwrap());
        assert_eq!(m("sync"), RunMode::Sync);
        assert_eq!(m("push"), RunMode::Push);
        assert_eq!(m("pull"), RunMode::Pull);
        assert!(serde_json::from_value::<ModeInput>(json!("both")).is_err());
    }

    #[test]
    fn check_selection_rejects_unknown_target_ids() {
        assert!(check_selection(&Selection::All, 0).is_ok());
        assert!(check_selection(&Selection::Target(1), 2).is_ok());
        assert_eq!(
            check_selection(&Selection::Target(2), 2).unwrap_err().code,
            ErrorCode::NotFound
        );
        let save = Selection::Save {
            target: 5,
            group_key: "k".into(),
        };
        assert_eq!(
            check_selection(&save, 2).unwrap_err().code,
            ErrorCode::NotFound
        );
    }

    #[test]
    fn policy_ids_round_trip() {
        for (policy, id, _) in POLICIES {
            assert_eq!(policy_id(policy), id);
            assert_eq!(policy_from_id(id).unwrap(), policy);
        }
        assert_eq!(policy_id(ConflictPolicy::NewestWins), "newestWins");
        assert_eq!(
            policy_from_id("newest-wins").unwrap_err().code,
            ErrorCode::Invalid
        );
    }

    #[test]
    fn settings_view_lists_policies_with_ids() {
        let config = WaystoneConfig {
            server_url: "https://srv".into(),
            username: Some("kev".into()),
            conflict_policy: ConflictPolicy::Prompt,
            safety_backup: false,
            auto_sync: false,
            start_at_login: true,
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(settings_view(&config)).unwrap(),
            json!({
                "serverUrl": "https://srv",
                "username": "kev",
                "conflictPolicy": "prompt",
                "safetyBackup": false,
                "autoSync": false,
                "startAtLogin": true,
                "user": null,
                "conflictPolicies": [
                    {"id": "newestWins", "label": "Newest save wins (older one kept in history)"},
                    {"id": "prompt", "label": "Ask me"}
                ]
            })
        );
    }

    #[test]
    fn settings_effects_have_ids() {
        assert_eq!(effect_id(&SettingsEffect::None), "none");
        assert_eq!(effect_id(&SettingsEffect::ClearSession), "clearSession");
        assert_eq!(
            effect_id(&SettingsEffect::RebuildCreds(Some(
                zeroize::Zeroizing::new("x".into())
            ))),
            "rebuildCreds"
        );
        assert_eq!(
            effect_id(&SettingsEffect::PasswordNotApplied),
            "passwordNotApplied"
        );
    }

    #[test]
    fn target_view_serializes_the_contract_shape() {
        let mut t = SyncTarget::plain("Roms", Path::new("/roms"), "rom_keyed", "");
        t.preset = Some("retroarch".into());
        t.save_dir = Some("/saves".into());
        assert_eq!(
            serde_json::to_value(target_view(4, &t)).unwrap(),
            json!({
                "id": 4, "name": "Roms", "path": "/roms", "adapter": "rom_keyed", "system": "",
                "preset": "retroarch", "saveDir": "/saves", "profile": null
            })
        );
        let plain = SyncTarget::plain("JKSV", Path::new("/j"), "jksv", "switch");
        let v = serde_json::to_value(target_view(0, &plain)).unwrap();
        assert_eq!(v["preset"], serde_json::Value::Null);
        assert_eq!(v["saveDir"], serde_json::Value::Null);
    }

    #[test]
    fn offline_info_uses_the_shared_banner_text() {
        assert_eq!(
            offline_info(NoInternetReason::NoNetwork),
            OfflineInfo {
                headline: "No internet connection detected.".into(),
                detail: "Check your Wi-Fi settings and try again.".into()
            }
        );
    }

    #[test]
    fn png_bytes_become_a_data_url() {
        assert_eq!(png_data_url(b"abc"), "data:image/png;base64,YWJj");
    }

    #[test]
    fn ui_log_messages_are_truncated_on_a_char_boundary() {
        assert_eq!(truncate_chars("short", 2000), "short");
        let long = "é".repeat(2500);
        let cut = truncate_chars(&long, 2000);
        assert_eq!(cut.chars().count(), 2000);
    }

    #[test]
    fn only_existing_folders_can_be_opened() {
        let dir = std::env::temp_dir();
        assert!(check_folder(&dir.display().to_string()).is_ok());
        let file = dir.join(format!("waystone-open-{}.txt", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        let err = check_folder(&file.display().to_string()).unwrap_err();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(err.code, ErrorCode::Invalid);
        assert_eq!(
            check_folder("/no/such/waystone/dir").unwrap_err().code,
            ErrorCode::Invalid
        );
    }

    #[test]
    fn server_url_rule_trims_and_needs_http() {
        assert!(server_url_rule(" https://dav.example.test ").is_ok());
        assert_eq!(server_url_rule("").unwrap_err().code, ErrorCode::Invalid);
        assert_eq!(
            server_url_rule("ftp://x").unwrap_err().code,
            ErrorCode::Invalid
        );
    }

    #[test]
    fn with_server_sets_url_and_username_and_keeps_the_rest() {
        let config = WaystoneConfig {
            device_id: "dev".into(),
            targets: vec![SyncTarget::plain("A", Path::new("/a"), "jksv", "switch")],
            ..Default::default()
        };
        let next = with_server(&config, "https://dav.example.test".into(), "kev".into());
        assert_eq!(next.server_url, "https://dav.example.test");
        assert_eq!(next.username.as_deref(), Some("kev"));
        assert_eq!((next.device_id.as_str(), next.targets.len()), ("dev", 1));
        let anonymous = with_server(&config, "http://nas".into(), String::new());
        assert_eq!(anonymous.username, None);
    }

    fn kevin() -> ConfigUser {
        ConfigUser {
            slug: "kevin".into(),
            name: "Kevin".into(),
        }
    }

    #[test]
    fn with_server_keeps_the_user_on_the_same_server_only() {
        let config = WaystoneConfig {
            server_url: "https://dav.example.test".into(),
            user: Some(kevin()),
            ..Default::default()
        };
        let same = with_server(&config, "https://dav.example.test".into(), "kev".into());
        assert_eq!(same.user, Some(kevin()));
        let other = with_server(&config, "https://other.example.test".into(), "kev".into());
        assert_eq!(other.user, None, "another server's users differ");
    }

    #[test]
    fn settings_view_shows_the_user() {
        let config = WaystoneConfig {
            user: Some(kevin()),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(settings_view(&config)).unwrap()["user"],
            json!({"slug": "kevin", "name": "Kevin"})
        );
    }

    #[test]
    fn target_view_carries_the_lichii_profile() {
        let mut t = SyncTarget::plain("L", Path::new("/l"), "lichii", "switch");
        t.profile = Some("00ff".into());
        assert_eq!(
            serde_json::to_value(target_view(0, &t)).unwrap()["profile"],
            json!("00ff")
        );
    }

    #[test]
    fn with_user_sets_the_chosen_user() {
        let config = WaystoneConfig::default();
        let next = with_user(
            &config,
            waystone_core::users::User {
                slug: "kevin".into(),
                name: "Kevin".into(),
            },
        );
        assert_eq!(next.user, Some(kevin()));
    }
}
