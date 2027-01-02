use crate::actions::{self, SessionCreds};
use crate::config::{WaystoneConfig, require_user};
use crate::keychain::{SecretStore, StoredSession, load_session, save_session};
use crate::net_status::{self, NoInternetReason};
use crate::webdav::BlockingWebDav;
use anyhow::Result;
use std::sync::Arc;
use waystone_core::url::redact_userinfo;
use waystone_core::users::User;
use zeroize::Zeroizing;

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

/// The CLI's password prompt: without the keychain, only on a terminal (else it fails at once).
pub fn prompt_for(no_keychain: bool) -> fn(&str) -> Result<String> {
    if no_keychain {
        prompt_if_terminal
    } else {
        prompt_secret
    }
}

fn prompt_if_terminal(label: &str) -> Result<String> {
    use std::io::IsTerminal;
    prompt_on_terminal(std::io::stdin().is_terminal(), label, &prompt_secret)
}

fn prompt_on_terminal(
    is_terminal: bool,
    label: &str,
    prompt: &dyn Fn(&str) -> Result<String>,
) -> Result<String> {
    if is_terminal {
        log::info!("[session] no keychain: asking for the WebDAV password on the terminal");
        return prompt(label);
    }
    let msg = format!(
        "no terminal to type the WebDAV password: {}",
        password_vars_hint()
    );
    log::warn!("[session] {msg}");
    anyhow::bail!(msg)
}

/// The WebDAV password's variable (or its `_FILE` form), read by every command.
const WEBDAV_PASSWORD_VAR: &str = "WAYSTONE_WEBDAV_PASSWORD";

/// How to give the WebDAV password when nobody can type it.
fn password_vars_hint() -> String {
    format!("set {WEBDAV_PASSWORD_VAR} or {WEBDAV_PASSWORD_VAR}_FILE")
}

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
        log::info!("[session] {name} taken from the environment");
        return Ok(Some(value));
    }
    let file_var = format!("{name}_FILE");
    let Some(path) = lookup(&file_var) else {
        return Ok(None);
    };
    let mut content = Zeroizing::new(std::fs::read_to_string(&path).map_err(|e| {
        log::warn!("[session] reading {file_var} ({path}) failed: {e}");
        anyhow::anyhow!("cannot read {file_var} ({path}): {e}")
    })?);
    let len = content.len();
    if content.ends_with("\r\n") {
        content.truncate(len - 2);
    } else if content.ends_with('\n') {
        content.truncate(len - 1);
    }
    if content.is_empty() {
        log::warn!("[session] {file_var} ({path}) is empty");
        anyhow::bail!("{file_var} ({path}) is empty");
    }
    log::info!("[session] {name} read from {file_var}");
    Ok(Some(content))
}

