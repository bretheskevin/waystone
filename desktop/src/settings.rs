//! Settings apply rules shared by every desktop shell: what a saved settings form changes in the
//! config and what it does to the unlocked session.

use crate::config::{ConfigUser, WaystoneConfig};
use waystone_core::conflict::ConflictPolicy;
use waystone_core::url::redact_userinfo;
use zeroize::{Zeroize, Zeroizing};

/// Setup + Settings server URL rule.
pub fn validate_server_url(url: &str) -> Result<(), &'static str> {
    if url.trim().is_empty() {
        Err("Server URL is required.")
    } else if !url.starts_with("http://") && !url.starts_with("https://") {
        Err("Server URL must start with http:// or https://")
    } else {
        Ok(())
    }
}

/// A submitted settings form; an empty username means none, an empty password means unchanged.
pub struct SettingsChange {
    pub server_url: String,
    pub username: Option<String>,
    pub webdav_password: Option<String>,
    pub conflict_policy: ConflictPolicy,
    pub safety_backup: bool,
    pub auto_sync: bool,
    pub start_at_login: bool,
    /// The save space to switch to; None keeps the configured one.
    pub user: Option<ConfigUser>,
}

impl std::fmt::Debug for SettingsChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsChange")
            .field("server_url", &redact_userinfo(&self.server_url))
            .field("username", &self.username)
            .field(
                "webdav_password",
                &self.webdav_password.as_ref().map(|_| "<redacted>"),
            )
            .field("conflict_policy", &self.conflict_policy)
            .field("safety_backup", &self.safety_backup)
            .field("auto_sync", &self.auto_sync)
            .field("start_at_login", &self.start_at_login)
            .field("user", &self.user)
            .finish()
    }
}

impl Drop for SettingsChange {
    fn drop(&mut self) {
        self.webdav_password.zeroize();
    }
}

/// What the caller must do with the session after `apply_settings`.
#[derive(PartialEq, Eq)]
pub enum SettingsEffect {
    None,
    /// Forget the in-memory creds and the keychain session (`keychain::clear_session`).
    ClearSession,
    /// Rebuild the WebDAV clients on the configured user's base URL: with this new password
    /// (`actions::rebuild_creds`), or None to keep the session's (`actions::rebase_creds`).
    RebuildCreds(Option<Zeroizing<String>>),
    /// A password was typed while locked: tell the user to unlock first.
    PasswordNotApplied,
}

impl std::fmt::Debug for SettingsEffect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::ClearSession => f.write_str("ClearSession"),
            Self::RebuildCreds(Some(_)) => f.write_str("RebuildCreds(<redacted>)"),
            Self::RebuildCreds(None) => f.write_str("RebuildCreds(same password)"),
            Self::PasswordNotApplied => f.write_str("PasswordNotApplied"),
        }
    }
}

