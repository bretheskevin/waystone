use crate::{Result, SyncError, WebDav};
use waystone_core::conflict::{ConflictPolicy, ConflictWinner, DeviceHead, SyncDecision};
use waystone_core::crypto::Vault;
use waystone_core::model::NormalizedSave;
use waystone_core::packaging;

#[derive(Debug)]
pub enum PushOutcome {
    Pushed,
    BlobExisted,
}

#[derive(Debug)]
pub struct PullOutcome {
    pub decision: SyncDecision,
    pub files: Option<Vec<(String, Vec<u8>)>>,
}

pub fn remote_path(vault: &Vault, save: &NormalizedSave) -> String {
    let sys_seg = vault.path_segment(save.id.system.as_str());
    let game_seg = vault.path_segment(&save.id.game.key);
    let slot_seg = vault.path_segment(&save.id.slot);
    format!("{}/{}/{}", sys_seg, game_seg, slot_seg)
}

fn blob_path(vault: &Vault, base_path: &str, hash: &str) -> String {
    format!(
        "{}/blobs/{}.{}",
        base_path,
        vault.blob_name(hash),
        vault.blob_ext()
    )
}

pub fn href_last_segment(href: &str) -> &str {
    href.trim_end_matches('/').rsplit('/').next().unwrap_or("")
}

/// The path of the entry `href` names inside the PROPFIND'd collection `dir`, relative to the
/// server URL like every other WebDav path. A real server answers with absolute hrefs that repeat
/// the server URL's own path (`/waystone/<dir>/x.json` for `http://host/waystone`), so the href
/// itself cannot be fetched relative to that URL; only its last segment is used.
pub fn propfind_child(dir: &str, href: &str) -> String {
    format!("{dir}/{}", href_last_segment(href))
}

