use crate::actions::{self, SessionCreds};
use crate::config::WaystoneConfig;
use crate::keychain::{SecretStore, StoredSession, load_session, save_session};
use crate::net_status::{self, NoInternetReason};
use crate::vault_ops;
use crate::webdav::{BlockingWebDav, WebDavClient, make_blocking_dav};
use anyhow::{Context, Result};
use std::sync::Arc;
use waystone_core::crypto::{KeysMode, Vault};
use waystone_core::url::redact_userinfo;
use zeroize::{Zeroize, Zeroizing};

/// The server (or the whole network) is unreachable; the CLI exits with code 2.
#[derive(Debug)]
pub struct Offline(pub NoInternetReason);

impl std::fmt::Display for Offline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}\n{}", self.0.headline(), self.0.detail())
    }
}

impl std::error::Error for Offline {}

pub struct CliSession {
    pub vault: Arc<Vault>,
    /// Drop it on a blocking thread (reqwest::blocking panics when dropped inside the runtime).
    pub blocking: Arc<BlockingWebDav>,
}

pub async fn ensure_online(server_url: &str) -> Result<()> {
    let url = server_url.to_owned();
    match tokio::task::spawn_blocking(move || net_status::probe(&url)).await? {
        None => Ok(()),
        Some(reason) => Err(Offline(reason).into()),
    }
}

pub fn prompt_secret(label: &str) -> Result<String> {
    Ok(rpassword::prompt_password(label)?)
}

/// The WebDAV password's variable (or its `_FILE` form), read by every command.
const WEBDAV_PASSWORD_VAR: &str = "WAYSTONE_WEBDAV_PASSWORD";
/// The passphrase of an encrypted server, for a command that never prompts (`waystone watch`).
const PASSPHRASE_VAR: &str = "WAYSTONE_PASSPHRASE";
/// Or its recovery key.
const RECOVERY_KEY_VAR: &str = "WAYSTONE_RECOVERY_KEY";

fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The secret `name` from `lookup` (the environment): the variable itself when set and not empty,
/// else the file `{name}_FILE` names, without one trailing newline. None when neither is set;
/// Err for an unreadable or empty file.
fn secret_from(
    lookup: &dyn Fn(&str) -> Option<String>,
    name: &str,
) -> Result<Option<Zeroizing<String>>> {
    if let Some(value) = lookup(name).map(Zeroizing::new)
        && !value.is_empty()
    {
        log::info!("[vault] {name} taken from the environment");
        return Ok(Some(value));
    }
    let file_var = format!("{name}_FILE");
    let Some(path) = lookup(&file_var) else {
        return Ok(None);
    };
    let mut content = Zeroizing::new(std::fs::read_to_string(&path).map_err(|e| {
        log::warn!("[vault] reading {file_var} ({path}) failed: {e}");
        anyhow::anyhow!("cannot read {file_var} ({path}): {e}")
    })?);
    let len = content.len();
    if content.ends_with("\r\n") {
        content.truncate(len - 2);
    } else if content.ends_with('\n') {
        content.truncate(len - 1);
    }
    if content.is_empty() {
        log::warn!("[vault] {file_var} ({path}) is empty");
        anyhow::bail!("{file_var} ({path}) is empty");
    }
    log::info!("[vault] {name} read from {file_var}");
    Ok(Some(content))
}

/// WAYSTONE_WEBDAV_PASSWORD or WAYSTONE_WEBDAV_PASSWORD_FILE; an unreadable file is warned about
/// and ignored (a headless open refuses it instead: `open_headless`).
pub fn env_webdav_password() -> Option<String> {
    match secret_from(&process_env, WEBDAV_PASSWORD_VAR) {
        Ok(p) => p.map(|p| p.to_string()),
        Err(e) => {
            log::warn!("[vault] WebDAV password from the environment ignored: {e:#}");
            None
        }
    }
}

