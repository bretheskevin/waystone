#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod auto_sync;
mod background;
mod commands;
mod error;
mod progress;
mod state;

use std::ffi::{OsStr, OsString};
use std::sync::Arc;
use waystone_desktop::config::{CONFIG_FILE_NAME, WaystoneConfig};
use waystone_desktop::keychain::OsKeychain;
use waystone_desktop::{APP_TARGET, APP_VERSION, logging};

/// The login item starts the app with this flag: the window stays hidden, auto sync runs.
pub const BACKGROUND_FLAG: &str = "--background";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Launch {
    Gui { hidden: bool },
    Cli,
}

/// The window without arguments or with the login item's flag alone; anything else is the CLI.
fn launch_of<S: AsRef<OsStr>>(args: &[S]) -> Launch {
    match args {
        [] | [_] => Launch::Gui { hidden: false },
        [_, flag] if flag.as_ref() == BACKGROUND_FLAG => Launch::Gui { hidden: true },
        _ => Launch::Cli,
    }
}

fn main() {
    let args: Vec<OsString> = std::env::args_os().collect();
    // Before the CLI dispatch: the login item's `--background` starts the GUI, not the CLI.
    match launch_of(&args) {
        Launch::Cli => std::process::exit(run_cli(args)),
        Launch::Gui { hidden } => run_gui(hidden),
    }
}

/// With arguments the binary is the CLI (`waystone_desktop::cli`), which sets up its own logging.
fn run_cli(args: Vec<OsString>) -> i32 {
    #[cfg(windows)]
    attach_parent_console();
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("Error: could not start the async runtime: {e}");
            return 1;
        }
    };
    rt.block_on(waystone_desktop::cli::run_from(args))
}

/// The release build is a GUI-subsystem binary on Windows: borrow the terminal it was started
/// from so CLI output shows up. Only when stdout has no handle yet: output redirected to a pipe
/// or a file (`waystone.exe --version | ...`) already has one and must keep going there.
#[cfg(windows)]
fn attach_parent_console() {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
    };
    // SAFETY: plain Win32 calls with constant arguments; a failed attach only means no console.
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        if out.is_null() || out == INVALID_HANDLE_VALUE {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn load_config(config_path: &std::path::Path) -> WaystoneConfig {
    match WaystoneConfig::load() {
        Ok(config) => {
            log::info!(
                "[app] config loaded ({} target(s), configured={})",
                config.targets.len(),
                !config.server_url.is_empty()
            );
            if !config_path.exists() {
                match config.save_to(config_path) {
                    Ok(()) => log::info!("[app] new config written (device id fixed)"),
                    Err(e) => log::warn!("[app] writing the new config failed: {e:#}"),
                }
            }
            config
        }
        Err(e) => {
            log::error!("[app] config unreadable ({e:#}); starting from defaults");
            set_aside(config_path);
            WaystoneConfig::default()
        }
    }
}

/// Moves an unreadable config out of the way before the GUI starts from defaults: the first save
/// (setup) would otherwise overwrite it, losing its sources and this PC's device id.
fn set_aside(config_path: &std::path::Path) -> Option<std::path::PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let aside = config_path.with_extension(format!("json.unreadable-{stamp}"));
    match std::fs::rename(config_path, &aside) {
        Ok(()) => {
            log::warn!("[app] unreadable config kept as {}", aside.display());
            Some(aside)
        }
        Err(e) => {
            log::error!(
                "[app] setting the unreadable config {} aside failed: {e}",
                config_path.display()
            );
            None
        }
    }
}

/// Tray, login item, auto sync, then the window (hidden on a login start). None is fatal.
fn setup_background(app: &tauri::App, hidden: bool, start_at_login: bool) {
    match background::install_tray(app) {
        Ok(()) => log::info!("[ui] tray icon installed"),
        Err(e) => log::warn!("[ui] tray icon failed: {e}"),
    }
    let handle = app.handle().clone();
    background::apply_login_item(&handle, start_at_login);
    auto_sync::start(handle.clone());
    if hidden {
        log::info!("[ui] started hidden: window stays in the tray");
    } else {
        background::show_main(&handle, "start");
    }
}

/// Closing the main window hides it to the tray while auto sync runs; otherwise the app quits.
fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    use tauri::Manager;
    let tauri::WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if window.label() != background::MAIN_WINDOW {
        return;
    }
    if window.state::<state::AppState>().auto_sync_on() {
        api.prevent_close();
        match window.hide() {
            Ok(()) => log::info!("[ui] window close -> hidden to tray"),
            Err(e) => log::warn!("[ui] window close: hiding failed: {e}"),
        }
    } else {
        log::info!("[ui] window close -> quitting (auto sync off)");
    }
}

