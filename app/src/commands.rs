//! The `#[tauri::command]` layer: thin wrappers over `waystone_desktop` returning its DTOs.
//! The mapping logic sits in plain functions (tested below); commands only wire state + logs.

use crate::error::CmdError;
use crate::progress::TauriSink;
use crate::state::{AppState, BusyGuard, HeldSession, drop_off_runtime};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, State};
use waystone_core::conflict::ConflictPolicy;
use waystone_core::url::redact_userinfo;
use waystone_desktop::config::{SyncTarget, WaystoneConfig, validate_sync_target};
use waystone_desktop::model::{
    ConflictEntry, DetectedSource, HistoryView, SetupOutcome, SnapshotView, SourceCatalog,
    TargetScan,
};
use waystone_desktop::net_status::NoInternetReason;
use waystone_desktop::settings::{SettingsChange, SettingsEffect, apply_settings};
use waystone_desktop::sync_run::{RunMode, Selection};
use waystone_desktop::{SessionCreds, actions, cli_session, helpers, keychain, vault_ops};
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
pub struct UnlockInfo {
    pub encrypted: Option<bool>,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetInput {
    pub name: String,
    pub path: String,
    pub adapter: String,
    pub system: String,
    pub preset: Option<String>,
    pub save_dir: Option<String>,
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
    }
}

pub fn target_views(targets: &[SyncTarget]) -> Vec<TargetView> {
    targets
        .iter()
        .enumerate()
        .map(|(i, t)| target_view(i, t))
        .collect()
}

/// The target `input` describes; an edit keeps the per-target data the form does not show
/// (`titles`).
/// ROM-keyed adapters have no system (the form sends ""); an adapter tied to one system gets it.
pub fn target_from_input(input: TargetInput, existing: Option<&SyncTarget>) -> SyncTarget {
    let system = if helpers::is_rom_keyed(&input.adapter) {
        String::new()
    } else if let Some(fixed) = helpers::fixed_system(&input.adapter) {
        fixed.to_string()
    } else {
        input.system
    };
    SyncTarget {
        name: input.name.trim().to_string(),
        path: PathBuf::from(input.path),
        adapter: input.adapter,
        system,
        save_dir: non_empty(input.save_dir).map(PathBuf::from),
        preset: non_empty(input.preset),
        titles: existing.map(|t| t.titles.clone()).unwrap_or_default(),
    }
}

fn no_source(id: usize) -> CmdError {
    CmdError::not_found(format!("No source #{id}."))
}

pub fn target_at(config: &WaystoneConfig, id: usize) -> Result<SyncTarget, CmdError> {
    config.targets.get(id).cloned().ok_or_else(|| no_source(id))
}

/// The config with target `id` replaced by `input`, or `input` added when `id` is None.
pub fn with_upserted_target(
    config: &WaystoneConfig,
    id: Option<usize>,
    input: TargetInput,
) -> CmdResult<WaystoneConfig> {
    let existing = id.map(|i| target_at(config, i)).transpose()?;
    let target = target_from_input(input, existing.as_ref());
    validate_sync_target(&target).map_err(|e| CmdError::invalid(format!("{e:#}")))?;
    let mut next = config.clone();
    match id {
        Some(i) => next.targets[i] = target,
        None => next.targets.push(target),
    }
    Ok(next)
}

/// The config without target `id`.
pub fn without_target(config: &WaystoneConfig, id: usize) -> CmdResult<WaystoneConfig> {
    target_at(config, id)?;
    let mut next = config.clone();
    next.targets.remove(id);
    Ok(next)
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
        Err(no_source(id))
    }
}

pub fn settings_view(config: &WaystoneConfig) -> SettingsView {
    SettingsView {
        server_url: config.server_url.clone(),
        username: config.username.clone(),
        conflict_policy: policy_id(config.conflict_policy),
        safety_backup: config.safety_backup,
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

fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|v| !v.is_empty())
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

async fn require_session(state: &AppState) -> CmdResult<HeldSession> {
    state.held_session().await.ok_or_else(CmdError::locked)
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
        unlocked,
        log_dir: state.log_dir().display().to_string(),
    };
    done("app_info", Ok(info), |i| {
        format!("configured={}, unlocked={}", i.configured, i.unlocked)
    })
}

