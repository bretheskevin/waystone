//! The `waystone` command line (every subcommand but the GUI, which the app binary starts).

use crate::config::SyncTarget;
use crate::{
    APP_TARGET, APP_VERSION, cli_session, config, helpers, keychain, logging, save_io, sources,
    sync_lock, sync_run, watch,
};
use anyhow::Result;
use clap::{Parser, Subcommand};
use std::ffi::OsString;
use std::path::PathBuf;
use waystone_core::model::NormalizedSave;
use waystone_sync::engine::{
    self, PlanAction, PlanEntry, SyncPhase, SyncProgressSink, SyncSummary,
};

/// A command already reported its failure to the user; exit with this code.
#[derive(Debug)]
struct Exit(i32);

impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "exit code {}", self.0)
    }
}

impl std::error::Error for Exit {}

#[derive(Parser)]
#[command(name = "waystone", version = APP_VERSION, about = "Game-save sync tool")]
struct Cli {
    /// Never touch the OS keychain (secrets come from the environment only)
    #[arg(
        long,
        global = true,
        env = "WAYSTONE_NO_KEYCHAIN",
        value_parser = clap::builder::FalseyValueParser::new()
    )]
    no_keychain: bool,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Connect to a WebDAV server (checks the login and remembers it) and pick your user
    Init {
        /// WebDAV server URL
        #[arg(long)]
        server: String,
        /// WebDAV username (stored in config; password from WAYSTONE_WEBDAV_PASSWORD[_FILE] or prompt)
        #[arg(long)]
        username: Option<String>,
        /// Your user on the server: created when new, joined when it exists (required unless one is configured for this server)
        #[arg(long)]
        user: Option<String>,
    },
    /// List the server's users (the current one marked with *)
    Users,
    /// Switch to another user of the server: created when new, joined when it exists
    User {
        /// The user's name
        name: String,
    },
    /// Push local saves to the server
    Push {
        /// Path to the save source directory (e.g., JKSV folder)
        #[arg(long)]
        source: PathBuf,
        /// Adapter to use: jksv | mgba | lichii (path = Lichii data dir, system switch)
        #[arg(long)]
        adapter: String,
        /// System: switch | 3ds | gba | gbc | gb
        #[arg(long)]
        system: String,
        /// WebDAV username override (the WebDAV login, not the Waystone user)
        #[arg(long)]
        username: Option<String>,
    },
    /// Pull saves from the server
    Pull {
        /// Path to write restored saves
        #[arg(long)]
        dest: PathBuf,
        /// Adapter: jksv | mgba | lichii (path = Lichii data dir, system switch)
        #[arg(long)]
        adapter: String,
        /// System: switch | 3ds | gba | gbc | gb
        #[arg(long)]
        system: String,
        /// WebDAV username override (the WebDAV login, not the Waystone user)
        #[arg(long)]
        username: Option<String>,
    },
    /// Sync every configured target: push local changes, pull newer remote saves
    Sync {
        /// Print the plan without changing anything
        #[arg(long)]
        dry_run: bool,
        /// Only this target (by name)
        #[arg(long)]
        target: Option<String>,
    },
    /// Forget the keychain session (the next command asks for the WebDAV password again)
    Logout,
    /// Show sync status
    Status {
        /// Path to the save source directory
        #[arg(long)]
        source: PathBuf,
        /// Adapter: jksv | mgba | lichii (path = Lichii data dir, system switch)
        #[arg(long)]
        adapter: String,
        /// System: switch | 3ds | gba | gbc | gb
        #[arg(long)]
        system: String,
        /// WebDAV username override (the WebDAV login, not the Waystone user)
        #[arg(long)]
        username: Option<String>,
    },
    /// Browse and restore save history from the server
    History {
        #[command(subcommand)]
        action: HistoryCommands,
    },
    /// Browse and restore local safety-backup snapshots (offline)
    Snapshots {
        #[command(subcommand)]
        action: SnapshotCommands,
    },
    /// Sync automatically until stopped: a full sync at start, then push changed saves (never pulls)
    Watch,
    /// Add, list or remove the save folders Waystone syncs
    Source {
        #[command(subcommand)]
        action: SourceCommands,
    },
}

#[derive(Subcommand)]
enum SourceCommands {
    /// Add a save folder; its adapter and system are detected unless given
    Add {
        /// The folder holding the saves (e.g. the Lichii data folder)
        #[arg(long)]
        path: PathBuf,
        /// Adapter override: jksv | mgba | rom_keyed | checkpoint | lichii
        #[arg(long)]
        adapter: Option<String>,
        /// System override: switch | 3ds | nds | gba | gbc | gb | ...
        #[arg(long)]
        system: Option<String>,
        /// Name shown in lists (default: the adapter's name)
        #[arg(long)]
        name: Option<String>,
        /// ROM-keyed emulator preset
        #[arg(long)]
        preset: Option<String>,
        /// Separate save folder (ROM-keyed presets that keep saves apart from ROMs)
        #[arg(long)]
        save_dir: Option<PathBuf>,
        /// Lichii only: the profile to sync, by name or id (default: the first one)
        #[arg(long)]
        lichii_profile: Option<String>,
    },
    /// List the configured sources
    List,
    /// Remove a source by name or number (see `waystone source list`)
    Remove {
        /// The source's name or number
        source: String,
    },
}