/// WAYSTONE_WEBDAV_PASSWORD or WAYSTONE_WEBDAV_PASSWORD_FILE; an unreadable file is warned about
/// and ignored (a headless open refuses it instead: `open_headless`).
pub fn env_webdav_password() -> Option<String> {
    match secret_from(&process_env, WEBDAV_PASSWORD_VAR) {
        Ok(p) => p.map(|p| p.to_string()),
        Err(e) => {
            log::warn!("[session] WebDAV password from the environment ignored: {e:#}");
            None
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
    let slug = require_user(cfg)?.slug.as_str();
    log::info!("[net] headless open: probing {}", redact_userinfo(url));
    if let Some(reason) = actions::offline_reason(url.to_string()).await {
        log::info!(
            "[net] headless open: offline ({}), will retry",
            reason.headline()
        );
        return Ok(None);
    }
    if let Some(creds) =
        actions::restore_session(store, url, Some(slug), cfg.username.clone()).await
    {
        log::info!("[session] headless open: keychain session restored");
        return Ok(Some(creds));
    }
    let username = cfg.username.clone();
    // An unreadable or empty password file is fatal: nobody is there to type the password.
    let password = secret_from(env, WEBDAV_PASSWORD_VAR)?.map(|p| p.to_string());
    if needs_webdav_password(username.as_deref(), password.as_deref()) {
        let user = username.unwrap_or_default();
        log::error!("[session] headless open: WebDAV user '{user}' has no password");
        anyhow::bail!(
            "WebDAV user '{user}' has no password: {}",
            password_vars_hint()
        );
    }
    log::info!("[session] headless open: signing in");
    match actions::sign_in(url, Some(slug), username, password, store).await {
        Ok(creds) => {
            log::info!("[session] headless open: signed in");
            Ok(Some(creds))
        }
        Err(e) => {
            if let Some(reason) = actions::offline_reason(url.to_string()).await {
                log::info!(
                    "[net] headless open: sign in failed while offline ({}), will retry",
                    reason.headline()
                );
                return Ok(None);
            }
            if is_transient(&e) {
                log::warn!("[net] headless open: server trouble ({e:#}), will retry");
                return Ok(None);
            }
            log::error!("[session] headless open: sign in failed: {e:#}");
            Err(e.context("signing in to the server"))
        }
    }
}

/// The fatal error of a headless command (`waystone watch`) without a configured server.
pub const NO_SERVER: &str = "no server configured: run `waystone init --server <url>` first";

/// The configured server URL; Err(NO_SERVER) when there is none.
pub fn require_server(cfg: &WaystoneConfig) -> Result<&str> {
    if cfg.server_url.is_empty() {
        log::error!("[session] no server configured");
        anyhow::bail!(NO_SERVER);
    }
    Ok(&cfg.server_url)
}

/// Whether a sign-in error is passing server or network trouble, retried rather than fatal: no
/// answer in time, or an HTTP 408, 429 or 5xx (e.g. a proxy in front of a restarting server).
fn is_transient(e: &anyhow::Error) -> bool {
    e.chain().any(|c| match c.downcast_ref::<reqwest::Error>() {
        Some(r) => r.is_timeout() || r.is_connect() || r.is_request(),
        None => http_status_of(&c.to_string())
            .is_some_and(|s| s == 408 || s == 429 || (500..600).contains(&s)),
    })
}

/// The status in a WebDAV error message (`PROPFIND / returned 503 Service Unavailable`).
fn http_status_of(message: &str) -> Option<u16> {
    let (_, rest) = message.rsplit_once(" returned ")?;
    rest.get(..3)?.parse().ok()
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
            "[session] keychain session belongs to another WebDAV user; ignoring its password"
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
    webdav_password: Option<String>,
) {
    let session = StoredSession {
        server_url: server_url.to_string(),
        username,
        webdav_password,
    };
    log::info!(
        "[session] remembering session for {}",
        redact_userinfo(server_url)
    );
    if let Err(e) = save_session(store, &session) {
        log::warn!("[session] could not save keychain session ({e:#}); it will not be remembered");
    }
}

/// Online check, then keychain session > prompts; saves the session after a prompted sign-in.
pub async fn open(
    cfg: &WaystoneConfig,
    username_override: Option<String>,
    store: &dyn SecretStore,
    prompt: &dyn Fn(&str) -> Result<String>,
) -> Result<CliSession> {
    require_user(cfg)?;
    ensure_online(&cfg.server_url).await?;
    open_with(cfg, username_override, store, prompt).await
}

pub async fn open_with(
    cfg: &WaystoneConfig,
    username_override: Option<String>,
    store: &dyn SecretStore,
    prompt: &dyn Fn(&str) -> Result<String>,
) -> Result<CliSession> {
    let slug = require_user(cfg)?.slug.as_str();
    let stored = load_session(store, &cfg.server_url);
    let had_session = stored.is_some();
    let (username, password) = webdav_login(cfg, stored, username_override, store, prompt)?;
    let creds = if had_session {
        let creds = actions::open_session(&cfg.server_url, Some(slug), username, password).await?;
        log::info!("[session] CLI session opened from the keychain (user {slug})");
        creds
    } else {
        let creds =
            actions::sign_in(&cfg.server_url, Some(slug), username, password, store).await?;
        log::info!("[session] CLI session opened after signing in (user {slug})");
        creds
    };
    let blocking = Arc::clone(&creds.blocking_dav);
    actions::drop_off_runtime(creds);
    Ok(CliSession { blocking })
}

/// The WebDAV login for `cfg`'s server, without checking it: the keychain session's (`stored`)
/// identity (`session_identity`) or the configured username, and its password
/// (`resolve_webdav_password`, prompting when unknown). A password typed for a keychain session
/// that had none is remembered.
pub fn webdav_login(
    cfg: &WaystoneConfig,
    stored: Option<StoredSession>,
    username_override: Option<String>,
    store: &dyn SecretStore,
    prompt: &dyn Fn(&str) -> Result<String>,
) -> Result<(Option<String>, Option<String>)> {
    let username = username_override.or_else(|| cfg.username.clone());
    match stored {
        Some(s) => {
            let (username, stored) = session_identity(&s, username);
            let had_stored = stored.is_some();
            let password = resolve_webdav_password(username.as_deref(), stored, prompt)?;
            if !had_stored && password.is_some() {
                remember(store, &cfg.server_url, username.clone(), password.clone());
            }
            Ok((username, password))
        }
        None => {
            let password = resolve_webdav_password(username.as_deref(), None, prompt)?;
            Ok((username, password))
        }
    }
}

/// The configured server and its WebDAV login (`webdav_login` with the keychain session), for
/// the user commands that talk to the server root.
fn root_login<'a>(
    cfg: &'a WaystoneConfig,
    store: &dyn SecretStore,
    prompt: &dyn Fn(&str) -> Result<String>,
) -> Result<(&'a str, Option<String>, Option<String>)> {
    let url = require_server(cfg)?;
    let (username, password) = webdav_login(cfg, load_session(store, url), None, store, prompt)?;
    Ok((url, username, password))
}

/// `waystone users`: the server's users, listed from its root.
pub async fn list_users_with(
    cfg: &WaystoneConfig,
    store: &dyn SecretStore,
    prompt: &dyn Fn(&str) -> Result<String>,
) -> Result<Vec<User>> {
    let (url, username, password) = root_login(cfg, store, prompt)?;
    actions::list_users(url, username, password).await
}

/// `waystone user <name>`: creates or joins `name` (the caller saves it in the config).
pub async fn choose_user_with(
    cfg: &WaystoneConfig,
    name: &str,
    store: &dyn SecretStore,
    prompt: &dyn Fn(&str) -> Result<String>,
) -> Result<User> {
    let (url, username, password) = root_login(cfg, store, prompt)?;
    actions::choose_user(url, username, password, name).await
}

/// The lines of `waystone users`: `name (slug)`, the configured user marked with `*`.
pub fn user_lines(users: &[User], current: Option<&User>) -> Vec<String> {
    if users.is_empty() {
        return vec!["No users yet.".to_string()];
    }
    users
        .iter()
        .map(|u| {
            let mark = if current.is_some_and(|c| c.slug == u.slug) {
                '*'
            } else {
                ' '
            };
            format!("{mark} {} ({})", u.name, u.slug)
        })
        .collect()
}

/// The user `waystone init` ends with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitUser {
    /// `--user <name>`: created when new, joined when it exists.
    Choose(String),
    /// No `--user`: the configured user, on the same server.
    Keep(User),
}

