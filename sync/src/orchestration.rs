use crate::{Result, SyncError, WebDav};
use waystone_core::conflict::{ConflictPolicy, ConflictWinner, DeviceHead, SyncDecision};
use waystone_core::model::NormalizedSave;
use waystone_core::packaging;
use waystone_core::path::path_segment;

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

pub fn remote_path(save: &NormalizedSave) -> String {
    let sys_seg = path_segment(save.id.system.as_str());
    let game_seg = path_segment(&save.id.game.key);
    let slot_seg = path_segment(&save.id.slot);
    format!("{}/{}/{}", sys_seg, game_seg, slot_seg)
}

fn blob_path(base_path: &str, hash: &str) -> String {
    format!("{base_path}/blobs/{hash}.zip")
}

pub fn href_last_segment(href: &str) -> &str {
    href.trim_end_matches('/').rsplit('/').next().unwrap_or("")
}

/// The `.json` entries a PROPFIND of the collection `dir` listed, as (file name, path relative to
/// the server URL like every other WebDav path). A real server answers with absolute hrefs that
/// repeat the server URL's own path (`/waystone/<dir>/x.json` for `http://host/waystone`), so an
/// href itself cannot be fetched relative to that URL; only its last segment is used.
pub fn json_children<'a>(
    dir: &'a str,
    hrefs: &'a [String],
) -> impl Iterator<Item = (&'a str, String)> + 'a {
    hrefs
        .iter()
        .map(|href| href_last_segment(href))
        .filter(|name| name.ends_with(".json"))
        .map(move |name| (name, format!("{dir}/{name}")))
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

pub(crate) fn encode_head(head: &DeviceHead) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec_pretty(head)?)
}

/// A head or history file parsed as a `DeviceHead`; `None` (logged, skipped by callers) when it
/// is not valid head JSON.
fn parse_head(path: &str, bytes: &[u8]) -> Option<DeviceHead> {
    serde_json::from_slice::<DeviceHead>(bytes)
        .inspect_err(|e| log::warn!("[sync] {path} is not a valid head ({e}); skipped"))
        .ok()
}

pub fn push_one(save: &NormalizedSave, device_id: &str, dav: &dyn WebDav) -> Result<PushOutcome> {
    let (entry, zip_bytes) = packaging::package(save);
    let base_path = remote_path(save);

    dav.mkdir_p(&format!("{}/blobs", base_path))?;
    dav.mkdir_p(&format!("{}/heads", base_path))?;
    dav.mkdir_p(&format!("{}/history", base_path))?;

    let blob_path = blob_path(&base_path, &entry.content.hash);
    let blob_existed = dav.exists(&blob_path)?;
    if !blob_existed {
        dav.put(&blob_path, zip_bytes)?;
    }

    let head = DeviceHead {
        device_id: device_id.to_string(),
        hash: entry.content.hash.clone(),
        mtime: mtime_or_now(&entry.mtime),
    };
    let head_json = encode_head(&head)?;
    let head_path = format!("{}/heads/{}.json", base_path, device_id);
    dav.put(&head_path, head_json.clone())?;

    let ts = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
    let history_path = format!("{}/history/{}-{}.json", base_path, ts, device_id);
    dav.put(&history_path, head_json)?;

    if blob_existed {
        Ok(PushOutcome::BlobExisted)
    } else {
        Ok(PushOutcome::Pushed)
    }
}

pub fn read_remote_heads(save: &NormalizedSave, dav: &dyn WebDav) -> Result<Vec<DeviceHead>> {
    let base_path = remote_path(save);
    let heads_path = format!("{}/heads", base_path);
    let hrefs = dav.propfind(&heads_path)?;

    let mut heads = Vec::new();
    for (_, path) in json_children(&heads_path, &hrefs) {
        let Some(bytes) = dav.get(&path)? else {
            continue;
        };
        let Some(head) = parse_head(&path, &bytes) else {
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

pub fn list_history(save: &NormalizedSave, dav: &dyn WebDav) -> Result<Vec<HistoryEntry>> {
    let base_path = remote_path(save);
    let history_path = format!("{}/history", base_path);
    let hrefs = dav.propfind(&history_path)?;

    let mut entries = Vec::new();
    for (filename, path) in json_children(&history_path, &hrefs) {
        let stem = filename.trim_end_matches(".json");
        // ts format "%Y%m%dT%H%M%SZ" has NO '-'; device_id (uuid) may -> split_once('-')
        let Some((ts, _dev)) = stem.split_once('-') else {
            continue;
        };

        let Some(bytes) = dav.get(&path)? else {
            continue;
        };
        let Some(head) = parse_head(&path, &bytes) else {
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

pub fn fetch_blob(save: &NormalizedSave, hash: &str, dav: &dyn WebDav) -> Result<Vec<u8>> {
    let blob_path = blob_path(&remote_path(save), hash);
    dav.get(&blob_path)?
        .ok_or(SyncError::BlobNotFound(blob_path))
}

pub fn pull_one(
    save: &NormalizedSave,
    device_id: &str,
    policy: ConflictPolicy,
    dav: &dyn WebDav,
) -> Result<PullOutcome> {
    let all_heads = read_remote_heads(save, dav)?;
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
            let zip_bytes = fetch_blob(save, &hash, dav)?;
            Some(packaging::unzip(&zip_bytes)?)
        }
        None => None,
    };

    Ok(PullOutcome { decision, files })
}
