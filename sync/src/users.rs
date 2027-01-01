//! Users of a shared server: one folder `users/<slug>/` each, under the server root.
//! Every function takes a WebDav rooted at the server URL (not at a user's base URL).
use crate::orchestration::href_last_segment;
use crate::{Result, SyncError, WebDav};
use waystone_core::users::{USERS_DIR, User, user_dir, user_json, user_name_from_json, user_slug};

const USER_JSON: &str = "user.json";

fn user_json_path(slug: &str) -> String {
    format!("{}/{USER_JSON}", user_dir(slug))
}

/// Folder names a PROPFIND of `users` listed. Hrefs are absolute paths (`/<base path>/users/…`)
/// and a real server lists the collection itself too: it is the shortest href ending in `users`
/// that every other href lies under, so a user whose slug is `users` is still kept.
fn child_slugs(hrefs: &[String]) -> Vec<String> {
    let trimmed: Vec<&str> = hrefs.iter().map(|h| h.trim_end_matches('/')).collect();
    let collection = trimmed
        .iter()
        .copied()
        .filter(|h| href_last_segment(h) == USERS_DIR)
        .filter(|h| {
            trimmed
                .iter()
                .all(|o| o == h || o.strip_prefix(h).is_some_and(|r| r.starts_with('/')))
        })
        .min_by_key(|h| h.len());
    let mut slugs: Vec<String> = trimmed
        .iter()
        .copied()
        .filter(|h| Some(*h) != collection)
        .map(href_last_segment)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    slugs.sort();
    slugs.dedup();
    slugs
}

fn stored_name(root_dav: &dyn WebDav, slug: &str) -> Option<String> {
    match root_dav.get(&user_json_path(slug)) {
        Ok(Some(bytes)) => {
            let name = user_name_from_json(&bytes);
            if name.is_none() {
                log::warn!("[user] {slug}: {USER_JSON} is unreadable; using the slug as name");
            }
            name
        }
        Ok(None) => {
            log::warn!("[user] {slug}: no {USER_JSON}; using the slug as name");
            None
        }
        Err(e) => {
            log::warn!("[user] {slug}: GET {USER_JSON} failed ({e}); using the slug as name");
            None
        }
    }
}

/// Every user of the server, sorted by name (case-insensitive), then slug.
/// No `users` folder yet is an empty list; a PROPFIND failure is an error.
pub fn list_users(root_dav: &dyn WebDav) -> Result<Vec<User>> {
    log::info!("[user] listing users");
    let hrefs = root_dav.propfind(USERS_DIR).inspect_err(|e| {
        log::warn!("[user] PROPFIND {USERS_DIR} failed: {e}");
    })?;
    let mut users: Vec<User> = child_slugs(&hrefs)
        .into_iter()
        .map(|slug| {
            let name = stored_name(root_dav, &slug).unwrap_or_else(|| slug.clone());
            User { slug, name }
        })
        .collect();
    users.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.slug.cmp(&b.slug))
    });
    log::info!("[user] listed {} user(s)", users.len());
    Ok(users)
}

/// Creates the user called `name` (trimmed), or joins it when its folder already holds a
/// `user.json`: then the stored name is returned and nothing is written.
pub fn create_user(root_dav: &dyn WebDav, name: &str) -> Result<User> {
    let Some(slug) = user_slug(name) else {
        log::warn!("[user] create refused: blank name");
        return Err(SyncError::Invalid("user name must not be empty".into()));
    };
    let name = name.trim();
    log::info!("[user] create {name:?} (slug {slug})");
    ensure_user_space(root_dav, &slug)?;
    let path = user_json_path(&slug);
    let existing = root_dav.get(&path).inspect_err(|e| {
        log::warn!("[user] {slug}: GET {USER_JSON} failed: {e}");
    })?;
    if let Some(bytes) = existing {
        let stored = user_name_from_json(&bytes).unwrap_or_else(|| {
            log::warn!("[user] {slug}: {USER_JSON} is unreadable; keeping {name:?}");
            name.to_string()
        });
        log::info!("[user] {slug} already exists as {stored:?}; joined");
        return Ok(User { slug, name: stored });
    }
    root_dav.put(&path, user_json(name)).inspect_err(|e| {
        log::warn!("[user] {slug}: PUT {USER_JSON} failed: {e}");
    })?;
    log::info!("[user] created {slug} ({name:?})");
    Ok(User {
        slug,
        name: name.to_string(),
    })
}

/// Makes sure `users/<slug>` exists on the server (idempotent).
pub fn ensure_user_space(root_dav: &dyn WebDav, slug: &str) -> Result<()> {
    let dir = user_dir(slug);
    root_dav
        .mkdir_p(&dir)
        .inspect(|()| log::info!("[user] space {dir} ready"))
        .inspect_err(|e| log::warn!("[user] MKCOL {dir} failed: {e}"))
}