/// `waystone init`'s user, decided before any request: `--user`, else the one `cfg` keeps on
/// `server` (`WaystoneConfig::user_for`); neither is an error.
pub fn init_user(
    cfg: &WaystoneConfig,
    server: &str,
    user_name: Option<String>,
) -> Result<InitUser> {
    if let Some(name) = user_name {
        return Ok(InitUser::Choose(name));
    }
    let Some(kept) = cfg.user_for(server) else {
        log::warn!("[user] init refused: no --user and none configured for this server");
        anyhow::bail!("pick a user with --user <name> (created when new, joined when it exists)");
    };
    log::info!("[user] init keeps user {} ({})", kept.name, kept.slug);
    Ok(InitUser::Keep(kept))
}

/// `waystone init`: checks the login on `server` (remembering it), then creates or joins the
/// user (`init_user`). Returns the config to save and its user.
pub async fn init_with(
    mut cfg: WaystoneConfig,
    server: &str,
    username: Option<String>,
    user: InitUser,
    store: &dyn SecretStore,
    prompt: &dyn Fn(&str) -> Result<String>,
) -> Result<(WaystoneConfig, User)> {
    let password = resolve_webdav_password(username.as_deref(), None, prompt)?;
    let creds = actions::setup(
        server,
        username.as_deref().unwrap_or_default(),
        password.clone().unwrap_or_default(),
        store,
    )
    .await
    .inspect_err(|e| log::warn!("[session] cli init failed: {e:#}"))?;
    actions::drop_off_runtime(creds);
    cfg.server_url = server.to_string();
    cfg.username = username.clone();
    let user = match user {
        InitUser::Choose(name) => actions::choose_user(server, username, password, &name).await?,
        InitUser::Keep(kept) => kept,
    };
    cfg.user = Some(user.clone());
    Ok((cfg, user))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::is_no_user;
    use crate::config::tests::user;
    use crate::keychain::{MemoryStore, NoKeychain};
    use crate::webdav::WebDavClient;

    fn cfg(url: &str) -> WaystoneConfig {
        WaystoneConfig {
            server_url: url.into(),
            user: Some(user("kevin", "Kevin")),
            ..Default::default()
        }
    }

    fn seed(store: &MemoryStore, url: &str) {
        remember(store, url, None, None);
    }

    fn stored(username: Option<&str>, password: Option<&str>) -> StoredSession {
        StoredSession {
            server_url: "http://a".into(),
            username: username.map(String::from),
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
        remember(&store, "http://127.0.0.1:1", Some("bob".into()), None);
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
        let sign_in_error =
            |m: &str| anyhow::anyhow!(m.to_string()).context("signing in to the server");
        for transient in [
            "PROPFIND / returned 502 Bad Gateway",
            "PROPFIND / returned 503 Service Unavailable",
            "PROPFIND / returned 429 Too Many Requests",
            "PROPFIND / returned 408 Request Timeout",
        ] {
            assert!(is_transient(&sign_in_error(transient)), "{transient}");
        }
        for fatal in [
            "PROPFIND / returned 401 Unauthorized",
            "PROPFIND / returned 403 Forbidden",
        ] {
            assert!(!is_transient(&sign_in_error(fatal)), "{fatal}");
        }
    }

    #[tokio::test]
    async fn an_unanswered_connection_is_transient() {
        let dav = WebDavClient::new("http://127.0.0.1:1", None, None);
        let err = dav.propfind("/").await.unwrap_err();
        assert!(is_transient(&err), "{err:#}");
    }

    /// Request lines (`PROPFIND / HTTP/1.1`) a stub server received.
    type RequestLog = Arc<std::sync::Mutex<Vec<String>>>;

    /// A server answering every request with `status` and `body`; returns its URL.
    fn stub_server(status: &'static str, body: Vec<u8>) -> String {
        logged_stub_server(status, body).0
    }

    /// `stub_server` that also records each request line.
    fn logged_stub_server(status: &'static str, body: Vec<u8>) -> (String, RequestLog) {
        routed_stub_server(move |_| (status, body.clone()))
    }

    /// A server answering each request with what `route` gives for its request line
    /// (`GET /users/kevin/user.json HTTP/1.1`); records the request lines.
    fn routed_stub_server(
        route: impl Fn(&str) -> (&'static str, Vec<u8>) + Send + 'static,
    ) -> (String, RequestLog) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let log = RequestLog::default();
        let requests = Arc::clone(&log);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut request = [0u8; 8192];
                // The reachability probe connects and closes without a request.
                let n = match stream.read(&mut request) {
                    Ok(n) if n > 0 => n,
                    _ => continue,
                };
                let text = String::from_utf8_lossy(&request[..n]);
                let line = text.lines().next().unwrap_or_default().to_string();
                requests
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(line.clone());
                let (status, body) = route(&line);
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (url, log)
    }

    fn requests(log: &RequestLog) -> Vec<String> {
        log.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    const EMPTY_MULTISTATUS: &[u8] =
        br#"<?xml version="1.0"?><D:multistatus xmlns:D="DAV:"></D:multistatus>"#;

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
    async fn open_headless_signs_in_with_the_webdav_password_only() {
        let (url, log) = logged_stub_server("207 Multi-Status", EMPTY_MULTISTATUS.to_vec());
        let config = WaystoneConfig {
            username: Some("bob".into()),
            ..cfg(&url)
        };
        let creds = headless(&config, &[("WAYSTONE_WEBDAV_PASSWORD", "dav-pw")])
            .await
            .unwrap()
            .expect("signed in");
        tokio::task::spawn_blocking(move || drop(creds))
            .await
            .unwrap();
        let seen = requests(&log);
        assert!(
            seen.iter().any(|r| r.starts_with("PROPFIND / ")),
            "{seen:?}"
        );
        assert!(!seen.iter().any(|r| r.contains("keys.json")), "{seen:?}");
    }

    #[tokio::test]
    async fn setup_checks_the_login_without_keys_json_and_remembers_the_session() {
        let (url, log) = logged_stub_server("207 Multi-Status", EMPTY_MULTISTATUS.to_vec());
        let store = MemoryStore::default();
        let creds = actions::setup(&url, "bob", "dav-pw".into(), &store)
            .await
            .expect("set up");
        tokio::task::spawn_blocking(move || drop(creds))
            .await
            .unwrap();
        let seen = requests(&log);
        assert!(
            seen.iter().any(|r| r.starts_with("PROPFIND / ")),
            "{seen:?}"
        );
        assert!(!seen.iter().any(|r| r.contains("keys.json")), "{seen:?}");
        assert!(!seen.iter().any(|r| r.starts_with("PUT ")), "{seen:?}");
        let stored = load_session(&store, &url).expect("remembered");
        assert_eq!(stored.username.as_deref(), Some("bob"));
        assert_eq!(stored.webdav_password.as_deref(), Some("dav-pw"));
    }

    #[tokio::test]
    async fn setup_with_a_refused_login_fails_and_remembers_nothing() {
        let url = stub_server("401 Unauthorized", Vec::new());
        let store = MemoryStore::default();
        let err = match actions::setup(&url, "bob", "wrong".into(), &store).await {
            Ok(_) => panic!("expected the login to be refused"),
            Err(e) => format!("{e:#}"),
        };
        assert!(err.starts_with("PROPFIND / returned 401"), "{err}");
        assert!(load_session(&store, &url).is_none());
    }

    #[tokio::test]
    async fn sign_in_checks_the_login_without_keys_json() {
        let (url, log) = logged_stub_server("207 Multi-Status", EMPTY_MULTISTATUS.to_vec());
        let store = MemoryStore::default();
        let creds = actions::sign_in(&url, None, None, None, &store)
            .await
            .expect("signed in");
        tokio::task::spawn_blocking(move || drop(creds))
            .await
            .unwrap();
        let seen = requests(&log);
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert!(seen[0].starts_with("PROPFIND / "), "{seen:?}");
        assert!(load_session(&store, &url).is_some());
    }

    #[tokio::test]
    async fn open_headless_with_a_refused_login_is_fatal() {
        let url = stub_server("401 Unauthorized", Vec::new());
        let err = fatal(headless(&cfg(&url), &[]).await);
        assert!(
            err.starts_with("signing in to the server: PROPFIND / returned 401"),
            "{err}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn open_with_without_a_keychain_session_checks_the_login_and_remembers_it() {
        let (url, log) = logged_stub_server("207 Multi-Status", EMPTY_MULTISTATUS.to_vec());
        let store = MemoryStore::default();
        let c = WaystoneConfig {
            username: Some("bob".into()),
            ..cfg(&url)
        };
        let s = open_with(&c, None, &store, &|_| Ok("dav-pw".into()))
            .await
            .unwrap();
        tokio::task::spawn_blocking(move || drop(s)).await.unwrap();
        let seen = requests(&log);
        assert!(
            seen.iter().any(|r| r.starts_with("PROPFIND / ")),
            "{seen:?}"
        );
        assert!(!seen.iter().any(|r| r.contains("keys.json")), "{seen:?}");
        let stored = load_session(&store, &url).expect("remembered");
        assert_eq!(stored.webdav_password.as_deref(), Some("dav-pw"));
    }

    #[test]
    fn without_a_terminal_the_password_prompt_fails_naming_the_variables() {
        let err = prompt_on_terminal(false, "WebDAV password for bob: ", &|_| {
            panic!("must not prompt")
        })
        .unwrap_err()
        .to_string();
        assert!(err.contains("WAYSTONE_WEBDAV_PASSWORD "), "{err}");
        assert!(err.contains("WAYSTONE_WEBDAV_PASSWORD_FILE"), "{err}");
    }

    #[test]
    fn on_a_terminal_the_password_prompt_asks() {
        let got = prompt_on_terminal(true, "WebDAV password for bob: ", &|label| {
            assert_eq!(label, "WebDAV password for bob: ");
            Ok("typed".into())
        })
        .unwrap();
        assert_eq!(got, "typed");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn open_with_without_a_keychain_signs_in_though_nothing_is_remembered() {
        let (url, log) = logged_stub_server("207 Multi-Status", EMPTY_MULTISTATUS.to_vec());
        let s = open_with(&cfg(&url), None, &NoKeychain, &|_| {
            panic!("must not prompt")
        })
        .await
        .unwrap();
        tokio::task::spawn_blocking(move || drop(s)).await.unwrap();
        let seen = requests(&log);
        assert!(
            seen.iter().any(|r| r.starts_with("PROPFIND / ")),
            "{seen:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn init_without_a_keychain_signs_in_though_nothing_is_remembered() {
        let (url, _log) = users_server();
        let (next, chosen) = init_with(
            WaystoneConfig::default(),
            &url,
            Some("alice".into()),
            InitUser::Choose("bob".into()),
            &NoKeychain,
            &|_| Ok("dav-pw".into()),
        )
        .await
        .unwrap();
        assert_eq!(chosen, user("bob", "Bob"));
        assert_eq!(next.user, Some(user("bob", "Bob")));
    }

    #[tokio::test]
    async fn open_headless_for_a_webdav_user_without_a_password_is_fatal() {
        let url = stub_server("207 Multi-Status", EMPTY_MULTISTATUS.to_vec());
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
        let url = stub_server("207 Multi-Status", EMPTY_MULTISTATUS.to_vec());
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
        let opened = headless(&cfg(&url), &[]).await;
        assert!(matches!(opened, Ok(None)), "retried, not fatal");
    }

    #[tokio::test]
    async fn sign_in_for_a_user_checks_the_root_and_syncs_under_its_space() {
        let (url, log) = logged_stub_server("207 Multi-Status", EMPTY_MULTISTATUS.to_vec());
        let store = MemoryStore::default();
        let creds = actions::sign_in(&url, Some("kevin"), None, None, &store)
            .await
            .expect("signed in");
        creds.dav.get("probe.json").await.unwrap();
        let blocking = Arc::clone(&creds.blocking_dav);
        tokio::task::spawn_blocking(move || {
            waystone_sync::WebDav::get(blocking.as_ref(), "blocking.json").unwrap();
            drop(blocking);
            drop(creds);
        })
        .await
        .unwrap();
        let seen = requests(&log);
        assert!(seen[0].starts_with("PROPFIND / "), "{seen:?}");
        assert!(
            seen.iter().any(|r| r.starts_with("MKCOL /users/kevin ")),
            "the user space is ensured: {seen:?}"
        );
        assert!(
            seen.iter()
                .any(|r| r.starts_with("GET /users/kevin/probe.json ")),
            "{seen:?}"
        );
        assert!(
            seen.iter()
                .any(|r| r.starts_with("GET /users/kevin/blocking.json ")),
            "{seen:?}"
        );
    }

    #[test]
    fn session_base_url_is_the_user_space_or_the_root() {
        assert_eq!(
            actions::session_base_url("http://nas/dav/", Some("kevin")),
            "http://nas/dav/users/kevin"
        );
        assert_eq!(
            actions::session_base_url("http://nas/dav", None),
            "http://nas/dav"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn open_with_without_a_user_fails_with_no_user() {
        let store = MemoryStore::default();
        seed(&store, "http://127.0.0.1:1");
        let c = WaystoneConfig {
            user: None,
            ..cfg("http://127.0.0.1:1")
        };
        let err = match open_with(&c, None, &store, &|_| panic!("must not prompt")).await {
            Ok(_) => panic!("expected NO_USER"),
            Err(e) => e,
        };
        assert!(is_no_user(&err), "{err:#}");
        assert!(err.to_string().contains("pick a user first"), "{err}");
    }

    #[tokio::test]
    async fn open_headless_without_a_user_is_fatal_with_no_user() {
        let url = stub_server("207 Multi-Status", EMPTY_MULTISTATUS.to_vec());
        let c = WaystoneConfig {
            user: None,
            ..cfg(&url)
        };
        let err = match headless(&c, &[]).await {
            Err(e) => e,
            Ok(s) => panic!("expected NO_USER, got a session: {}", s.is_some()),
        };
        assert!(is_no_user(&err), "{err:#}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn open_with_a_keychain_session_syncs_under_the_user_space() {
        let (url, log) = logged_stub_server("207 Multi-Status", EMPTY_MULTISTATUS.to_vec());
        let store = MemoryStore::default();
        seed(&store, &url);
        let s = open_with(&cfg(&url), None, &store, &|_| panic!("must not prompt"))
            .await
            .unwrap();
        tokio::task::spawn_blocking(move || {
            waystone_sync::WebDav::get(s.blocking.as_ref(), "x.json").unwrap();
            drop(s);
        })
        .await
        .unwrap();
        let seen = requests(&log);
        assert!(
            seen.iter().any(|r| r.starts_with("MKCOL /users/kevin ")),
            "{seen:?}"
        );
        assert!(
            seen.iter()
                .any(|r| r.starts_with("GET /users/kevin/x.json ")),
            "{seen:?}"
        );
    }

    fn users_server() -> (String, RequestLog) {
        routed_stub_server(|line| {
            let body = |s: &str| s.as_bytes().to_vec();
            if line.starts_with("PROPFIND /users ") {
                (
                    "207 Multi-Status",
                    body(
                        r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/users/</D:href></D:response><D:response><D:href>/users/kevin/</D:href></D:response><D:response><D:href>/users/bob/</D:href></D:response></D:multistatus>"#,
                    ),
                )
            } else if line.starts_with("GET /users/kevin/user.json ") {
                ("200 OK", body(r#"{"name":"Kevin"}"#))
            } else if line.starts_with("GET /users/bob/user.json ") {
                ("200 OK", body(r#"{"name":"Bob"}"#))
            } else if line.starts_with("GET ") {
                ("404 Not Found", Vec::new())
            } else if line.starts_with("PUT ") || line.starts_with("MKCOL ") {
                ("201 Created", Vec::new())
            } else {
                ("207 Multi-Status", EMPTY_MULTISTATUS.to_vec())
            }
        })
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn users_lists_the_server_users_from_its_root() {
        let (url, log) = users_server();
        let store = MemoryStore::default();
        seed(&store, &url);
        let users = list_users_with(&cfg(&url), &store, &|_| panic!("must not prompt"))
            .await
            .unwrap();
        assert_eq!(users, vec![user("bob", "Bob"), user("kevin", "Kevin")]);
        assert!(
            requests(&log)
                .iter()
                .any(|r| r.starts_with("PROPFIND /users ")),
            "listed at the root"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_lists_and_chooses_users_at_the_root_then_moves_to_the_chosen_space() {
        let (url, log) = users_server();
        let store = MemoryStore::default();
        let creds = actions::sign_in(&url, None, Some("alice".into()), Some("pw".into()), &store)
            .await
            .unwrap();
        let users = actions::list_users_in(&creds, &url).await.unwrap();
        assert_eq!(users, vec![user("bob", "Bob"), user("kevin", "Kevin")]);
        let chosen = actions::choose_user_in(&creds, &url, "bob").await.unwrap();
        assert_eq!(chosen, user("bob", "Bob"));
        let moved = actions::rebase_creds(&creds, &url, Some("bob"))
            .await
            .unwrap();
        moved.dav.get("x.json").await.unwrap();
        tokio::task::spawn_blocking(move || {
            drop(creds);
            drop(moved);
        })
        .await
        .unwrap();
        let seen = requests(&log);
        assert!(
            seen.iter().any(|r| r.starts_with("GET /users/bob/x.json ")),
            "{seen:?}"
        );
    }

    #[test]
    fn user_lines_mark_the_current_user() {
        let current = user("kevin", "Kevin");
        assert_eq!(
            user_lines(
                &[user("bob", "Bob"), user("kevin", "Kevin")],
                Some(&current)
            ),
            vec!["  Bob (bob)".to_string(), "* Kevin (kevin)".to_string()]
        );
        assert_eq!(user_lines(&[], None), vec!["No users yet.".to_string()]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn user_creates_a_new_user_with_its_user_json() {
        let (url, log) = users_server();
        let store = MemoryStore::default();
        seed(&store, &url);
        let chosen = choose_user_with(&cfg(&url), "Eve", &store, &|_| panic!("must not prompt"))
            .await
            .unwrap();
        assert_eq!(chosen, user("Eve", "Eve"));
        let seen = requests(&log);
        assert!(
            seen.iter().any(|r| r.starts_with("MKCOL /users/Eve ")),
            "{seen:?}"
        );
        assert!(
            seen.iter()
                .any(|r| r.starts_with("PUT /users/Eve/user.json ")),
            "{seen:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn user_joins_an_existing_user() {
        let (url, log) = users_server();
        let store = MemoryStore::default();
        seed(&store, &url);
        let chosen = choose_user_with(&cfg(&url), "bob", &store, &|_| panic!("must not prompt"))
            .await
            .unwrap();
        assert_eq!(chosen, user("bob", "Bob"));
        assert!(!requests(&log).iter().any(|r| r.starts_with("PUT ")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn init_with_a_user_signs_in_and_saves_server_login_and_user() {
        let (url, _log) = users_server();
        let store = MemoryStore::default();
        let start = WaystoneConfig::default();
        let (next, chosen) = init_with(
            start,
            &url,
            Some("alice".into()),
            InitUser::Choose("bob".into()),
            &store,
            &|_| Ok("dav-pw".into()),
        )
        .await
        .unwrap();
        assert_eq!(chosen, user("bob", "Bob"));
        assert_eq!(next.server_url, url);
        assert_eq!(next.username.as_deref(), Some("alice"));
        assert_eq!(next.user, Some(user("bob", "Bob")));
        let stored = load_session(&store, &url).expect("remembered");
        assert_eq!(stored.webdav_password.as_deref(), Some("dav-pw"));
    }

    #[test]
    fn init_user_is_the_named_one_else_the_one_configured_for_that_server() {
        let named = init_user(&WaystoneConfig::default(), "http://a", Some("Eve".into())).unwrap();
        assert_eq!(named, InitUser::Choose("Eve".into()));
        let kept = init_user(&cfg("http://a"), "http://a", None).unwrap();
        assert_eq!(kept, InitUser::Keep(user("kevin", "Kevin")));
        for (c, server) in [
            (WaystoneConfig::default(), "http://a"),
            (cfg("http://a"), "http://b"),
        ] {
            let err = init_user(&c, server, None).unwrap_err().to_string();
            assert!(err.contains("--user"), "{err}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn init_without_a_user_keeps_the_configured_one() {
        let (url, log) = users_server();
        let store = MemoryStore::default();
        let kept = init_user(&cfg(&url), &url, None).unwrap();
        let (next, chosen) = init_with(cfg(&url), &url, None, kept, &store, &|_| {
            panic!("must not prompt")
        })
        .await
        .unwrap();
        assert_eq!(chosen, user("kevin", "Kevin"));
        assert_eq!(next.user, Some(user("kevin", "Kevin")));
        assert!(
            !requests(&log)
                .iter()
                .any(|r| r.starts_with("PUT ") || r.contains("/users")),
            "a kept user is neither created nor listed"
        );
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