#[derive(Subcommand)]
enum HistoryCommands {
    /// List history entries for saves under a source path
    List {
        /// Path to the save source directory
        #[arg(long)]
        source: PathBuf,
        /// Adapter: jksv | mgba | rom_keyed (alias: twilight; path = ROM root, system ignored) | checkpoint | lichii
        #[arg(long)]
        adapter: String,
        /// System: switch | 3ds | nds | gba | gbc | gb
        #[arg(long)]
        system: String,
        /// WebDAV username override (the WebDAV login, not the Waystone user)
        #[arg(long)]
        username: Option<String>,
    },
    /// Restore a specific history version to the local save directory
    Restore {
        /// Path to write restored saves
        #[arg(long)]
        dest: PathBuf,
        /// Adapter: jksv | mgba | rom_keyed (alias: twilight; path = ROM root, system ignored) | checkpoint | lichii
        #[arg(long)]
        adapter: String,
        /// System: switch | 3ds | nds | gba | gbc | gb
        #[arg(long)]
        system: String,
        /// WebDAV username override (the WebDAV login, not the Waystone user)
        #[arg(long)]
        username: Option<String>,
        /// Restrict to a specific game key (required when multiple saves exist)
        #[arg(long)]
        game: Option<String>,
        /// Version selector: timestamp, timestamp prefix, or hash prefix
        selector: String,
    },
}

#[derive(Subcommand)]
enum SnapshotCommands {
    /// List local safety-backup snapshots
    List {
        /// Path to the save source directory
        #[arg(long)]
        source: PathBuf,
        /// Adapter: jksv | mgba | rom_keyed (alias: twilight; path = ROM root, system ignored) | checkpoint | lichii
        #[arg(long)]
        adapter: String,
        /// System: switch | 3ds | nds | gba | gbc | gb
        #[arg(long)]
        system: String,
    },
    /// Restore a local snapshot to the save directory
    Restore {
        /// Path to write restored saves
        #[arg(long)]
        dest: PathBuf,
        /// Adapter: jksv | mgba | rom_keyed (alias: twilight; path = ROM root, system ignored) | checkpoint | lichii
        #[arg(long)]
        adapter: String,
        /// System: switch | 3ds | nds | gba | gbc | gb
        #[arg(long)]
        system: String,
        /// Restrict to a specific game key (required when multiple saves exist)
        #[arg(long)]
        game: Option<String>,
        /// Timestamp selector (exact or prefix)
        selector: String,
    },
}

fn resolve_history_selector<'a>(
    entries: &'a [waystone_sync::HistoryEntry],
    selector: &str,
) -> Result<&'a waystone_sync::HistoryEntry> {
    let matches: Vec<&waystone_sync::HistoryEntry> = entries
        .iter()
        .filter(|e| {
            e.timestamp == selector
                || e.timestamp.starts_with(selector)
                || e.hash.starts_with(selector)
        })
        .collect();

    match matches.len() {
        0 => anyhow::bail!("no history entry matches selector '{}'", selector),
        1 => Ok(matches[0]),
        n => anyhow::bail!(
            "ambiguous selector '{}': matches {} entries; be more specific",
            selector,
            n
        ),
    }
}

fn resolve_snapshot_selector<'a>(
    entries: &'a [helpers::SnapshotEntry],
    selector: &str,
) -> Result<&'a helpers::SnapshotEntry> {
    let matches: Vec<&helpers::SnapshotEntry> = entries
        .iter()
        .filter(|e| e.timestamp == selector || e.timestamp.starts_with(selector))
        .collect();
    match matches.len() {
        0 => anyhow::bail!("no snapshot matches selector '{}'", selector),
        1 => Ok(matches[0]),
        n => anyhow::bail!(
            "ambiguous selector '{}': matches {} snapshots; be more specific",
            selector,
            n
        ),
    }
}

/// Pick the single save from `saves`, or the one whose game key matches `game`.
/// Errors when `game` is required but absent, or when the key is not found.
fn resolve_save_by_game<'a>(
    saves: &'a [waystone_core::model::NormalizedSave],
    game: Option<&str>,
) -> Result<&'a waystone_core::model::NormalizedSave> {
    if saves.is_empty() {
        anyhow::bail!("no saves found; nothing to resolve");
    } else if saves.len() == 1 {
        Ok(&saves[0])
    } else if let Some(game_key) = game {
        saves
            .iter()
            .find(|s| s.id.game.key == game_key)
            .ok_or_else(|| {
                let keys: Vec<&str> = saves.iter().map(|s| s.id.game.key.as_str()).collect();
                anyhow::anyhow!(
                    "game key '{}' not found; available: {}",
                    game_key,
                    keys.join(", ")
                )
            })
    } else {
        let keys: Vec<&str> = saves.iter().map(|s| s.id.game.key.as_str()).collect();
        anyhow::bail!(
            "multiple saves found; use --game to select one: {}",
            keys.join(", ")
        )
    }
}

pub fn format_plan_line(e: &PlanEntry, target_name: &str) -> String {
    let action = match e.action {
        PlanAction::Push => "push",
        PlanAction::Pull => "pull",
        PlanAction::InSync => "in-sync",
        PlanAction::Conflict => "conflict",
        PlanAction::Error => "error",
    };
    let suffix = e
        .error
        .as_deref()
        .map_or(String::new(), |err| format!(" \u{2014} {err}"));
    format!(
        "{action:<8} {target_name} \u{b7} {} / {}{suffix}",
        e.save.id.game.display_name, e.save.id.slot
    )
}

/// The line a sync starts with (`SyncProgressSink::started`).
pub fn started_line(total: usize) -> String {
    format!("{total} item(s) to process")
}