/// Save/head mtime form (`2026-01-01T00:00:00Z`), as console `rom_saves_mtime` writes it.
pub fn format_mtime(t: chrono::DateTime<chrono::Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// A head needs an mtime for newest-wins; an unknown one is stamped with the current UTC time.
pub(crate) fn mtime_or_now(mtime: &str) -> String {
    if mtime.is_empty() {
        format_mtime(chrono::Utc::now())
    } else {
        mtime.to_string()
    }
}

pub(crate) fn encode_head(vault: &Vault, head: &DeviceHead) -> Result<(Vec<u8>, Vec<u8>)> {
    let json = serde_json::to_vec_pretty(head)?;
    let encrypted = vault.encrypt_heads(&json)?;
    Ok((json, encrypted))
}

pub fn push_one(
    vault: &Vault,
    save: &NormalizedSave,
    device_id: &str,
    dav: &dyn WebDav,
) -> Result<PushOutcome> {
    let (entry, zip_bytes) = packaging::package(save);
    let encrypted = vault.encrypt_blob(&zip_bytes)?;
    let base_path = remote_path(vault, save);

    dav.mkdir_p(&format!("{}/blobs", base_path))?;
    dav.mkdir_p(&format!("{}/heads", base_path))?;
    dav.mkdir_p(&format!("{}/history", base_path))?;

    let blob_path = blob_path(vault, &base_path, &entry.content.hash);
    let blob_existed = dav.exists(&blob_path)?;
    if !blob_existed {
        dav.put(&blob_path, encrypted)?;
    }

    let head = DeviceHead {
        device_id: device_id.to_string(),
        hash: entry.content.hash.clone(),
        mtime: mtime_or_now(&entry.mtime),
    };
    let (head_json, encrypted_head) = encode_head(vault, &head)?;
    let head_path = format!("{}/heads/{}.json", base_path, device_id);
    dav.put(&head_path, encrypted_head)?;

    let ts = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
    let history_path = format!("{}/history/{}-{}.json", base_path, ts, device_id);
    let encrypted_history = vault.encrypt_heads(&head_json)?;
    dav.put(&history_path, encrypted_history)?;

    if blob_existed {
        Ok(PushOutcome::BlobExisted)
    } else {
        Ok(PushOutcome::Pushed)
    }
}

pub fn read_remote_heads(
    vault: &Vault,
    save: &NormalizedSave,
    dav: &dyn WebDav,
) -> Result<Vec<DeviceHead>> {
    let base_path = remote_path(vault, save);
    let heads_path = format!("{}/heads", base_path);
    let hrefs = dav.propfind(&heads_path)?;

    let mut heads = Vec::new();
    for href in hrefs {
        let filename = href_last_segment(&href);
        if filename.is_empty() || !filename.ends_with(".json") {
            continue;
        }
        let path = propfind_child(&heads_path, &href);
        let Some(encrypted) = dav.get(&path)? else {
            continue;
        };
        let Ok(json) = vault.decrypt_heads(&encrypted) else {
            continue;
        };
        let Ok(head) = serde_json::from_slice::<DeviceHead>(&json) else {
            continue;
        };
        heads.push(head);
    }
    Ok(heads)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub timestamp: String,
    pub device_id: String,
    pub hash: String,
    pub mtime: String,
}

pub fn list_history(
    vault: &Vault,
    save: &NormalizedSave,
    dav: &dyn WebDav,
) -> Result<Vec<HistoryEntry>> {
    let base_path = remote_path(vault, save);
    let history_path = format!("{}/history", base_path);
    let hrefs = dav.propfind(&history_path)?;

    let mut entries = Vec::new();
    for href in hrefs {
        let filename = href_last_segment(&href);
        if filename.is_empty() || !filename.ends_with(".json") {
            continue;
        }
        let stem = filename.trim_end_matches(".json");
        // ts format "%Y%m%dT%H%M%SZ" has NO '-'; device_id (uuid) may -> split_once('-')
        let Some((ts, _dev)) = stem.split_once('-') else {
            continue;
        };

        let path = propfind_child(&history_path, &href);
        let Some(encrypted) = dav.get(&path)? else {
            continue;
        };
        let Ok(json) = vault.decrypt_heads(&encrypted) else {
            continue;
        };
        let Ok(head) = serde_json::from_slice::<DeviceHead>(&json) else {
            continue;
        };

        entries.push(HistoryEntry {
            timestamp: ts.to_string(),
            device_id: head.device_id,
            hash: head.hash,
            mtime: head.mtime,
        });
    }
    entries.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    Ok(entries)
}

pub fn fetch_blob(
    vault: &Vault,
    save: &NormalizedSave,
    hash: &str,
    dav: &dyn WebDav,
) -> Result<Vec<u8>> {
    let blob_path = blob_path(vault, &remote_path(vault, save), hash);
    let encrypted = dav
        .get(&blob_path)?
        .ok_or(SyncError::BlobNotFound(blob_path))?;
    Ok(vault.decrypt_blob(&encrypted)?)
}

pub fn pull_one(
    vault: &Vault,
    save: &NormalizedSave,
    device_id: &str,
    policy: ConflictPolicy,
    dav: &dyn WebDav,
) -> Result<PullOutcome> {
    let all_heads = read_remote_heads(vault, save, dav)?;
    let (entry, _) = packaging::package(save);

    let decision = waystone_core::conflict::decide_pull(
        Some(&entry.content.hash),
        &entry.mtime,
        &all_heads,
        device_id,
        policy,
    );

    let pull_hash: Option<String> = match &decision {
        SyncDecision::Pull { head_hash } => Some(head_hash.clone()),
        SyncDecision::ConflictResolved {
            winner: ConflictWinner::Remote,
            ..
        } => waystone_core::conflict::fold_heads(&all_heads).map(|m| m.hash),
        _ => None,
    };

    let files = match pull_hash {
        Some(hash) => {
            let zip_bytes = fetch_blob(vault, save, &hash, dav)?;
            Some(packaging::unzip(&zip_bytes)?)
        }
        None => None,
    };

    Ok(PullOutcome { decision, files })
}
