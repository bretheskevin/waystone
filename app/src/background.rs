//! Background mode: the tray icon, the login item, and system notifications while hidden.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_notification::NotificationExt as _;
use waystone_sync::engine::SyncSummary;

pub const MAIN_WINDOW: &str = "main";
const MENU_OPEN: &str = "open";
const MENU_QUIT: &str = "quit";

/// Shows, unminimizes and focuses the main window; `why` is logged.
pub fn show_main(app: &AppHandle, why: &str) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        log::warn!("[ui] show window ({why}): no main window");
        return;
    };
    let shown = window
        .show()
        .and_then(|()| window.unminimize())
        .and_then(|()| window.set_focus());
    match shown {
        Ok(()) => log::info!("[ui] window shown ({why})"),
        Err(e) => log::warn!("[ui] showing the window ({why}) failed: {e}"),
    }
}

/// The tray icon that keeps the app reachable while its window is hidden.
pub fn install_tray(app: &App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, MENU_OPEN, "Open Waystone", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut tray = TrayIconBuilder::with_id("waystone")
        .tooltip("Waystone")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_OPEN => {
                log::info!("[ui] tray: open");
                show_main(app, "tray menu");
            }
            MENU_QUIT => {
                log::info!("[ui] tray: quit");
                app.exit(0);
            }
            other => log::warn!("[ui] tray: unknown menu item {other}"),
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                log::info!("[ui] tray: icon clicked");
                show_main(tray.app_handle(), "tray click");
            }
        });
    match app.default_window_icon() {
        Some(icon) => tray = tray.icon(icon.clone()),
        None => log::warn!("[ui] tray: no default window icon"),
    }
    tray.build(app)?;
    Ok(())
}

/// Makes the OS login item match the setting (the user may have removed it by hand). A failure
/// only logs: the app works without it.
pub fn apply_login_item(app: &AppHandle, on: bool) {
    let autolaunch = app.autolaunch();
    let enabled = match autolaunch.is_enabled() {
        Ok(enabled) => enabled,
        Err(e) => {
            log::warn!("[app] login item: reading its state failed: {e}");
            return;
        }
    };
    if enabled == on {
        log::info!("[app] login item already {}", if on { "on" } else { "off" });
        return;
    }
    let result = if on {
        autolaunch.enable()
    } else {
        autolaunch.disable()
    };
    match result {
        Ok(()) => log::info!(
            "[app] login item {}",
            if on { "enabled" } else { "disabled" }
        ),
        Err(e) => log::warn!(
            "[app] login item: {} failed: {e}",
            if on { "enabling" } else { "disabling" }
        ),
    }
}

/// No main window, or one the user cannot see.
pub fn window_hidden(app: &AppHandle) -> bool {
    match app.get_webview_window(MAIN_WINDOW) {
        None => true,
        Some(window) => {
            !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false)
        }
    }
}

/// A system notification, only while the window is hidden (the window shows its own toasts).
pub fn notify_if_hidden(app: &AppHandle, title: &str, body: &str) {
    if !window_hidden(app) {
        log::info!("[ui] notification skipped (window visible): {title}");
        return;
    }
    match app.notification().builder().title(title).body(body).show() {
        Ok(()) => log::info!("[ui] notification shown: {title}"),
        Err(e) => log::warn!("[ui] notification {title:?} failed: {e}"),
    }
}

/// Closing the window hides it to the tray while auto sync runs; otherwise the app quits.
pub fn close_hides(auto_sync: bool) -> bool {
    auto_sync
}

/// The notification (title, body) an automatic run deserves: errors first, then skipped
/// conflicts; None for a clean run.
pub fn notice_of(summary: &SyncSummary) -> Option<(String, String)> {
    let headline = summary.headline();
    if summary.errors > 0 {
        let body = match summary.error_messages.first() {
            Some(first) => format!("{headline} {first}"),
            None => headline,
        };
        return Some(("Waystone couldn't sync some saves".to_string(), body));
    }
    if summary.conflicts > 0 {
        let title = if summary.conflicts == 1 {
            "Waystone skipped a save".to_string()
        } else {
            format!("Waystone skipped {} saves", summary.conflicts)
        };
        return Some((
            title,
            format!("{headline} Open Waystone to choose which one to keep."),
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_hides_to_the_tray_only_while_auto_sync_is_on() {
        assert!(close_hides(true));
        assert!(!close_hides(false));
    }

    #[test]
    fn no_notice_for_a_clean_run() {
        let summary = SyncSummary {
            pushed: 2,
            in_sync: 3,
            ..Default::default()
        };
        assert_eq!(notice_of(&summary), None);
        assert_eq!(notice_of(&SyncSummary::default()), None);
    }

    #[test]
    fn errors_are_noticed_with_the_first_message() {
        let summary = SyncSummary {
            pushed: 1,
            conflicts: 1,
            errors: 2,
            error_messages: vec!["Zelda: disk full".into(), "Mario: denied".into()],
            ..Default::default()
        };
        assert_eq!(
            notice_of(&summary),
            Some((
                "Waystone couldn't sync some saves".to_string(),
                format!("{} Zelda: disk full", summary.headline())
            ))
        );
        let bare = SyncSummary {
            errors: 1,
            ..Default::default()
        };
        assert_eq!(
            notice_of(&bare).unwrap().1,
            bare.headline(),
            "no message: the headline alone"
        );
    }

    #[test]
    fn conflicts_are_noticed_as_skipped_saves() {
        let one = SyncSummary {
            conflicts: 1,
            ..Default::default()
        };
        assert_eq!(
            notice_of(&one),
            Some((
                "Waystone skipped a save".to_string(),
                format!(
                    "{} Open Waystone to choose which one to keep.",
                    one.headline()
                )
            ))
        );
        let three = SyncSummary {
            conflicts: 3,
            ..Default::default()
        };
        assert_eq!(notice_of(&three).unwrap().0, "Waystone skipped 3 saves");
    }
}