pub fn progress_line(index: usize, total: usize, name: &str, phase: SyncPhase) -> String {
    format!(
        "[{}/{total}] {} {name}",
        index + 1,
        sync_run::phase_label(phase)
    )
}

struct CliProgress;

impl SyncProgressSink for CliProgress {
    fn started(&self, total: usize) {
        println!("{}", started_line(total));
    }

    fn item(&self, index: usize, total: usize, save: &NormalizedSave, phase: SyncPhase) {
        println!(
            "{}",
            progress_line(index, total, &save.id.game.display_name, phase)
        );
    }

    fn is_cancelled(&self) -> bool {
        false
    }
}

fn print_summary(summary: &SyncSummary) {
    println!("{}", summary.headline());
    for m in &summary.error_messages {
        println!("  {m}");
    }
}

/// A CLI path argument as a target, inheriting the preset/save dir of a matching configured target.
fn cli_target(
    cfg: &config::WaystoneConfig,
    path: &std::path::Path,
    adapter: &str,
    system: &str,
) -> SyncTarget {
    cfg.resolve_target(SyncTarget::plain("cli", path, adapter, system))
}

/// Where a command's sign-in reads and remembers its secrets (`--no-keychain` decides).
#[derive(Clone, Copy)]
struct Login<'a> {
    store: &'a dyn keychain::SecretStore,
    prompt: &'a dyn Fn(&str) -> Result<String>,
}

/// Push/pull one ad-hoc CLI path.
async fn run_adhoc(
    path: PathBuf,
    adapter: String,
    system: String,
    username: Option<String>,
    mode: sync_run::RunMode,
    login: Login<'_>,
) -> Result<()> {
    let cfg = config::WaystoneConfig::load()?;
    let target = cli_target(&cfg, &path, &adapter, &system);
    run_planned(
        cfg,
        vec![target],
        sync_run::Selection::All,
        mode,
        username,
        false,
        login,
    )
    .await
}

async fn run_sync(dry_run: bool, target_name: Option<String>, login: Login<'_>) -> Result<()> {
    let mut cfg = config::WaystoneConfig::load()?;
    if cfg.targets.is_empty() {
        anyhow::bail!(
            "no sources configured -- add one with {} or in the Waystone app",
            sources::ADD_SOURCE_HINT
        );
    }
    let sel = match target_name {
        None => sync_run::Selection::All,
        Some(name) => sync_run::Selection::Target(
            cfg.targets
                .iter()
                .position(|t| t.name == name)
                .ok_or_else(|| anyhow::anyhow!("no target named '{name}'"))?,
        ),
    };
    let targets = std::mem::take(&mut cfg.targets);
    run_planned(
        cfg,
        targets,
        sel,
        sync_run::RunMode::Sync,
        None,
        dry_run,
        login,
    )
    .await
}

/// Plan + (unless `dry_run`) execute through the shared engine; exits 1 when any item failed.
/// Remote-only ROM slots are discovered for sync and pull (`sync_run::collect_saves_online`), as in the GUI.
async fn run_planned(
    cfg: config::WaystoneConfig,
    targets: Vec<SyncTarget>,
    sel: sync_run::Selection,
    mode: sync_run::RunMode,
    username: Option<String>,
    dry_run: bool,
    login: Login<'_>,
) -> Result<()> {
    let session = cli_session::open(&cfg, username, login.store, login.prompt).await?;
    let backups_root = helpers::default_backups_root()?;
    // Held until the run ends: the app or `waystone watch` must not write the same saves.
    let _lock = if dry_run {
        None
    } else {
        sync_lock_for_writing()?
    };
    log::info!("[sync] cli run start: {sel:?} {mode:?} dry_run={dry_run}");
    let summary = tokio::task::spawn_blocking(move || -> Result<Option<SyncSummary>> {
        let dav: &dyn waystone_sync::WebDav = session.blocking.as_ref();
        let collected = sync_run::collect_saves_online(&targets, &sel, mode, dav)?;
        let planned = sync_run::plan_run(collected, &cfg.device_id, cfg.conflict_policy, mode, dav);
        for (e, owner) in planned.entries.iter().zip(&planned.owners) {
            println!("{}", format_plan_line(e, &targets[*owner].name));
        }
        for err in &planned.scan_errors {
            println!("error    {err}");
        }
        if dry_run {
            println!("{}", engine::describe(&planned.entries));
            return Ok(None);
        }
        Ok(Some(sync_run::execute_run(
            &planned,
            &targets,
            &cfg.device_id,
            cfg.safety_backup,
            backups_root,
            dav,
            &CliProgress,
        )))
    })
    .await??;
    if let Some(summary) = summary {
        log::info!("[sync] cli run done: {}", summary.headline());
        print_summary(&summary);
        if summary.errors > 0 {
            return Err(Exit(1).into());
        }
    }
    Ok(())
}

/// The shared sync lock for a writing command. Err(AnotherSyncRunning) when another Waystone
/// process holds it; Ok(None) when it cannot be taken at all (warned, the command goes on).
fn sync_lock_for_writing() -> Result<Option<sync_lock::SyncLock>> {
    sync_lock::claim(&config::WaystoneConfig::config_dir()?).ok_or_else(|| {
        log::warn!("[sync] another Waystone process is syncing; command refused");
        sync_lock::AnotherSyncRunning.into()
    })
}