/// Applies `change` to `config` (the caller saves it). Precedence: server change > new password
/// while unlocked > username change > user change while unlocked > new password while locked.
pub fn apply_settings(
    config: &mut WaystoneConfig,
    mut change: SettingsChange,
    unlocked: bool,
) -> anyhow::Result<SettingsEffect> {
    if let Err(e) = validate_server_url(&change.server_url) {
        log::warn!("[ui] settings rejected: {e}");
        anyhow::bail!(e);
    }
    let username = change.username.take().filter(|u| !u.is_empty());
    let password = Zeroizing::new(change.webdav_password.take().unwrap_or_default());
    let server_changed = change.server_url != config.server_url;
    let username_changed = username != config.username;
    let user_changed = change
        .user
        .as_ref()
        .is_some_and(|u| Some(u) != config.user.as_ref());
    if let Some(user) = change.user.take() {
        config.user = Some(user);
    }
    config.server_url = std::mem::take(&mut change.server_url);
    config.username = username;
    config.conflict_policy = change.conflict_policy;
    config.safety_backup = change.safety_backup;
    config.auto_sync = change.auto_sync;
    config.start_at_login = change.start_at_login;
    let effect = if server_changed {
        log::info!(
            "[ui] settings: server changed to {}; session invalidated",
            redact_userinfo(&config.server_url)
        );
        SettingsEffect::ClearSession
    } else if !password.is_empty() && unlocked {
        log::info!("[ui] settings: new WebDAV password; rebuilding clients");
        SettingsEffect::RebuildCreds(Some(password))
    } else if username_changed {
        log::info!("[ui] settings: username changed; session invalidated");
        SettingsEffect::ClearSession
    } else if user_changed && unlocked {
        log::info!(
            "[user] settings: user changed to {:?}; rebuilding clients on its space",
            config.user.as_ref().map(|u| &u.slug)
        );
        SettingsEffect::RebuildCreds(None)
    } else if !password.is_empty() {
        log::info!("[ui] settings: WebDAV password not applied while locked");
        SettingsEffect::PasswordNotApplied
    } else {
        SettingsEffect::None
    };
    log::info!(
        "[ui] settings applied (policy={:?}, safety_backup={}, auto_sync={}, start_at_login={}, effect={effect:?})",
        config.conflict_policy,
        config.safety_backup,
        config.auto_sync,
        config.start_at_login
    );
    Ok(effect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigUser;

    fn config() -> WaystoneConfig {
        WaystoneConfig {
            device_id: "dev".into(),
            server_url: "https://srv".into(),
            conflict_policy: ConflictPolicy::NewestWins,
            username: Some("bob".into()),
            user: None,
            targets: vec![],
            safety_backup: true,
            auto_sync: true,
            start_at_login: false,
        }
    }

    fn change(server: &str, user: Option<&str>, password: Option<&str>) -> SettingsChange {
        SettingsChange {
            server_url: server.into(),
            username: user.map(String::from),
            webdav_password: password.map(String::from),
            conflict_policy: ConflictPolicy::NewestWins,
            safety_backup: true,
            auto_sync: true,
            start_at_login: false,
            user: None,
        }
    }

    #[test]
    fn validate_server_url_requires_an_http_scheme() {
        assert_eq!(validate_server_url(""), Err("Server URL is required."));
        assert_eq!(validate_server_url("   "), Err("Server URL is required."));
        assert_eq!(
            validate_server_url("ftp://x"),
            Err("Server URL must start with http:// or https://")
        );
        assert_eq!(validate_server_url("http://x"), Ok(()));
        assert_eq!(validate_server_url("https://x/dav"), Ok(()));
    }

    #[test]
    fn invalid_url_is_rejected_and_leaves_config_untouched() {
        let mut cfg = config();
        let err = apply_settings(&mut cfg, change("srv", Some("eve"), None), true).unwrap_err();
        assert!(err.to_string().contains("http://"), "got: {err}");
        assert_eq!(cfg.server_url, "https://srv");
        assert_eq!(cfg.username.as_deref(), Some("bob"));
    }

    #[test]
    fn settings_server_change_clears_creds() {
        let mut cfg = config();
        let effect = apply_settings(
            &mut cfg,
            change("https://other", Some("bob"), Some("pw")),
            true,
        )
        .unwrap();
        assert_eq!(effect, SettingsEffect::ClearSession);
        assert_eq!(cfg.server_url, "https://other");
    }

    #[test]
    fn settings_password_while_unlocked_rebuilds_creds() {
        let mut cfg = config();
        let effect = apply_settings(
            &mut cfg,
            change("https://srv", Some("eve"), Some("pw")),
            true,
        )
        .unwrap();
        assert_eq!(
            effect,
            SettingsEffect::RebuildCreds(Some(Zeroizing::new("pw".into())))
        );
        assert_eq!(cfg.username.as_deref(), Some("eve"));
    }

    #[test]
    fn settings_username_change_without_password_clears_session() {
        let mut cfg = config();
        let effect =
            apply_settings(&mut cfg, change("https://srv", Some("eve"), None), true).unwrap();
        assert_eq!(effect, SettingsEffect::ClearSession);
        assert_eq!(cfg.username.as_deref(), Some("eve"));
        let mut cfg = config();
        let effect =
            apply_settings(&mut cfg, change("https://srv", Some(""), None), false).unwrap();
        assert_eq!(effect, SettingsEffect::ClearSession);
        assert_eq!(cfg.username, None, "an empty username means none");
    }

    #[test]
    fn settings_user_change_rebuilds_creds_with_the_same_password() {
        let mut cfg = config();
        let mut c = change("https://srv", Some("bob"), None);
        c.user = Some(ConfigUser {
            slug: "eve".into(),
            name: "Eve".into(),
        });
        let effect = apply_settings(&mut cfg, c, true).unwrap();
        assert_eq!(effect, SettingsEffect::RebuildCreds(None));
        assert_eq!(cfg.user.as_ref().map(|u| u.slug.as_str()), Some("eve"));
    }

    #[test]
    fn settings_user_change_while_locked_has_no_session_effect() {
        let mut cfg = config();
        let mut c = change("https://srv", Some("bob"), None);
        c.user = Some(ConfigUser {
            slug: "eve".into(),
            name: "Eve".into(),
        });
        let effect = apply_settings(&mut cfg, c, false).unwrap();
        assert_eq!(effect, SettingsEffect::None);
        assert_eq!(cfg.user.as_ref().map(|u| u.slug.as_str()), Some("eve"));
    }

    #[test]
    fn settings_without_a_user_keep_the_configured_one() {
        let mut cfg = config();
        cfg.user = Some(ConfigUser {
            slug: "bob".into(),
            name: "Bob".into(),
        });
        let effect =
            apply_settings(&mut cfg, change("https://srv", Some("bob"), None), true).unwrap();
        assert_eq!(effect, SettingsEffect::None);
        assert_eq!(cfg.user.as_ref().map(|u| u.slug.as_str()), Some("bob"));
    }

    #[test]
    fn settings_password_while_locked_is_not_applied() {
        let mut cfg = config();
        let effect = apply_settings(
            &mut cfg,
            change("https://srv", Some("bob"), Some("pw")),
            false,
        )
        .unwrap();
        assert_eq!(effect, SettingsEffect::PasswordNotApplied);
    }

    #[test]
    fn settings_policy_and_backup_apply_without_session_effect() {
        let mut cfg = config();
        let mut c = change("https://srv", Some("bob"), Some(""));
        c.conflict_policy = ConflictPolicy::Prompt;
        c.safety_backup = false;
        assert_eq!(
            apply_settings(&mut cfg, c, true).unwrap(),
            SettingsEffect::None
        );
        assert_eq!(cfg.conflict_policy, ConflictPolicy::Prompt);
        assert!(!cfg.safety_backup);
    }

    #[test]
    fn settings_background_switches_apply_without_session_effect() {
        let mut cfg = config();
        let mut c = change("https://srv", Some("bob"), None);
        c.auto_sync = false;
        c.start_at_login = true;
        assert_eq!(
            apply_settings(&mut cfg, c, true).unwrap(),
            SettingsEffect::None
        );
        assert!(!cfg.auto_sync);
        assert!(cfg.start_at_login);
        let mut c = change("https://srv", Some("bob"), None);
        c.auto_sync = true;
        c.start_at_login = false;
        apply_settings(&mut cfg, c, true).unwrap();
        assert!(cfg.auto_sync);
        assert!(!cfg.start_at_login);
    }

    #[test]
    fn debug_output_never_contains_the_password() {
        let c = change("https://srv", Some("bob"), Some("hunter2"));
        assert!(!format!("{c:?}").contains("hunter2"));
        let e = SettingsEffect::RebuildCreds(Some(Zeroizing::new("hunter2".into())));
        assert!(!format!("{e:?}").contains("hunter2"));
    }
}
