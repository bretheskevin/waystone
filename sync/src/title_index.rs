use crate::orchestration::href_last_segment;
use crate::{Result, WebDav};
use std::collections::{BTreeMap, BTreeSet};
use waystone_core::crypto::Vault;
use waystone_core::model::SystemId;
use waystone_core::title_index::{TitleIndex, decode, index_dir, merge};

/// Merged title id -> game name map of every device index under `<system>/_titles`.
/// No index dir is an empty map; a PROPFIND failure is an error (callers keep their cache).
pub fn fetch_title_index(
    vault: &Vault,
    dav: &dyn WebDav,
    system: SystemId,
) -> Result<BTreeMap<String, String>> {
    let dir = index_dir(vault, system);
    let sys = system.as_str();
    let hrefs = dav.propfind(&dir).inspect_err(|e| {
        log::warn!("[titles] PROPFIND {sys} index dir failed: {e}");
    })?;
    let names: BTreeSet<String> = hrefs
        .iter()
        .map(|h| href_last_segment(h).to_string())
        .filter(|n| n.ends_with(".json"))
        .collect();
    if names.is_empty() {
        log::info!("[titles] no {sys} title index on the server yet");
        return Ok(BTreeMap::new());
    }
    let mut indexes: Vec<TitleIndex> = Vec::new();
    for name in &names {
        let path = format!("{dir}/{name}");
        let bytes = match dav.get(&path) {
            Ok(Some(b)) => b,
            Ok(None) => {
                log::warn!("[titles] index {name} listed but missing; skipped");
                continue;
            }
            Err(e) => {
                log::warn!("[titles] GET index {name} failed: {e}; skipped");
                continue;
            }
        };
        match decode(vault, &bytes) {
            Ok(index) => {
                log::info!(
                    "[titles] index {name}: {} title(s) from device {}",
                    index.titles.len(),
                    index.device_id
                );
                indexes.push(index);
            }
            Err(e) => log::warn!("[titles] index {name} unreadable: {e}; skipped"),
        }
    }
    let devices = indexes.len();
    let (titles, conflicts) = merge(indexes);
    for c in &conflicts {
        log::warn!(
            "[titles] {}: kept '{}', dropped '{}' from device {}",
            c.title_id,
            c.kept,
            c.dropped,
            c.dropped_device
        );
    }
    log::info!(
        "[titles] index: {} title(s) from {devices} device(s)",
        titles.len()
    );
    Ok(titles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::MemoryDav;
    use waystone_core::title_index::{encode, index_dir, index_path};

    fn titles(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn publish(vault: &Vault, dav: &MemoryDav, device: &str, pairs: &[(&str, &str)]) {
        let body = encode(vault, device, &titles(pairs)).unwrap();
        dav.put(&index_path(vault, SystemId::Switch, device), body)
            .unwrap();
    }

    #[test]
    fn merges_every_device_index_of_an_encrypted_vault() {
        let vault = Vault::from_mdk([3u8; 32]);
        let dav = MemoryDav::new();
        publish(&vault, &dav, "dev-a", &[("0100000000010000", "Mario")]);
        publish(
            &vault,
            &dav,
            "dev-b",
            &[
                ("0100000000010000", "Mario B"),
                ("01007EF00011E000", "Zelda"),
            ],
        );
        let map = fetch_title_index(&vault, &dav, SystemId::Switch).unwrap();
        assert_eq!(
            map,
            titles(&[("0100000000010000", "Mario"), ("01007EF00011E000", "Zelda")])
        );
    }

    #[test]
    fn a_corrupt_index_file_is_skipped() {
        let vault = Vault::plain();
        let dav = MemoryDav::new();
        publish(&vault, &dav, "dev-a", &[("0100000000010000", "Mario")]);
        dav.put(
            &format!("{}/broken.json", index_dir(&vault, SystemId::Switch)),
            b"not json".to_vec(),
        )
        .unwrap();
        dav.put(
            &format!("{}/notes.txt", index_dir(&vault, SystemId::Switch)),
            b"ignored".to_vec(),
        )
        .unwrap();
        let map = fetch_title_index(&vault, &dav, SystemId::Switch).unwrap();
        assert_eq!(map, titles(&[("0100000000010000", "Mario")]));
    }

    #[test]
    fn no_titles_dir_is_an_empty_map() {
        let dav = MemoryDav::new();
        dav.put("switch/mario/main/heads/dev.json", b"{}".to_vec())
            .unwrap();
        let map = fetch_title_index(&Vault::plain(), &dav, SystemId::Switch).unwrap();
        assert!(map.is_empty());
    }
}