/// `waystone source add|list|remove`: edits the sources in config.json.
fn run_source(action: SourceCommands) -> Result<()> {
    let cfg = config::WaystoneConfig::load()?;
    match action {
        SourceCommands::Add {
            path,
            adapter,
            system,
            name,
            preset,
            save_dir,
            lichii_profile,
        } => {
            let add = sources::AddSource {
                path,
                adapter,
                system,
                name,
                preset,
                save_dir,
                profile: lichii_profile,
            };
            log::info!("[saves] cli source add {}", add.path.display());
            let (next, id) = sources::add_source(&cfg, &add).inspect_err(|e| {
                log::warn!("[saves] source add refused: {e}");
            })?;
            next.save().inspect_err(|e| {
                log::warn!("[saves] saving config after source add failed: {e:#}");
            })?;
            log::info!("[saves] source added: #{id} {}", next.targets[id].name);
            println!(
                "Added source #{id}: {}",
                sources::source_line(id, &next.targets[id])
            );
        }
        SourceCommands::List => {
            log::info!("[saves] cli source list: {} source(s)", cfg.targets.len());
            if cfg.targets.is_empty() {
                println!("No sources. Add one with {}.", sources::ADD_SOURCE_HINT);
            }
            for (id, t) in cfg.targets.iter().enumerate() {
                println!("{}", sources::source_line(id, t));
            }
        }
        SourceCommands::Remove { source } => {
            log::info!("[saves] cli source remove {source:?}");
            let id = sources::find_source(&cfg, &source).inspect_err(|e| {
                log::warn!("[saves] source remove refused: {e}");
            })?;
            let name = cfg.targets[id].name.clone();
            let next = sources::without_target(&cfg, id)?;
            next.save().inspect_err(|e| {
                log::warn!("[saves] saving config after source remove failed: {e:#}");
            })?;
            log::info!("[saves] source removed: #{id} {name}");
            println!("Removed source #{id} \"{name}\"");
        }
    }
    Ok(())
}

/// Parses `args` (program name first), runs the command and returns the process exit code:
/// 0 ok (and `--help`/`--version`), 1 failure, 2 offline or a usage error.
pub async fn run_from(args: Vec<OsString>) -> i32 {
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            return e.exit_code();
        }
    };
    match run(cli).await {
        Ok(()) => 0,
        Err(e) => {
            let code = exit_code_for(&e);
            if let Some(off) = e.downcast_ref::<cli_session::Offline>() {
                log::warn!("[net] offline: {off}");
                eprintln!("{off}");
            } else if e.downcast_ref::<Exit>().is_none() {
                log::warn!("[app] command failed: {e:#}");
                eprintln!("Error: {e:#}");
            }
            code
        }
    }
}

fn exit_code_for(e: &anyhow::Error) -> i32 {
    if e.downcast_ref::<cli_session::Offline>().is_some() {
        2
    } else if let Some(Exit(code)) = e.downcast_ref::<Exit>() {
        *code
    } else {
        1
    }
}

/// The config of a command that talks to the configured server: one must be set, and reachable.
async fn online_config() -> Result<config::WaystoneConfig> {
    let cfg = config::WaystoneConfig::load()?;
    cli_session::ensure_online(cli_session::require_server(&cfg)?).await?;
    Ok(cfg)
}