/// The vault secret given without a prompt: WAYSTONE_PASSPHRASE[_FILE] (recovery false) or
/// WAYSTONE_RECOVERY_KEY[_FILE] (recovery true), never both.
fn headless_vault_secret_from(
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<(Zeroizing<String>, bool)>> {
    let passphrase = secret_from(lookup, PASSPHRASE_VAR)?;
    let recovery = secret_from(lookup, RECOVERY_KEY_VAR)?;
    match (passphrase, recovery) {
        (Some(_), Some(_)) => {
            log::warn!("[vault] both a passphrase and a recovery key are set");
            anyhow::bail!("set {PASSPHRASE_VAR} or {RECOVERY_KEY_VAR}, not both")
        }
        (Some(p), None) => Ok(Some((p, false))),
        (None, Some(r)) => Ok(Some((r, true))),
        (None, None) => {
            log::info!("[vault] no passphrase or recovery key in the environment");
            Ok(None)
        }
    }
}

/// The session without any prompt (`waystone watch`): keychain session (unless `store` is
/// `NoKeychain`), else the environment's secrets. Ok(None): offline, retry later. Err: fatal
/// (no server, missing or wrong credentials).
pub async fn open_headless(
    cfg: &WaystoneConfig,
    store: &dyn SecretStore,
) -> Result<Option<SessionCreds>> {
    open_headless_with(cfg, store, &process_env).await
}

/// `open_headless` with the secrets of `env` (`Sync`: held across awaits by a `Send` future).
async fn open_headless_with(
    cfg: &WaystoneConfig,
    store: &dyn SecretStore,
    env: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<Option<SessionCreds>> {
    let url = require_server(cfg)?;
    log::info!("[net] headless open: probing {}", redact_userinfo(url));
    if let Some(reason) = actions::offline_reason(url.to_string()).await {
        log::info!(
            "[net] headless open: offline ({}), will retry",
            reason.headline()
        );
        return Ok(None);
    }
    if let Some(creds) = actions::restore_session(store, url, cfg.username.clone()).await {
        log::info!("[vault] headless open: keychain session restored");
        return Ok(Some(creds));
    }
    let username = cfg.username.clone();
    // An unreadable or empty password file is fatal: nobody is there to type the password.
    let password = secret_from(env, WEBDAV_PASSWORD_VAR)?.map(|p| p.to_string());
    if needs_webdav_password(username.as_deref(), password.as_deref()) {
        let user = username.unwrap_or_default();
        log::error!("[vault] headless open: WebDAV user '{user}' has no password");
        anyhow::bail!(
            "WebDAV user '{user}' has no password: set {WEBDAV_PASSWORD_VAR} or {WEBDAV_PASSWORD_VAR}_FILE"
        );
    }
    let (secret, recovery) = match headless_vault_secret_from(env)? {
        Some((s, recovery)) => (Some(s), recovery),
        None => (None, false),
    };
    log::info!(
        "[vault] headless open: unlocking (secret given={}, recovery={recovery})",
        secret.is_some()
    );
    let secret = secret.map(|s| s.to_string());
    match actions::unlock(url, username, secret, password, recovery, store).await {
        Ok(creds) => {
            log::info!("[vault] headless open: unlocked");
            Ok(Some(creds))
        }
        Err(e) if vault_ops::is_passphrase_required(&e) => {
            log::error!("[vault] headless open: encrypted server, no secret given");
            anyhow::bail!(
                "the server is encrypted: set {PASSPHRASE_VAR}(_FILE) or {RECOVERY_KEY_VAR}(_FILE)"
            )
        }
        Err(e) => {
            if let Some(reason) = actions::offline_reason(url.to_string()).await {
                log::info!(
                    "[net] headless open: unlock failed while offline ({}), will retry",
                    reason.headline()
                );
                return Ok(None);
            }
            if is_transient(&e) {
                log::warn!("[net] headless open: server trouble ({e:#}), will retry");
                return Ok(None);
            }
            log::error!("[vault] headless open: unlock failed: {e:#}");
            Err(e.context("unlocking the vault"))
        }
    }
}

/// The fatal error of a headless command (`waystone watch`) without a configured server.
pub const NO_SERVER: &str = "no server configured: run `waystone init --server <url>` first";

/// The configured server URL; Err(NO_SERVER) when there is none.
pub fn require_server(cfg: &WaystoneConfig) -> Result<&str> {
    if cfg.server_url.is_empty() {
        log::error!("[vault] no server configured");
        anyhow::bail!(NO_SERVER);
    }
    Ok(&cfg.server_url)
}

/// Whether an unlock error is passing server or network trouble, retried rather than fatal: no
/// answer in time, or an HTTP 408, 429 or 5xx (e.g. a proxy in front of a restarting server).
fn is_transient(e: &anyhow::Error) -> bool {
    e.chain().any(|c| match c.downcast_ref::<reqwest::Error>() {
        Some(r) => r.is_timeout() || r.is_connect() || r.is_request(),
        None => http_status_of(&c.to_string())
            .is_some_and(|s| s == 408 || s == 429 || (500..600).contains(&s)),
    })
}

/// The status in a WebDAV error message (`GET /keys.json returned 503 Service Unavailable`).
fn http_status_of(message: &str) -> Option<u16> {
    let (_, rest) = message.rsplit_once(" returned ")?;
    rest.get(..3)?.parse().ok()
}

/// The keychain session for `server_url` and its vault; None when absent, foreign or unusable.
pub fn keychain_vault(store: &dyn SecretStore, server_url: &str) -> Option<(Vault, StoredSession)> {
    let session = load_session(store, server_url)?;
    match session.mdk() {
        Ok(Some(mdk)) => {
            log::info!("[vault] unlocked from keychain session");
            Some((Vault::from_mdk(mdk), session))
        }
        Ok(None) => {
            log::info!("[vault] unlocked from keychain session (unencrypted server)");
            Some((Vault::plain(), session))
        }
        Err(e) => {
            log::warn!("[vault] keychain session unusable ({e:#}); falling back to prompts");
            None
        }
    }
}

/// (username, stored WebDAV password) for a keychain session, shared by CLI and GUI: the
/// configured username wins, and the stored password is used only when it belongs to it.
pub fn session_identity(
    session: &StoredSession,
    configured: Option<String>,
) -> (Option<String>, Option<String>) {
    let username = configured.or_else(|| session.username.clone());
    let password = if session.username == username {
        session.webdav_password.clone()
    } else {
        log::info!(
            "[vault] keychain session belongs to another WebDAV user; ignoring its password"
        );
        None
    };
    (username, password)
}

/// The WebDAV password known without asking: WAYSTONE_WEBDAV_PASSWORD[_FILE] > `stored`.
fn known_password(stored: Option<String>) -> Option<String> {
    env_webdav_password().or(stored)
}

/// (username, known WebDAV password) the GUI uses without prompting: the keychain session's
/// identity (`session_identity`, or the configured username without a session) and
/// WAYSTONE_WEBDAV_PASSWORD[_FILE] or the session's stored password.
pub fn known_webdav_identity(
    session: Option<&StoredSession>,
    configured: Option<String>,
) -> (Option<String>, Option<String>) {
    let (username, stored) = match session {
        Some(s) => session_identity(s, configured),
        None => (configured, None),
    };
    (username, known_password(stored))
}

/// A WebDAV user whose password is not known must type it.
pub fn needs_webdav_password(username: Option<&str>, password: Option<&str>) -> bool {
    username.is_some() && password.is_none()
}

/// WAYSTONE_WEBDAV_PASSWORD[_FILE] > `stored` > prompt (only when a username is set).
pub fn resolve_webdav_password(
    username: Option<&str>,
    stored: Option<String>,
    prompt: &dyn Fn(&str) -> Result<String>,
) -> Result<Option<String>> {
    let Some(user) = username else {
        return Ok(None);
    };
    if let Some(p) = known_password(stored) {
        return Ok(Some(p));
    }
    Ok(Some(prompt(&format!("WebDAV password for {user}: "))?))
}

pub fn remember(
    store: &dyn SecretStore,
    server_url: &str,
    username: Option<String>,
    vault: &Vault,
    webdav_password: Option<String>,
) {
    let mut mdk = vault.export_mdk();
    let session = StoredSession {
        server_url: server_url.to_string(),
        username,
        mdk_hex: mdk.map(hex::encode),
        webdav_password,
    };
    mdk.zeroize();
    log::info!(
        "[vault] remembering session (encrypted={})",
        vault.is_encrypted()
    );
    if let Err(e) = save_session(store, &session) {
        log::warn!("[vault] could not save keychain session ({e:#}); it will not be remembered");
    }
}

/// Online check, then keychain session > prompts; saves the session after a prompted unlock.
pub async fn open(
    cfg: &WaystoneConfig,
    username_override: Option<String>,
    store: &dyn SecretStore,
) -> Result<CliSession> {
    ensure_online(&cfg.server_url).await?;
    open_with(cfg, username_override, store, &prompt_secret).await
}

pub async fn open_with(
    cfg: &WaystoneConfig,
    username_override: Option<String>,
    store: &dyn SecretStore,
    prompt: &dyn Fn(&str) -> Result<String>,
) -> Result<CliSession> {
    let mut username = username_override.or_else(|| cfg.username.clone());
    let (vault, password) = match keychain_vault(store, &cfg.server_url) {
        Some((vault, s)) => {
            let (user, stored) = session_identity(&s, username);
            username = user;
            let had_stored = stored.is_some();
            let pw = resolve_webdav_password(username.as_deref(), stored, prompt)?;
            if !had_stored && pw.is_some() {
                remember(store, &cfg.server_url, username.clone(), &vault, pw.clone());
            }
            (vault, pw)
        }
        None => {
            let pw = resolve_webdav_password(username.as_deref(), None, prompt)?;
            let vault = unlock_from_server(&cfg.server_url, &username, &pw, false, || {
                prompt("Passphrase: ")
            })
            .await?;
            remember(store, &cfg.server_url, username.clone(), &vault, pw.clone());
            (vault, pw)
        }
    };
    let blocking = make_blocking_dav(&cfg.server_url, username, password).await?;
    Ok(CliSession {
        vault: Arc::new(vault),
        blocking: Arc::new(blocking),
    })
}

/// Fetches `/keys.json` once and opens it; `secret` (passphrase or recovery key) is asked
/// only for an encrypted server. CLI + GUI.
pub async fn unlock_from_server(
    server_url: &str,
    username: &Option<String>,
    password: &Option<String>,
    recovery: bool,
    mut secret: impl FnMut() -> Result<String>,
) -> Result<Vault> {
    log::info!(
        "[vault] unlock: fetching /keys.json from {}",
        redact_userinfo(server_url)
    );
    let dav = WebDavClient::new(server_url, username.clone(), password.clone());
    let keys = dav.get("/keys.json").await.inspect_err(|e| {
        log::warn!("[vault] unlock: fetching /keys.json failed: {e:#}");
    })?;
    open_keys(keys, recovery, &mut secret)
}

fn open_keys(
    keys: Option<Vec<u8>>,
    recovery: bool,
    secret: &mut dyn FnMut() -> Result<String>,
) -> Result<Vault> {
    let keys = keys.context("no keys.json on server -- run `waystone init` first")?;
    let opened = match crate::vault_ops::detect_mode(&keys)? {
        KeysMode::Plain => Vault::open(&keys, None, recovery),
        KeysMode::Encrypted => {
            let mut s = secret()?;
            let r = Vault::open(&keys, Some(&s), recovery);
            s.zeroize();
            r
        }
    };
    let vault = opened.map_err(|e| {
        log::warn!("[vault] unlock failed (recovery={recovery}): {e}");
        anyhow::Error::from(e)
    })?;
    log::info!(
        "[vault] unlocked (recovery={recovery}, encrypted={})",
        vault.is_encrypted()
    );
    Ok(vault)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keychain::MemoryStore;
    use waystone_core::crypto::PLAIN_KEYS_JSON;

    fn cfg(url: &str) -> WaystoneConfig {
        WaystoneConfig {
            server_url: url.into(),
            ..Default::default()
        }
    }

    fn seed(store: &MemoryStore, url: &str) {
        let vault = Vault::init("pw").unwrap().0;
        remember(store, url, None, &vault, None);
    }

    fn stored(username: Option<&str>, password: Option<&str>) -> StoredSession {
        StoredSession {
            server_url: "http://a".into(),
            username: username.map(String::from),
            mdk_hex: None,
            webdav_password: password.map(String::from),
        }
    }

    #[test]
    fn known_webdav_identity_uses_the_session_password_of_the_same_user_only() {
        if env_webdav_password().is_some() {
            return; // the environment password would win over every case below
        }
        let s = stored(Some("bob"), Some("dav"));
        assert_eq!(
            known_webdav_identity(Some(&s), None),
            (Some("bob".into()), Some("dav".into()))
        );
        assert_eq!(
            known_webdav_identity(Some(&s), Some("eve".into())),
            (Some("eve".into()), None)
        );
        assert_eq!(
            known_webdav_identity(None, Some("eve".into())),
            (Some("eve".into()), None)
        );
        assert_eq!(known_webdav_identity(None, None), (None, None));
    }

    #[test]
    fn only_a_user_without_a_known_password_must_type_it() {
        assert!(needs_webdav_password(Some("bob"), None));
        assert!(!needs_webdav_password(Some("bob"), Some("dav")));
        assert!(!needs_webdav_password(None, None));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn session_for_same_server_never_prompts() {
        let store = MemoryStore::default();
        seed(&store, "http://127.0.0.1:1");
        let s = open_with(&cfg("http://127.0.0.1:1"), None, &store, &|_| {
            panic!("must not prompt")
        })
        .await
        .unwrap();
        tokio::task::spawn_blocking(move || drop(s)).await.unwrap();
    }

    #[test]
    fn keychain_vault_of_plain_session_is_unencrypted() {
        let store = MemoryStore::default();
        remember(
            &store,
            "http://a",
            Some("bob".into()),
            &Vault::plain(),
            Some("dav".into()),
        );
        let (vault, s) = keychain_vault(&store, "http://a").expect("plain session restores");
        assert!(!vault.is_encrypted());
        assert_eq!(s.webdav_password.as_deref(), Some("dav"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn plain_session_for_same_server_never_prompts() {
        let store = MemoryStore::default();
        remember(&store, "http://127.0.0.1:1", None, &Vault::plain(), None);
        let s = open_with(&cfg("http://127.0.0.1:1"), None, &store, &|_| {
            panic!("must not prompt")
        })
        .await
        .unwrap();
        assert!(!s.vault.is_encrypted());
        tokio::task::spawn_blocking(move || drop(s)).await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn session_for_other_server_falls_back_to_prompt() {
        let store = MemoryStore::default();
        seed(&store, "http://other");
        let c = WaystoneConfig {
            username: Some("bob".into()),
            ..cfg("http://127.0.0.1:1")
        };
        let err = match open_with(&c, None, &store, &|_| anyhow::bail!("prompted")).await {
            Ok(_) => panic!("expected the prompt to be used"),
            Err(e) => e,
        };
        assert!(err.to_string().contains("prompted"), "{err}");
        assert!(load_session(&store, "http://other").is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn prompted_webdav_password_is_remembered_for_next_run() {
        let store = MemoryStore::default();
        let vault = Vault::init("pw").unwrap().0;
        remember(
            &store,
            "http://127.0.0.1:1",
            Some("bob".into()),
            &vault,
            None,
        );
        let c = WaystoneConfig {
            username: Some("bob".into()),
            ..cfg("http://127.0.0.1:1")
        };
        let s = open_with(&c, None, &store, &|_| Ok("dav-pw".into()))
            .await
            .unwrap();
        tokio::task::spawn_blocking(move || drop(s)).await.unwrap();
        let stored = load_session(&store, "http://127.0.0.1:1").unwrap();
        assert_eq!(stored.webdav_password.as_deref(), Some("dav-pw"));
    }

    #[test]
    fn open_keys_on_plain_server_never_asks_for_a_secret() {
        let vault = open_keys(Some(PLAIN_KEYS_JSON.to_vec()), false, &mut || {
            panic!("must not ask for a secret")
        })
        .unwrap();
        assert!(!vault.is_encrypted());
    }

    #[test]
    fn open_keys_on_encrypted_server_asks_exactly_once() {
        let keys = Vault::init("pw").unwrap().0.keys_json().unwrap();
        let mut calls = 0;
        let vault = open_keys(Some(keys), false, &mut || {
            calls += 1;
            Ok("pw".into())
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert!(vault.is_encrypted());
    }

    #[test]
    fn open_keys_without_keys_json_says_run_init() {
        let err = open_keys(None, false, &mut || panic!("no secret"))
            .err()
            .unwrap();
        assert!(
            err.to_string().contains("run `waystone init` first"),
            "{err}"
        );
    }

    fn lookup(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let map: std::collections::HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    fn secret_file(content: &str) -> tempfile::NamedTempFile {
        let f = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(f.path(), content).unwrap();
        f
    }

    fn got(env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        secret_from(env, "S").unwrap().map(|s| s.to_string())
    }

    #[test]
    fn secret_from_prefers_the_variable_over_its_file() {
        let f = secret_file("from-file\n");
        let path = f.path().to_str().unwrap();
        let env = lookup(&[("S", "from-env"), ("S_FILE", path)]);
        assert_eq!(got(&env), Some("from-env".into()));
    }

    #[test]
    fn secret_from_reads_the_file_without_its_trailing_newline() {
        for content in ["pw\n", "pw\r\n", "pw"] {
            let f = secret_file(content);
            let env = lookup(&[("S_FILE", f.path().to_str().unwrap())]);
            assert_eq!(got(&env), Some("pw".into()), "{content:?}");
        }
    }

    #[test]
    fn secret_from_an_empty_variable_falls_back_to_its_file() {
        let f = secret_file("pw\n");
        let env = lookup(&[("S", ""), ("S_FILE", f.path().to_str().unwrap())]);
        assert_eq!(got(&env), Some("pw".into()));
    }

    #[test]
    fn secret_from_an_empty_file_is_an_error() {
        let f = secret_file("\n");
        let env = lookup(&[("S_FILE", f.path().to_str().unwrap())]);
        let err = secret_from(&env, "S").unwrap_err().to_string();
        assert!(err.contains("S_FILE") && err.contains("is empty"), "{err}");
    }

    #[test]
    fn secret_from_a_missing_file_names_it() {
        let env = lookup(&[("S_FILE", "/nonexistent/waystone-secret")]);
        let err = format!("{:#}", secret_from(&env, "S").unwrap_err());
        assert!(err.contains("/nonexistent/waystone-secret"), "{err}");
    }

    #[test]
    fn secret_from_nothing_set_is_none() {
        assert!(secret_from(&lookup(&[]), "S").unwrap().is_none());
    }

    fn vault_secret(vars: &[(&str, &str)]) -> Result<Option<(String, bool)>> {
        headless_vault_secret_from(&lookup(vars)).map(|o| o.map(|(s, r)| (s.to_string(), r)))
    }

    #[test]
    fn headless_vault_secret_is_the_passphrase_or_the_recovery_key() {
        assert_eq!(
            vault_secret(&[("WAYSTONE_PASSPHRASE", "pp")]).unwrap(),
            Some(("pp".into(), false))
        );
        assert_eq!(
            vault_secret(&[("WAYSTONE_RECOVERY_KEY", "rk")]).unwrap(),
            Some(("rk".into(), true))
        );
        assert_eq!(vault_secret(&[]).unwrap(), None);
    }

    #[test]
    fn headless_vault_secret_refuses_both() {
        let err = vault_secret(&[
            ("WAYSTONE_PASSPHRASE", "pp"),
            ("WAYSTONE_RECOVERY_KEY", "rk"),
        ])
        .unwrap_err()
        .to_string();
        assert_eq!(
            err,
            "set WAYSTONE_PASSPHRASE or WAYSTONE_RECOVERY_KEY, not both"
        );
    }

    #[tokio::test]
    async fn open_headless_without_a_server_says_run_init() {
        let store = MemoryStore::default();
        let err = match open_headless(&cfg(""), &store).await {
            Ok(_) => panic!("expected an error"),
            Err(e) => e.to_string(),
        };
        assert_eq!(
            err,
            "no server configured: run `waystone init --server <url>` first"
        );
    }

    #[test]
    fn require_server_returns_the_configured_url() {
        assert_eq!(require_server(&cfg("http://nas")).unwrap(), "http://nas");
        assert_eq!(require_server(&cfg("")).unwrap_err().to_string(), NO_SERVER);
    }

    #[test]
    fn server_errors_and_rate_limits_are_transient_credential_refusals_are_not() {
        let unlock_error = |m: &str| anyhow::anyhow!(m.to_string()).context("unlocking the vault");
        for transient in [
            "GET /keys.json returned 502 Bad Gateway",
            "GET /keys.json returned 503 Service Unavailable",
            "GET /keys.json returned 429 Too Many Requests",
            "GET /keys.json returned 408 Request Timeout",
        ] {
            assert!(is_transient(&unlock_error(transient)), "{transient}");
        }
        for fatal in [
            "GET /keys.json returned 401 Unauthorized",
            "GET /keys.json returned 403 Forbidden",
            "no keys.json on server -- run `waystone init` first",
            vault_ops::PASSPHRASE_REQUIRED,
            "wrong passphrase",
        ] {
            assert!(!is_transient(&unlock_error(fatal)), "{fatal}");
        }
    }

    #[tokio::test]
    async fn an_unanswered_connection_is_transient() {
        let dav = WebDavClient::new("http://127.0.0.1:1", None, None);
        let err = dav.get("/keys.json").await.unwrap_err();
        assert!(is_transient(&err), "{err:#}");
    }

    /// A server answering every request with `status` and `body`; returns its URL.
    fn stub_server(status: &'static str, body: Vec<u8>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut request = [0u8; 8192];
                // The reachability probe connects and closes without a request.
                if !matches!(stream.read(&mut request), Ok(n) if n > 0) {
                    continue;
                }
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        url
    }

    fn encrypted_server() -> String {
        let keys = Vault::init("pw").unwrap().0.keys_json().unwrap();
        stub_server("200 OK", keys)
    }

    async fn headless(cfg: &WaystoneConfig, vars: &[(&str, &str)]) -> Result<Option<SessionCreds>> {
        open_headless_with(cfg, &MemoryStore::default(), &lookup(vars)).await
    }

    fn fatal(result: Result<Option<SessionCreds>>) -> String {
        match result {
            Err(e) => format!("{e:#}"),
            Ok(s) => panic!("expected a fatal error, got a session: {}", s.is_some()),
        }
    }

    #[tokio::test]
    async fn open_headless_unlocks_an_encrypted_server_with_the_passphrase() {
        let url = encrypted_server();
        let creds = headless(&cfg(&url), &[(PASSPHRASE_VAR, "pw")])
            .await
            .unwrap()
            .expect("unlocked");
        assert!(creds.vault.is_encrypted());
        tokio::task::spawn_blocking(move || drop(creds))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn open_headless_on_an_encrypted_server_without_a_secret_is_fatal() {
        let url = encrypted_server();
        assert_eq!(
            fatal(headless(&cfg(&url), &[]).await),
            "the server is encrypted: set WAYSTONE_PASSPHRASE(_FILE) or WAYSTONE_RECOVERY_KEY(_FILE)"
        );
    }

    #[tokio::test]
    async fn open_headless_with_a_wrong_passphrase_is_fatal() {
        let url = encrypted_server();
        let err = fatal(headless(&cfg(&url), &[(PASSPHRASE_VAR, "nope")]).await);
        assert!(err.starts_with("unlocking the vault: "), "{err}");
    }

    #[tokio::test]
    async fn open_headless_for_a_webdav_user_without_a_password_is_fatal() {
        let url = stub_server("200 OK", PLAIN_KEYS_JSON.to_vec());
        let config = WaystoneConfig {
            username: Some("bob".into()),
            ..cfg(&url)
        };
        assert_eq!(
            fatal(headless(&config, &[]).await),
            "WebDAV user 'bob' has no password: set WAYSTONE_WEBDAV_PASSWORD or WAYSTONE_WEBDAV_PASSWORD_FILE"
        );
    }

    #[tokio::test]
    async fn open_headless_with_an_unreadable_webdav_password_file_names_it() {
        let url = stub_server("200 OK", PLAIN_KEYS_JSON.to_vec());
        let config = WaystoneConfig {
            username: Some("bob".into()),
            ..cfg(&url)
        };
        let vars = [(
            "WAYSTONE_WEBDAV_PASSWORD_FILE",
            "/nonexistent/waystone-webdav-password",
        )];
        let err = fatal(headless(&config, &vars).await);
        assert!(
            err.starts_with(
                "cannot read WAYSTONE_WEBDAV_PASSWORD_FILE (/nonexistent/waystone-webdav-password)"
            ),
            "{err}"
        );
    }

    #[tokio::test]
    async fn open_headless_retries_a_failing_server() {
        let url = stub_server("503 Service Unavailable", Vec::new());
        let opened = headless(&cfg(&url), &[(PASSPHRASE_VAR, "pw")]).await;
        assert!(matches!(opened, Ok(None)), "retried, not fatal");
    }

    #[test]
    fn offline_display_is_headline_then_detail() {
        let s = Offline(NoInternetReason::NoNetwork).to_string();
        assert_eq!(
            s,
            "No internet connection detected.\nCheck your Wi-Fi settings and try again."
        );
    }
}
