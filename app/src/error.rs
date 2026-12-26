//! The one error shape every command rejects with: `{code, message}`.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    VaultExists,
    PassphraseRequired,
    Locked,
    Offline,
    Invalid,
    NotFound,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CmdError {
    pub code: ErrorCode,
    pub message: String,
}

/// A rejected input (target or server URL validation); maps to `invalid`.
#[derive(Debug)]
pub struct Invalid(pub String);

impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Invalid {}

/// A target id that is not in the config; maps to `notFound`.
#[derive(Debug)]
pub struct NotFound(pub String);

impl std::fmt::Display for NotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NotFound {}

impl CmdError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn locked() -> Self {
        Self::new(ErrorCode::Locked, "Unlock Waystone first.")
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Invalid, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }
}

impl From<anyhow::Error> for CmdError {
    fn from(e: anyhow::Error) -> Self {
        use waystone_desktop::cli_session::Offline;
        use waystone_desktop::vault_ops::{PASSPHRASE_REQUIRED, VaultExists};
        let code = if e.downcast_ref::<VaultExists>().is_some() {
            ErrorCode::VaultExists
        } else if e.chain().any(|c| c.to_string() == PASSPHRASE_REQUIRED) {
            ErrorCode::PassphraseRequired
        } else if e.downcast_ref::<Offline>().is_some() {
            ErrorCode::Offline
        } else if e.downcast_ref::<Invalid>().is_some() {
            ErrorCode::Invalid
        } else if e.downcast_ref::<NotFound>().is_some() {
            ErrorCode::NotFound
        } else {
            ErrorCode::Failed
        };
        Self::new(code, format!("{e:#}"))
    }
}

impl std::fmt::Display for CmdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;
    use serde_json::json;
    use waystone_desktop::cli_session::Offline;
    use waystone_desktop::net_status::NoInternetReason;
    use waystone_desktop::vault_ops::{PASSPHRASE_REQUIRED, VAULT_EXISTS, VaultExists};

    fn code_of(e: anyhow::Error) -> ErrorCode {
        CmdError::from(e).code
    }

    #[test]
    fn vault_exists_maps_to_vault_exists_with_its_message() {
        let e = CmdError::from(anyhow::Error::from(VaultExists));
        assert_eq!(e, CmdError::new(ErrorCode::VaultExists, VAULT_EXISTS));
    }

    #[test]
    fn passphrase_required_maps_even_under_context() {
        let e = Err::<(), _>(anyhow::anyhow!(PASSPHRASE_REQUIRED))
            .context("unlock")
            .unwrap_err();
        assert_eq!(code_of(e), ErrorCode::PassphraseRequired);
    }

    #[test]
    fn offline_maps_to_offline() {
        let e = anyhow::Error::from(Offline(NoInternetReason::ServerUnreachable));
        let c = CmdError::from(e);
        assert_eq!(c.code, ErrorCode::Offline);
        assert!(c.message.contains("Can't reach your Waystone server."));
    }

    #[test]
    fn validation_errors_map_to_invalid() {
        let e = anyhow::Error::from(Invalid("target name must not be empty".into()));
        assert_eq!(
            CmdError::from(e),
            CmdError::invalid("target name must not be empty")
        );
    }

    #[test]
    fn missing_target_maps_to_not_found() {
        let e = anyhow::Error::from(NotFound("no target 4".into()));
        assert_eq!(CmdError::from(e), CmdError::not_found("no target 4"));
    }

    #[test]
    fn anything_else_maps_to_failed_with_the_full_chain() {
        let e = Err::<(), _>(anyhow::anyhow!("401 Unauthorized"))
            .context("fetching /keys.json")
            .unwrap_err();
        let c = CmdError::from(e);
        assert_eq!(c.code, ErrorCode::Failed);
        assert_eq!(c.message, "fetching /keys.json: 401 Unauthorized");
    }

    #[test]
    fn locked_and_serialization_use_camel_case_codes() {
        assert_eq!(
            serde_json::to_value(CmdError::locked()).unwrap(),
            json!({"code": "locked", "message": "Unlock Waystone first."})
        );
        assert_eq!(
            serde_json::to_value(CmdError::new(ErrorCode::PassphraseRequired, "p")).unwrap()["code"],
            "passphraseRequired"
        );
        assert_eq!(
            serde_json::to_value(CmdError::not_found("x")).unwrap()["code"],
            "notFound"
        );
    }
}