async fn run(cli: Cli) -> Result<()> {
    // watch logs to stdout too: its output is the service's journal.
    let echo = matches!(cli.command, Commands::Watch);
    match config::WaystoneConfig::config_dir().and_then(|d| logging::init(&d, echo)) {
        Ok(p) => log::info!(
            "[app] waystone v{APP_VERSION} ({APP_TARGET}) cli start; log={}",
            p.display()
        ),
        Err(e) => eprintln!("warning: file logging disabled: {e:#}"),
    }

    let no_keychain = cli.no_keychain;
    let store = keychain::store(no_keychain);
    let prompt = cli_session::prompt_for(no_keychain);
    let login = Login {
        store: store.as_ref(),
        prompt: &prompt,
    };

    match cli.command {
        Commands::Init {
            server,
            username,
            user,
        } => {
            let shown = waystone_core::url::redact_userinfo(&server);
            log::info!("[session] cli init for {shown} (login={username:?}, user={user:?})");
            let cfg = config::WaystoneConfig::load()?;
            let user = cli_session::init_user(&cfg, &server, user)?;
            cli_session::ensure_online(&server).await?;
            let (cfg, chosen) =
                cli_session::init_with(cfg, &server, username, user, login.store, login.prompt)
                    .await?;
            cfg.save()?;
            log::info!("[session] cli init done for {shown} (user {})", chosen.slug);
            println!("Connected to {shown}");
            println!("User: {} ({})", chosen.name, chosen.slug);
            println!("Device ID: {}", cfg.device_id);
            Ok(())
        }

        Commands::Users => {
            let cfg = online_config().await?;
            let users = cli_session::list_users_with(&cfg, login.store, login.prompt).await?;
            for line in cli_session::user_lines(&users, cfg.user.as_ref()) {
                println!("{line}");
            }
            Ok(())
        }

        Commands::User { name } => {
            let mut cfg = online_config().await?;
            let chosen =
                cli_session::choose_user_with(&cfg, &name, login.store, login.prompt).await?;
            cfg.user = Some(chosen.clone());
            cfg.save().inspect_err(|e| {
                log::warn!("[user] saving config after the user switch failed: {e:#}");
            })?;
            log::info!("[user] cli switched to {} ({})", chosen.name, chosen.slug);
            println!("User: {} ({})", chosen.name, chosen.slug);
            Ok(())
        }

        Commands::Push {
            source,
            adapter,
            system,
            username,
        } => {
            run_adhoc(
                source,
                adapter,
                system,
                username,
                sync_run::RunMode::Push,
                login,
            )
            .await
        }

        Commands::Pull {
            dest,
            adapter,
            system,
            username,
        } => {
            run_adhoc(
                dest,
                adapter,
                system,
                username,
                sync_run::RunMode::Pull,
                login,
            )
            .await
        }

        Commands::Sync { dry_run, target } => run_sync(dry_run, target, login).await,

        Commands::Watch => watch::run(no_keychain).await,

        Commands::Source { action } => run_source(action),

        Commands::Logout if no_keychain => {
            log::info!("[session] logout with the keychain disabled: nothing to clear");
            println!("Keychain disabled (--no-keychain / WAYSTONE_NO_KEYCHAIN): nothing to clear.");
            Ok(())
        }
        Commands::Logout => {
            keychain::clear_session(login.store)?;
            println!("Logged out (keychain session cleared).");
            Ok(())
        }

        Commands::Status {
            source,
            adapter,
            system,
            username: _,
        } => {
            let cfg = config::WaystoneConfig::load()?;
            let device_id = cfg.device_id.clone();
            let server_url = cfg.server_url.clone();
            let target = cli_target(&cfg, &source, &adapter, &system);

            tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                let saves = helpers::load_target_saves(&target)?;

                println!("Device: {}", device_id);
                println!("Server: {}", server_url);
                println!("Found {} local save(s):", saves.len());
                for save in &saves {
                    let (entry, _) = waystone_core::packaging::package(save);
                    println!(
                        "  {} / {} [{}] hash={}...",
                        save.id.game.display_name,
                        save.id.slot,
                        match save.id.kind {
                            waystone_core::model::SaveKind::Battery => "battery",
                            waystone_core::model::SaveKind::SaveState => "savestate",
                            waystone_core::model::SaveKind::Native => "native",
                        },
                        helpers::short_hash(&entry.content.hash),
                    );
                }
                Ok(())
            })
            .await??;
            Ok(())
        }

        Commands::History { action } => {
            let cfg = config::WaystoneConfig::load()?;
            match action {
                HistoryCommands::List {
                    source,
                    adapter,
                    system,
                    username,
                } => {
                    let target = cli_target(&cfg, &source, &adapter, &system);
                    let cli_session::CliSession {
                        blocking: blocking_dav,
                    } = cli_session::open(&cfg, username, login.store, login.prompt).await?;

                    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                        let saves = helpers::load_target_saves(&target)?;

                        for save in &saves {
                            println!("{} / {}:", save.id.game.display_name, save.id.slot);
                            let entries = waystone_sync::list_history(save, blocking_dav.as_ref())?;
                            if entries.is_empty() {
                                println!("  (no history yet)");
                            } else {
                                for e in &entries {
                                    println!(
                                        "  {}  {}  {}  mtime={}",
                                        e.timestamp,
                                        e.device_id,
                                        helpers::short_hash(&e.hash),
                                        e.mtime
                                    );
                                }
                            }
                            println!();
                        }
                        Ok(())
                    })
                    .await??;
                    Ok(())
                }
                HistoryCommands::Restore {
                    dest,
                    adapter,
                    system,
                    username,
                    game,
                    selector,
                } => {
                    let target = cli_target(&cfg, &dest, &adapter, &system);
                    let cli_session::CliSession {
                        blocking: blocking_dav,
                    } = cli_session::open(&cfg, username, login.store, login.prompt).await?;
                    let safety_backup = cfg.safety_backup;
                    // Held until the restore ends (see `run_planned`).
                    let _lock = sync_lock_for_writing()?;

                    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                        let saves = helpers::load_target_saves(&target)?;

                        let save = resolve_save_by_game(&saves, game.as_deref())?;

                        let entries = waystone_sync::list_history(save, blocking_dav.as_ref())?;
                        let entry = resolve_history_selector(&entries, &selector)?;

                        println!(
                            "Restoring: {} / {} <- version {} ({})",
                            save.id.game.display_name,
                            save.id.slot,
                            entry.timestamp,
                            helpers::short_hash(&entry.hash)
                        );

                        save_io::restore_one(&target, &save.group_key, safety_backup, |s, io| {
                            engine::restore_hash(0, s, &entry.hash, blocking_dav.as_ref(), io)
                        })?;
                        println!("Restore complete.");
                        Ok(())
                    })
                    .await??;
                    Ok(())
                }
            }
        }
        Commands::Snapshots { action } => {
            let cfg = config::WaystoneConfig::load()?;
            match action {
                SnapshotCommands::List {
                    source,
                    adapter,
                    system,
                } => {
                    let target = cli_target(&cfg, &source, &adapter, &system);
                    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                        let saves = helpers::load_target_saves(&target)?;
                        for save in &saves {
                            println!("{} / {}:", save.id.game.display_name, save.id.slot);
                            let entries = helpers::list_snapshots(&save.group_key)?;
                            if entries.is_empty() {
                                println!("  (no snapshots)");
                            } else {
                                for e in &entries {
                                    println!(
                                        "  {}  {} files  {}",
                                        e.timestamp,
                                        e.file_count,
                                        helpers::human_size(e.total_bytes)
                                    );
                                }
                            }
                            println!();
                        }
                        Ok(())
                    })
                    .await??;
                    Ok(())
                }
                SnapshotCommands::Restore {
                    dest,
                    adapter,
                    system,
                    game,
                    selector,
                } => {
                    let safety_backup = cfg.safety_backup;
                    let target = cli_target(&cfg, &dest, &adapter, &system);
                    // Held until the restore ends (see `run_planned`).
                    let _lock = sync_lock_for_writing()?;
                    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                        let saves = helpers::load_target_saves(&target)?;
                        if saves.is_empty() {
                            anyhow::bail!(
                                "no saves found at destination '{}'; nothing to restore",
                                dest.display()
                            );
                        }
                        let save = resolve_save_by_game(&saves, game.as_deref())?;
                        let entries = helpers::list_snapshots(&save.group_key)?;
                        let entry = resolve_snapshot_selector(&entries, &selector)?;
                        println!(
                            "Restoring: {} / {} <- snapshot {}",
                            save.id.game.display_name, save.id.slot, entry.timestamp
                        );
                        let restore = helpers::restore_target_for(&target, save)?;
                        if let Some(p) = helpers::restore_from_snapshot(
                            &save.group_key,
                            &entry.timestamp,
                            &restore,
                            safety_backup,
                        )? {
                            println!("  safety backup -> {}", p.display());
                        }
                        println!("Restore complete.");
                        Ok(())
                    })
                    .await??;
                    Ok(())
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use waystone_sync::HistoryEntry;

    #[test]
    fn init_takes_a_server_and_a_username_and_no_encryption_flag() {
        let base = ["waystone", "init", "--server", "http://x"];
        let cli = Cli::try_parse_from(base.iter().chain(&["--username", "bob"])).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Init { server, username, user: None } if server == "http://x" && username.as_deref() == Some("bob")
        ));
        let with_user = Cli::try_parse_from(base.iter().chain(&["--user", "Kevin"])).unwrap();
        assert!(matches!(
            with_user.command,
            Commands::Init { user: Some(u), .. } if u == "Kevin"
        ));
        assert!(Cli::try_parse_from(base.iter().chain(&["--encrypt"])).is_err());
    }

    fn parse(args: &[&str]) -> Result<Commands, clap::Error> {
        Cli::try_parse_from(std::iter::once("waystone").chain(args.iter().copied()))
            .map(|c| c.command)
    }

    #[test]
    fn every_remaining_subcommand_parses() {
        let src = ["--adapter", "mgba", "--system", "gba"];
        fn with<'a>(head: &[&'a str], tail: &[&'a str]) -> Vec<&'a str> {
            head.iter().chain(tail).copied().collect()
        }
        assert!(matches!(
            parse(&["init", "--server", "http://x"]),
            Ok(Commands::Init { .. })
        ));
        assert!(matches!(
            parse(&with(&["push", "--source", "/s"], &src)),
            Ok(Commands::Push { .. })
        ));
        assert!(matches!(
            parse(&with(&["pull", "--dest", "/d"], &src)),
            Ok(Commands::Pull { .. })
        ));
        assert!(matches!(
            parse(&["sync", "--dry-run", "--target", "GBA"]),
            Ok(Commands::Sync { dry_run: true, .. })
        ));
        assert!(matches!(parse(&["logout"]), Ok(Commands::Logout)));
        assert!(matches!(parse(&["users"]), Ok(Commands::Users)));
        assert!(matches!(
            parse(&["user", "Eve"]),
            Ok(Commands::User { name }) if name == "Eve"
        ));
        assert!(matches!(
            parse(&with(&["status", "--source", "/s"], &src)),
            Ok(Commands::Status { .. })
        ));
        assert!(matches!(
            parse(&with(&["history", "list", "--source", "/s"], &src)),
            Ok(Commands::History {
                action: HistoryCommands::List { .. }
            })
        ));
        assert!(matches!(
            parse(&with(&["history", "restore", "--dest", "/d", "2026"], &src)),
            Ok(Commands::History {
                action: HistoryCommands::Restore { .. }
            })
        ));
        assert!(matches!(
            parse(&with(&["snapshots", "list", "--source", "/s"], &src)),
            Ok(Commands::Snapshots {
                action: SnapshotCommands::List { .. }
            })
        ));
        assert!(matches!(
            parse(&with(
                &["snapshots", "restore", "--dest", "/d", "2026"],
                &src
            )),
            Ok(Commands::Snapshots {
                action: SnapshotCommands::Restore { .. }
            })
        ));
    }

    /// The whole `Cli`, blind to a WAYSTONE_NO_KEYCHAIN the test process may have.
    fn parse_cli(args: &[&str]) -> Result<Cli, clap::Error> {
        use clap::{CommandFactory, FromArgMatches};
        let cmd = Cli::command().mut_arg("no_keychain", |a| a.env(None));
        let m =
            cmd.try_get_matches_from(std::iter::once("waystone").chain(args.iter().copied()))?;
        Cli::from_arg_matches(&m)
    }

    #[test]
    fn no_keychain_is_a_flag_of_every_command() {
        for args in [
            &["--no-keychain", "sync"][..],
            &["sync", "--no-keychain"],
            &["watch", "--no-keychain"],
            &["init", "--server", "u", "--no-keychain"],
        ] {
            let cli = parse_cli(args).unwrap_or_else(|e| panic!("{args:?}: {e}"));
            assert!(cli.no_keychain, "{args:?}");
        }
        assert!(!parse_cli(&["sync"]).unwrap().no_keychain);
        assert!(matches!(
            parse_cli(&["watch"]).unwrap().command,
            Commands::Watch
        ));
    }

    #[test]
    fn the_no_keychain_variable_is_read_as_a_boolean() {
        use clap::CommandFactory;
        let cli = Cli::command();
        let arg = cli
            .get_arguments()
            .find(|a| a.get_id() == "no_keychain")
            .unwrap();
        assert!(arg.is_global_set());
        assert_eq!(
            arg.get_env(),
            Some(std::ffi::OsStr::new("WAYSTONE_NO_KEYCHAIN"))
        );
        // The env value goes through the arg's value parser: fed here as an option's value.
        let cmd = clap::Command::new("t").arg(arg.clone().action(clap::ArgAction::Set));
        for (value, expected) in [("1", true), ("true", true), ("0", false), ("false", false)] {
            let m = cmd
                .clone()
                .try_get_matches_from(["t", "--no-keychain", value])
                .unwrap_or_else(|e| panic!("{value}: {e}"));
            assert_eq!(m.get_one::<bool>("no_keychain"), Some(&expected), "{value}");
        }
    }

    #[test]
    fn source_subcommands_parse() {
        match parse(&["source", "add", "--path", "/x"]) {
            Ok(Commands::Source {
                action: SourceCommands::Add { path, adapter, .. },
            }) => {
                assert_eq!(path, PathBuf::from("/x"));
                assert_eq!(adapter, None);
            }
            _ => panic!("expected source add"),
        }
        match parse(&["source", "add", "--path", "/l", "--lichii-profile", "Guest"]) {
            Ok(Commands::Source {
                action: SourceCommands::Add { lichii_profile, .. },
            }) => assert_eq!(lichii_profile.as_deref(), Some("Guest")),
            _ => panic!("expected source add with a profile"),
        }
        match parse(&["source", "remove", "Lichii"]) {
            Ok(Commands::Source {
                action: SourceCommands::Remove { source },
            }) => assert_eq!(source, "Lichii"),
            _ => panic!("expected source remove"),
        }
        assert!(matches!(
            parse(&["source", "list"]),
            Ok(Commands::Source {
                action: SourceCommands::List
            })
        ));
    }

    #[test]
    fn another_sync_running_exits_one() {
        assert_eq!(
            exit_code_for(&crate::sync_lock::AnotherSyncRunning.into()),
            1
        );
    }

    #[test]
    fn tui_and_update_subcommands_are_gone() {
        assert!(parse(&["tui"]).is_err());
        assert!(parse(&["update"]).is_err());
        assert!(parse(&["update", "--check"]).is_err());
    }

    fn args(a: &[&str]) -> Vec<std::ffi::OsString> {
        a.iter().map(std::ffi::OsString::from).collect()
    }

    #[tokio::test]
    async fn help_and_version_exit_zero_and_usage_errors_exit_two() {
        assert_eq!(run_from(args(&["waystone", "--version"])).await, 0);
        assert_eq!(run_from(args(&["waystone", "--help"])).await, 0);
        assert_eq!(run_from(args(&["waystone", "sync", "--help"])).await, 0);
        assert_eq!(run_from(args(&["waystone", "bogus"])).await, 2);
        assert_eq!(run_from(args(&["waystone"])).await, 2);
    }

    #[test]
    fn exit_code_is_two_when_offline_and_one_otherwise() {
        let off: anyhow::Error =
            cli_session::Offline(crate::net_status::NoInternetReason::NoNetwork).into();
        assert_eq!(exit_code_for(&off), 2);
        assert_eq!(exit_code_for(&anyhow::anyhow!("boom")), 1);
        assert_eq!(exit_code_for(&Exit(1).into()), 1);
    }

    fn make_entries() -> Vec<HistoryEntry> {
        vec![
            HistoryEntry {
                timestamp: "20260907T143100Z".into(),
                device_id: "dev1".into(),
                hash: "abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890".into(),
                mtime: "2026-09-07T14:31:00Z".into(),
            },
            HistoryEntry {
                timestamp: "20260906T120000Z".into(),
                device_id: "dev2".into(),
                hash: "1111111122222222333333334444444455555555666666667777777788888888".into(),
                mtime: "2026-09-06T12:00:00Z".into(),
            },
        ]
    }

    #[test]
    fn resolve_history_selector_exact_timestamp() {
        let entries = make_entries();
        let result = resolve_history_selector(&entries, "20260907T143100Z").unwrap();
        assert_eq!(result.timestamp, "20260907T143100Z");
    }

    #[test]
    fn resolve_history_selector_timestamp_prefix() {
        let entries = make_entries();
        let result = resolve_history_selector(&entries, "20260907").unwrap();
        assert_eq!(result.timestamp, "20260907T143100Z");
    }

    #[test]
    fn resolve_history_selector_hash_prefix() {
        let entries = make_entries();
        let result = resolve_history_selector(&entries, "abcdef").unwrap();
        assert_eq!(result.device_id, "dev1");
    }

    #[test]
    fn resolve_history_selector_no_match() {
        let entries = make_entries();
        let result = resolve_history_selector(&entries, "zzzzzzz");
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(err.contains("no history entry matches"), "got: {err}");
    }

    #[test]
    fn resolve_history_selector_ambiguous() {
        let entries = make_entries();
        let result = resolve_history_selector(&entries, "2026090");
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(err.contains("ambiguous"), "got: {err}");
    }

    // --- snapshot selector tests ---

    use helpers::SnapshotEntry;

    fn make_snapshot_entries() -> Vec<SnapshotEntry> {
        vec![
            SnapshotEntry {
                timestamp: "20260907T143100.000Z".into(),
                path: PathBuf::from("/backups/k/20260907T143100.000Z"),
                file_count: 3,
                total_bytes: 1024,
            },
            SnapshotEntry {
                timestamp: "20260906T120000.000Z".into(),
                path: PathBuf::from("/backups/k/20260906T120000.000Z"),
                file_count: 2,
                total_bytes: 512,
            },
        ]
    }

    #[test]
    fn resolve_snapshot_selector_exact_timestamp() {
        let entries = make_snapshot_entries();
        let result = resolve_snapshot_selector(&entries, "20260907T143100.000Z").unwrap();
        assert_eq!(result.timestamp, "20260907T143100.000Z");
    }

    #[test]
    fn resolve_snapshot_selector_timestamp_prefix() {
        let entries = make_snapshot_entries();
        let result = resolve_snapshot_selector(&entries, "20260907").unwrap();
        assert_eq!(result.timestamp, "20260907T143100.000Z");
    }

    #[test]
    fn resolve_snapshot_selector_no_match() {
        let entries = make_snapshot_entries();
        let result = resolve_snapshot_selector(&entries, "20250101");
        assert!(result.is_err());
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("no snapshot matches")
        );
    }

    #[test]
    fn resolve_snapshot_selector_ambiguous() {
        let entries = make_snapshot_entries();
        let result = resolve_snapshot_selector(&entries, "2026090");
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("ambiguous"));
    }

    // --- resolve_save_by_game tests ---

    use waystone_core::model::{Confidence, GameRef, NormalizedSave, SaveId, SaveKind, SystemId};

    fn make_save(key: &str) -> NormalizedSave {
        NormalizedSave {
            id: SaveId {
                source: "test".into(),
                system: SystemId::Switch,
                game: GameRef {
                    key: key.to_string(),
                    display_name: key.to_string(),
                    confidence: Confidence::Strong,
                    title_id: None,
                    serial: None,
                    rom_crc: None,
                },
                slot: "main".into(),
                kind: SaveKind::Native,
            },
            group_key: format!("switch/{}/main", key),
            portable: false,
            mtime: "2026-01-01T00:00:00Z".into(),
            files: vec![],
        }
    }

    #[test]
    fn resolve_save_by_game_single_save_no_game_arg() {
        let saves = vec![make_save("zelda")];
        let result = resolve_save_by_game(&saves, None).unwrap();
        assert_eq!(result.id.game.key, "zelda");
    }

    #[test]
    fn resolve_save_by_game_multi_save_matching_key() {
        let saves = vec![make_save("zelda"), make_save("mario")];
        let result = resolve_save_by_game(&saves, Some("mario")).unwrap();
        assert_eq!(result.id.game.key, "mario");
    }

    #[test]
    fn resolve_save_by_game_multi_save_missing_key() {
        let saves = vec![make_save("zelda"), make_save("mario")];
        let err = resolve_save_by_game(&saves, Some("sonic"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("not found"), "got: {err}");
        assert!(err.contains("zelda"), "got: {err}");
    }

    #[test]
    fn resolve_save_by_game_multi_save_no_game_arg() {
        let saves = vec![make_save("zelda"), make_save("mario")];
        let err = resolve_save_by_game(&saves, None).unwrap_err().to_string();
        assert!(err.contains("use --game"), "got: {err}");
    }

    #[test]
    fn resolve_save_by_game_empty_saves() {
        let saves: Vec<NormalizedSave> = vec![];
        let err = resolve_save_by_game(&saves, None).unwrap_err().to_string();
        assert!(err.contains("no saves found"), "got: {err}");
    }

    #[test]
    fn app_version_matches_root_version_file() {
        assert_eq!(crate::APP_VERSION, include_str!("../../VERSION").trim());
    }

    fn plan_entry(action: PlanAction, error: Option<&str>) -> PlanEntry {
        let save =
            waystone_core::adapters::mgba::MgbaAdapter::new(waystone_core::model::SystemId::Gba);
        use waystone_core::adapters::Adapter;
        let save = save
            .normalize(&waystone_core::model::RawTree {
                files: vec![waystone_core::model::RawFile {
                    path: "Zelda.sav".into(),
                    content: b"x".to_vec(),
                }],
            })
            .remove(0);
        let mut e = engine::forced_push(save).unwrap();
        e.action = action;
        e.error = error.map(String::from);
        e
    }

    #[test]
    fn plan_line_format() {
        let e = plan_entry(PlanAction::Push, None);
        assert_eq!(
            format_plan_line(&e, "GBA"),
            "push     GBA \u{b7} Zelda / battery"
        );
        let e = plan_entry(PlanAction::Error, Some("boom"));
        assert_eq!(
            format_plan_line(&e, "GBA"),
            "error    GBA \u{b7} Zelda / battery \u{2014} boom"
        );
    }

    #[test]
    fn started_line_format() {
        assert_eq!(started_line(3), "3 item(s) to process");
    }

    #[test]
    fn progress_line_format() {
        assert_eq!(
            progress_line(0, 3, "Zelda", SyncPhase::Pushing),
            "[1/3] Uploading Zelda"
        );
        assert_eq!(
            progress_line(2, 3, "Zelda", SyncPhase::Pulling),
            "[3/3] Downloading Zelda"
        );
        assert_eq!(
            progress_line(1, 3, "Zelda", SyncPhase::Restoring),
            "[2/3] Restoring Zelda"
        );
    }
}