fn run_gui(hidden: bool) {
    let config_dir = match WaystoneConfig::config_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Error: {e:#}");
            std::process::exit(1);
        }
    };
    match logging::init(&config_dir, false) {
        Ok(p) => log::info!(
            "[app] waystone v{APP_VERSION} ({APP_TARGET}) gui start; log={}",
            p.display()
        ),
        Err(e) => eprintln!("warning: file logging disabled: {e:#}"),
    }
    log::info!("[app] gui start (hidden={hidden})");
    let config_path = config_dir.join(CONFIG_FILE_NAME);
    let config = load_config(&config_path);
    let start_at_login = config.start_at_login;
    let state = state::AppState::new(config, config_path, Arc::new(OsKeychain));

    let result = tauri::Builder::default()
        // First: a second launch hands its arguments to this instance and exits.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if launch_of(&argv) == (Launch::Gui { hidden: true }) {
                log::info!("[app] second instance started in the background: window left as is");
            } else {
                log::info!("[app] second instance started: showing the window");
                background::show_main(app, "second instance");
            }
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![BACKGROUND_FLAG]),
        ))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(state)
        .setup(move |app| {
            setup_background(app, hidden, start_at_login);
            Ok(())
        })
        .on_window_event(on_window_event)
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::session_restore,
            commands::sign_in_info,
            commands::sign_in,
            commands::check_server_url,
            commands::setup,
            commands::list_users,
            commands::choose_user,
            commands::lichii_profiles,
            commands::list_targets,
            commands::upsert_target,
            commands::remove_target,
            commands::source_catalog,
            commands::scan_target,
            commands::scan_all,
            commands::start_sync,
            commands::cancel_sync,
            commands::scan_conflicts,
            commands::resolve_conflict,
            commands::load_history,
            commands::restore_history,
            commands::load_snapshots,
            commands::restore_snapshot,
            commands::get_settings,
            commands::save_settings,
            commands::logout,
            commands::game_art,
            commands::open_path,
            commands::pick_folder,
            commands::pick_emulator_app,
            commands::detect_sources,
            commands::detect_from_executable,
            commands::detect_folder_layout,
            commands::log_ui,
        ])
        .run(tauri::generate_context!());
    match result {
        Ok(()) => log::info!("[app] gui exit"),
        Err(e) => {
            log::error!("[app] gui failed: {e}");
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BACKGROUND_FLAG, Launch, launch_of};
    use std::ffi::OsString;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn no_argument_starts_the_window() {
        assert_eq!(
            launch_of(&args(&["waystone"])),
            Launch::Gui { hidden: false }
        );
        assert_eq!(launch_of::<OsString>(&[]), Launch::Gui { hidden: false });
        assert_eq!(
            launch_of(&["waystone".to_string()]),
            Launch::Gui { hidden: false },
            "a second instance's arguments come as strings"
        );
    }

    #[test]
    fn the_background_flag_alone_starts_hidden() {
        assert_eq!(
            launch_of(&args(&["waystone", BACKGROUND_FLAG])),
            Launch::Gui { hidden: true }
        );
    }

    #[test]
    fn any_other_argument_is_the_cli() {
        assert_eq!(launch_of(&args(&["waystone", "sync"])), Launch::Cli);
        assert_eq!(launch_of(&args(&["waystone", "--version"])), Launch::Cli);
        assert_eq!(
            launch_of(&args(&["waystone", BACKGROUND_FLAG, "sync"])),
            Launch::Cli
        );
        assert_eq!(
            launch_of(&args(&["waystone", "sync", BACKGROUND_FLAG])),
            Launch::Cli
        );
    }

    #[test]
    fn an_unreadable_config_is_set_aside_with_its_content() {
        let dir = std::env::temp_dir().join(format!("waystone-aside-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.json");
        std::fs::write(&config, "{ not json").unwrap();
        let aside = super::set_aside(&config).unwrap();
        let kept = std::fs::read_to_string(&aside).unwrap();
        let gone = !config.exists();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(gone, "config.json must be free for the defaults");
        assert_eq!(kept, "{ not json");
        assert!(
            super::set_aside(&config).is_none(),
            "nothing left to set aside"
        );
    }

    #[test]
    fn tauri_conf_version_matches_repo_version() {
        let dir = env!("CARGO_MANIFEST_DIR");
        let conf: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(format!("{dir}/tauri.conf.json")).unwrap(),
        )
        .unwrap();
        let version = std::fs::read_to_string(format!("{dir}/../VERSION")).unwrap();
        assert_eq!(conf["version"].as_str(), Some(version.trim()));
        assert_eq!(waystone_desktop::APP_VERSION, version.trim());
    }
}