#[tauri::command]
pub async fn session_restore(state: State<'_, AppState>) -> CmdResult<SessionState> {
    log::info!("[ui] cmd session_restore");
    let result = async {
        if state.session.read().await.is_some() {
            return Ok(SessionState::UNLOCKED);
        }
        let config = state.config.lock().await.clone();
        if config.server_url.is_empty() {
            return Ok(SessionState::locked(None));
        }
        let restored = actions::restore_session(
            state.store.as_ref(),
            &config.server_url,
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
    .await;
    done("session_restore", result, |s| {
        format!("unlocked={}, offline={}", s.unlocked, s.offline.is_some())
    })
}

/// The WebDAV username and the password known without asking (`known_webdav_identity`), for the
/// configured server.
fn webdav_identity(state: &AppState, config: &WaystoneConfig) -> (Option<String>, Option<String>) {
    let stored = keychain::load_session(state.store.as_ref(), &config.server_url);
    cli_session::known_webdav_identity(stored.as_ref(), config.username.clone())
}

#[tauri::command]
pub async fn unlock_info(state: State<'_, AppState>) -> CmdResult<UnlockInfo> {
    log::info!("[ui] cmd unlock_info");
    let config = state.config.lock().await.clone();
    let (username, password) = webdav_identity(&state, &config);
    let needs_webdav_password =
        cli_session::needs_webdav_password(username.as_deref(), password.as_deref());
    let offline = if config.server_url.is_empty() {
        None
    } else {
        actions::offline_reason(config.server_url.clone()).await
    };
    let encrypted = if offline.is_some() || config.server_url.is_empty() {
        None
    } else {
        probe_encrypted(&config.server_url, username, password).await
    };
    let info = UnlockInfo {
        encrypted,
        needs_webdav_password,
        offline: offline.map(offline_info),
    };
    done("unlock_info", Ok(info), |i| {
        format!(
            "encrypted={:?}, needs_webdav_password={}, offline={}",
            i.encrypted,
            i.needs_webdav_password,
            i.offline.is_some()
        )
    })
}

/// keys.json mode of the server; None when it cannot be read (no vault, auth, network).
async fn probe_encrypted(
    server_url: &str,
    username: Option<String>,
    password: Option<String>,
) -> Option<bool> {
    log::info!(
        "[vault] probing /keys.json mode on {}",
        redact_userinfo(server_url)
    );
    let dav = waystone_desktop::webdav::WebDavClient::new(server_url, username, password);
    match dav.get("/keys.json").await {
        Ok(Some(keys)) => match vault_ops::detect_mode(&keys) {
            Ok(mode) => Some(mode == waystone_core::crypto::KeysMode::Encrypted),
            Err(e) => {
                log::warn!("[vault] keys.json mode probe: unreadable ({e:#})");
                None
            }
        },
        Ok(None) => {
            log::info!("[vault] keys.json mode probe: no keys.json on the server");
            None
        }
        Err(e) => {
            log::warn!("[vault] keys.json mode probe failed: {e:#}");
            None
        }
    }
}

#[tauri::command]
pub async fn unlock(
    state: State<'_, AppState>,
    secret: Option<String>,
    webdav_password: Option<String>,
    recovery: bool,
) -> CmdResult<()> {
    log::info!(
        "[ui] cmd unlock (recovery={recovery}, secret={}, webdav_password={})",
        secret.is_some(),
        webdav_password.is_some()
    );
    let config = state.config.lock().await.clone();
    let result = async {
        // The unlock form asks for the WebDAV password only when none is known (`unlock_info`).
        let (username, known_password) = webdav_identity(&state, &config);
        let creds = actions::unlock(
            &config.server_url,
            username,
            non_empty(secret),
            non_empty(webdav_password).or(known_password),
            recovery,
            state.store.as_ref(),
        )
        .await?;
        state.replace_session(Some(creds)).await;
        Ok(())
    }
    .await;
    done("unlock", result, ok_unit)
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
    state: State<'_, AppState>,
    server_url: String,
    username: String,
    mut password: String,
    mut passphrase: Option<String>,
) -> CmdResult<SetupOutcome> {
    log::info!(
        "[ui] cmd setup server={} user={:?} encrypt={}",
        redact_userinfo(&server_url),
        username,
        passphrase.is_some()
    );
    let result = async {
        if let Err(e) = server_url_rule(&server_url) {
            password.zeroize();
            passphrase.zeroize();
            return Err(e);
        }
        let server_url = server_url.trim().to_string();
        let result = actions::setup(
            &server_url,
            &username,
            password,
            non_empty(passphrase),
            state.store.as_ref(),
        )
        .await;
        if keeps_server(&result) {
            let mut config = state.config.lock().await;
            let next = with_server(&config, server_url, username);
            if let Err(e) = state.save_config(&next) {
                // The new session must not be dropped here, on the async runtime.
                if let Ok((creds, _)) = result {
                    drop_off_runtime(creds);
                }
                return Err(e.into());
            }
            *config = next;
        }
        let (creds, outcome) = result?;
        state.replace_session(Some(creds)).await;
        Ok(outcome)
    }
    .await;
    done("setup", result, |o| {
        format!("encrypted={}, joined={}", o.encrypted, o.joined)
    })
}

/// Setup configures the server when it worked, and when the server already has a vault: the GUI
/// then unlocks that server, which reads its URL and username from the config (as the CLI does).
fn keeps_server<T>(result: &anyhow::Result<T>) -> bool {
    match result {
        Ok(_) => true,
        Err(e) => e.is::<vault_ops::VaultExists>(),
    }
}

/// The config pointed at `server_url`, with `username` (empty for an anonymous server).
pub fn with_server(
    config: &WaystoneConfig,
    server_url: String,
    username: String,
) -> WaystoneConfig {
    WaystoneConfig {
        server_url,
        username: non_empty(Some(username)),
        ..config.clone()
    }
}

#[tauri::command]
pub async fn save_recovery_file(state: State<'_, AppState>, mut key: String) -> CmdResult<String> {
    log::info!("[ui] cmd save_recovery_file");
    let device_id = state.config.lock().await.device_id.clone();
    let result = actions::save_recovery_file(&key, &device_id)
        .map(|p| p.display().to_string())
        .map_err(CmdError::from);
    key.zeroize();
    done("save_recovery_file", result, |p| p.clone())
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
    done("upsert_target", result, |v| format!("targets={}", v.len()))
}

#[tauri::command]
pub async fn remove_target(state: State<'_, AppState>, id: usize) -> CmdResult<Vec<TargetView>> {
    log::info!("[ui] cmd remove_target id={id}");
    let result = async {
        let mut config = state.config.lock().await;
        let next = without_target(&config, id)?;
        commit_targets(&state, &mut config, next)
    }
    .await;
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
        state.sync_cancel.store(false, Ordering::SeqCst);
        let sink = Arc::new(TauriSink {
            app,
            cancel: Arc::clone(&state.sync_cancel),
        });
        let mode = run_mode_of(mode);
        // run_sync drops its clone on a blocking thread; `creds` drops through HeldSession.
        let creds = SessionCreds::clone(&creds);
        tauri::async_runtime::spawn(async move {
            let targets = config.targets.clone();
            let dyn_sink: Arc<dyn waystone_sync::engine::SyncProgressSink + Send + Sync> =
                sink.clone();
            let summary =
                actions::run_sync(selection, mode, targets, config, creds, dyn_sink).await;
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
            "policy={}, safety_backup={}",
            v.conflict_policy, v.safety_backup
        )
    })
}

#[tauri::command]
pub async fn save_settings(
    state: State<'_, AppState>,
    server_url: String,
    username: Option<String>,
    mut webdav_password: Option<String>,
    conflict_policy: String,
    safety_backup: bool,
) -> CmdResult<SettingsResult> {
    log::info!(
        "[ui] cmd save_settings server={} user={username:?} password={} policy={conflict_policy} safety_backup={safety_backup}",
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
        let id = effect_id(&effect);
        match effect {
            SettingsEffect::ClearSession => state.forget_session().await,
            SettingsEffect::RebuildCreds(password) => {
                let vault = require_session(&state).await?.vault.clone();
                let creds = actions::rebuild_creds(
                    &config.server_url,
                    config.username.clone(),
                    password,
                    vault,
                    state.store.as_ref(),
                )
                .await?;
                state.replace_session(Some(creds)).await;
            }
            SettingsEffect::None | SettingsEffect::PasswordNotApplied => {}
        }
        Ok(SettingsResult { effect: id })
    }
    .await;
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
        let png =
            tokio::task::spawn_blocking(move || actions::nds_icon_png(&blocking_target, &key))
                .await
                .map_err(|e| CmdError::from(anyhow::anyhow!("icon task: {e}")))??;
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
    let result = tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .blocking_pick_folder()
            .and_then(|p| {
                p.into_path()
                    .inspect_err(|e| log::warn!("[ui] picked folder is not a local path: {e}"))
                    .ok()
            })
            .map(|p: PathBuf| p.display().to_string())
    })
    .await
    .map_err(|e| CmdError::from(anyhow::anyhow!("folder picker: {e}")));
    done("pick_folder", result, |p| format!("picked={}", p.is_some()))
}

