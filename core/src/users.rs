use crate::path::path_segment;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Server folder holding one sub-folder per user.
pub const USERS_DIR: &str = "users";

/// One person's save space on a shared server: the folder `users/<slug>/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub slug: String,
    pub name: String,
}

#[derive(Serialize)]
struct UserJsonOut<'a> {
    name: &'a str,
}

#[derive(Deserialize)]
struct UserJsonIn {
    name: String,
}

/// Folder name of the user called `name` (trimmed); `None` for a blank name.
/// Every device must agree on it (cross-device contract, like `path_segment`).
pub fn user_slug(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    Some(path_segment(name))
}

/// WebDAV base URL of a user's save space: `<server_url>/users/<slug>`, keeping any URL path.
pub fn user_base_url(server_url: &str, slug: &str) -> String {
    format!("{}/{}", server_url.trim_end_matches('/'), user_dir(slug))
}

/// Server path of a user's folder, relative to the server root.
pub fn user_dir(slug: &str) -> String {
    format!("{USERS_DIR}/{slug}")
}

/// Contents of `users/<slug>/user.json`: `{"name":"<trimmed name>"}`.
pub fn user_json(name: &str) -> Vec<u8> {
    serde_json::to_vec(&UserJsonOut { name: name.trim() }).unwrap_or_default()
}

/// Display name stored in a `user.json`; `None` when unreadable or blank.
pub fn user_name_from_json(bytes: &[u8]) -> Option<String> {
    let parsed: UserJsonIn = serde_json::from_slice(bytes).ok()?;
    let name = parsed.name.trim();
    (!name.is_empty()).then(|| String::from(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_keeps_safe_names() {
        assert_eq!(user_slug("kevin").as_deref(), Some("kevin"));
    }

    #[test]
    fn slug_hashes_unsafe_names() {
        assert_eq!(user_slug("Kévin").as_deref(), Some("K_vin-6db72668"));
    }

    #[test]
    fn slug_trims_the_name() {
        assert_eq!(user_slug("  Bob  ").as_deref(), Some("Bob"));
    }

    #[test]
    fn slug_of_blank_name_is_none() {
        assert_eq!(user_slug(""), None);
        assert_eq!(user_slug("   "), None);
    }

    #[test]
    fn base_url_appends_users_and_slug() {
        assert_eq!(user_base_url("https://h", "kevin"), "https://h/users/kevin");
        assert_eq!(
            user_base_url("https://h/", "kevin"),
            "https://h/users/kevin"
        );
    }

    #[test]
    fn base_url_keeps_a_url_path() {
        assert_eq!(
            user_base_url("https://h/dav", "kevin"),
            "https://h/dav/users/kevin"
        );
        assert_eq!(
            user_base_url("https://h/dav/", "kevin"),
            "https://h/dav/users/kevin"
        );
    }

    #[test]
    fn dir_is_under_users() {
        assert_eq!(user_dir("kevin"), "users/kevin");
    }

    #[test]
    fn json_round_trips_the_trimmed_name() {
        let bytes = user_json("  Kévin ");
        assert_eq!(bytes, r#"{"name":"Kévin"}"#.as_bytes());
        assert_eq!(user_name_from_json(&bytes).as_deref(), Some("Kévin"));
    }

    #[test]
    fn name_from_garbage_is_none() {
        for b in [
            &b"not json"[..],
            b"",
            b"{}",
            br#"{"name":""}"#,
            br#"{"name":"  "}"#,
            br#"{"name":3}"#,
            b"[]",
        ] {
            assert_eq!(user_name_from_json(b), None, "{:?}", b);
        }
    }
}