#[tauri::command]
pub async fn detect_sources(state: State<'_, AppState>) -> CmdResult<Vec<DetectedSource>> {
    log::info!("[ui] cmd detect_sources");
    let config = state.config.lock().await.clone();
    let result = tokio::task::spawn_blocking(move || waystone_desktop::detect_installed(&config))
        .await
        .map_err(|e| CmdError::from(anyhow::anyhow!("emulator detection: {e}")));
    done("detect_sources", result, |found| {
        let fresh = found.iter().filter(|d| !d.already_added).count();
        format!("found={}, new={fresh}", found.len())
    })
}

#[tauri::command]
pub async fn pick_emulator_app(app: AppHandle) -> CmdResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    log::info!("[ui] cmd pick_emulator_app");
    let result = tokio::task::spawn_blocking(move || {
        let mut dialog = app.dialog().file();
        if cfg!(windows) {
            dialog = dialog.add_filter("Applications", &["exe"]);
        }
        dialog
            .blocking_pick_file()
            .and_then(|p| {
                p.into_path()
                    .inspect_err(|e| log::warn!("[ui] picked app is not a local path: {e}"))
                    .ok()
            })
            .map(|p: PathBuf| p.display().to_string())
    })
    .await
    .map_err(|e| CmdError::from(anyhow::anyhow!("emulator app picker: {e}")));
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
    let result = tokio::task::spawn_blocking(move || {
        waystone_desktop::detect_from_executable(std::path::Path::new(&path), &config)
            .map_err(CmdError::from)
    })
    .await
    .map_err(|e| CmdError::from(anyhow::anyhow!("emulator detection: {e}")))
    .and_then(|r| r);
    done("detect_from_executable", result, |d| {
        format!(
            "emulator={} origin={} saves={:?}",
            d.emulator, d.origin, d.save_count
        )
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
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(settings_view(&config)).unwrap(),
            json!({
                "serverUrl": "https://srv",
                "username": "kev",
                "conflictPolicy": "prompt",
                "safetyBackup": false,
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
            effect_id(&SettingsEffect::RebuildCreds(zeroize::Zeroizing::new(
                "x".into()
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
                "preset": "retroarch", "saveDir": "/saves"
            })
        );
        let plain = SyncTarget::plain("JKSV", Path::new("/j"), "jksv", "switch");
        let v = serde_json::to_value(target_view(0, &plain)).unwrap();
        assert_eq!(v["preset"], serde_json::Value::Null);
        assert_eq!(v["saveDir"], serde_json::Value::Null);
    }

    #[test]
    fn target_input_builds_a_target_and_keeps_titles_on_edit() {
        let input: TargetInput = serde_json::from_value(json!({
            "name": "Lichii", "path": "/l", "adapter": "lichii", "system": "switch",
            "preset": null, "saveDir": ""
        }))
        .unwrap();
        let fresh = target_from_input(input.clone(), None);
        assert_eq!(
            fresh,
            SyncTarget::plain("Lichii", Path::new("/l"), "lichii", "switch")
        );
        let mut old = fresh.clone();
        old.titles.insert("0100".into(), "Game".into());
        let edited = target_from_input(input, Some(&old));
        assert_eq!(edited.titles.get("0100").map(String::as_str), Some("Game"));

        let with_dir: TargetInput = serde_json::from_value(json!({
            "name": "R", "path": "/r", "adapter": "rom_keyed", "system": "",
            "preset": "retroarch", "saveDir": "/s"
        }))
        .unwrap();
        let t = target_from_input(with_dir, None);
        assert_eq!(t.save_dir.as_deref(), Some(Path::new("/s")));
        assert_eq!(t.preset.as_deref(), Some("retroarch"));
    }

    #[test]
    fn rom_keyed_adapters_ignore_the_submitted_system_and_validate() {
        for adapter in ["rom_keyed", "twilight"] {
            let input: TargetInput = serde_json::from_value(json!({
                "name": "Roms", "path": "/roms", "adapter": adapter, "system": "gba",
                "preset": null, "saveDir": null
            }))
            .unwrap();
            let t = target_from_input(input, None);
            assert_eq!(t.system, "", "{adapter}");
            validate_sync_target(&t).unwrap();
        }
        let lichii: TargetInput = serde_json::from_value(json!({
            "name": "L", "path": "/l", "adapter": "lichii", "system": "",
            "preset": null, "saveDir": null
        }))
        .unwrap();
        let t = target_from_input(lichii, None);
        assert_eq!(t.system, "switch");
        validate_sync_target(&t).unwrap();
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

    fn input(name: &str, path: &str) -> TargetInput {
        serde_json::from_value(json!({
            "name": name, "path": path, "adapter": "jksv", "system": "switch",
            "preset": null, "saveDir": null
        }))
        .unwrap()
    }

    #[test]
    fn adding_a_source_at_a_configured_folder_keeps_what_the_form_sent() {
        let config = WaystoneConfig {
            targets: vec![SyncTarget::plain("Old", Path::new("/j"), "jksv", "switch")],
            ..Default::default()
        };
        let next = with_upserted_target(&config, None, input("New", "/j")).unwrap();
        let names: Vec<&str> = next.targets.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Old", "New"]);
    }

    #[test]
    fn editing_replaces_the_target_in_place_and_rejects_unknown_ids() {
        let config = WaystoneConfig {
            targets: vec![
                SyncTarget::plain("A", Path::new("/a"), "jksv", "switch"),
                SyncTarget::plain("B", Path::new("/b"), "jksv", "switch"),
            ],
            ..Default::default()
        };
        let next = with_upserted_target(&config, Some(1), input("B2", "/b2")).unwrap();
        assert_eq!(next.targets[1].name, "B2");
        assert_eq!(next.targets[1].path, Path::new("/b2"));
        assert_eq!(
            with_upserted_target(&config, Some(2), input("C", "/c"))
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
        assert_eq!(
            with_upserted_target(&config, None, input(" ", "/c"))
                .unwrap_err()
                .code,
            ErrorCode::Invalid
        );
    }

    #[test]
    fn removing_a_target_shifts_the_later_ones() {
        let config = WaystoneConfig {
            targets: vec![
                SyncTarget::plain("A", Path::new("/a"), "jksv", "switch"),
                SyncTarget::plain("B", Path::new("/b"), "jksv", "switch"),
            ],
            ..Default::default()
        };
        let next = without_target(&config, 0).unwrap();
        assert_eq!(next.targets.len(), 1);
        assert_eq!(next.targets[0].name, "B");
        assert_eq!(
            without_target(&config, 2).unwrap_err().code,
            ErrorCode::NotFound
        );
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
    fn setup_keeps_the_server_when_it_worked_or_found_a_vault_to_unlock() {
        assert!(keeps_server(&Ok::<(), anyhow::Error>(())));
        assert!(keeps_server::<()>(&Err(vault_ops::VaultExists.into())));
        assert!(!keeps_server::<()>(&Err(anyhow::anyhow!(
            "401 Unauthorized"
        ))));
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

    #[test]
    fn missing_target_id_is_not_found() {
        let config = WaystoneConfig::default();
        assert_eq!(target_at(&config, 0).unwrap_err().code, ErrorCode::NotFound);
    }
}
