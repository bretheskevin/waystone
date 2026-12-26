use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::crypto::{CryptoError, Vault};
use crate::model::SystemId;

pub const VERSION: u32 = 1;
const TITLES_DIR: &str = "_titles";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleIndex {
    pub version: u32,
    pub device_id: String,
    pub titles: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleConflict {
    pub title_id: String,
    pub kept: String,
    pub dropped: String,
    pub dropped_device: String,
}

#[derive(Debug)]
pub enum TitleIndexError {
    Crypto(CryptoError),
    Json(serde_json::Error),
    UnsupportedVersion(u32),
}

impl core::fmt::Display for TitleIndexError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Crypto(e) => write!(f, "title index crypto error: {e}"),
            Self::Json(e) => write!(f, "title index json error: {e}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported title index version {v}"),
        }
    }
}

impl core::error::Error for TitleIndexError {}

impl From<CryptoError> for TitleIndexError {
    fn from(e: CryptoError) -> Self {
        Self::Crypto(e)
    }
}

impl From<serde_json::Error> for TitleIndexError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

pub fn is_title_id(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn parse_title_lines(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let (tid, name) = line.split_once('\t')?;
            let tid = tid.trim();
            let name = name.trim();
            (is_title_id(tid) && !name.is_empty())
                .then(|| (tid.to_ascii_uppercase(), String::from(name)))
        })
        .collect()
}

pub fn encode(
    vault: &Vault,
    device_id: &str,
    titles: &BTreeMap<String, String>,
) -> Result<Vec<u8>, TitleIndexError> {
    let index = TitleIndex {
        version: VERSION,
        device_id: String::from(device_id),
        titles: titles.clone(),
    };
    let json = serde_json::to_vec(&index)?;
    Ok(vault.encrypt_titles(&json)?)
}

pub fn decode(vault: &Vault, bytes: &[u8]) -> Result<TitleIndex, TitleIndexError> {
    let json = vault.decrypt_titles(bytes)?;
    let index: TitleIndex = serde_json::from_slice(&json)?;
    if index.version != VERSION {
        return Err(TitleIndexError::UnsupportedVersion(index.version));
    }
    Ok(index)
}

pub fn index_dir(vault: &Vault, system: SystemId) -> String {
    format!(
        "{}/{}",
        vault.path_segment(system.as_str()),
        vault.path_segment(TITLES_DIR)
    )
}

pub fn index_path(vault: &Vault, system: SystemId, device_id: &str) -> String {
    format!("{}/{}.json", index_dir(vault, system), device_id)
}

pub fn merge(mut indexes: Vec<TitleIndex>) -> (BTreeMap<String, String>, Vec<TitleConflict>) {
    indexes.sort_by(|a, b| a.device_id.cmp(&b.device_id));
    let mut titles: BTreeMap<String, String> = BTreeMap::new();
    let mut conflicts = Vec::new();
    for index in indexes {
        for (tid, name) in index.titles {
            match titles.get(&tid) {
                None => {
                    titles.insert(tid, name);
                }
                Some(kept) if *kept == name => {}
                Some(kept) => conflicts.push(TitleConflict {
                    title_id: tid.clone(),
                    kept: kept.clone(),
                    dropped: name,
                    dropped_device: index.device_id.clone(),
                }),
            }
        }
    }
    (titles, conflicts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    fn sample_titles() -> BTreeMap<String, String> {
        let mut t = BTreeMap::new();
        t.insert(
            "0100000000010000".to_string(),
            "Super Mario Odyssey".to_string(),
        );
        t.insert("01006A800016E000".to_string(), "Smash".to_string());
        t
    }

    fn encrypted_vault() -> Vault {
        Vault::from_mdk([7u8; 32])
    }

    #[test]
    fn parse_title_lines_keeps_valid_lines_only() {
        let text = "0100000000010000\tSuper Mario Odyssey\nzz\tx\n01006a800016e000\t  Smash  \n0100000000020000\t\n";
        let titles = parse_title_lines(text);
        assert_eq!(titles.len(), 2);
        assert_eq!(titles["0100000000010000"], "Super Mario Odyssey");
        assert_eq!(titles["01006A800016E000"], "Smash");
    }

    #[test]
    fn encode_decode_round_trips_in_plain_vault() {
        let vault = Vault::plain();
        let bytes = encode(&vault, "dev1", &sample_titles()).unwrap();
        let index = decode(&vault, &bytes).unwrap();
        assert_eq!(
            index,
            TitleIndex {
                version: 1,
                device_id: "dev1".into(),
                titles: sample_titles(),
            }
        );
    }

    #[test]
    fn plain_body_is_the_documented_json() {
        let bytes = encode(&Vault::plain(), "dev1", &sample_titles()).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["device_id"], "dev1");
        assert_eq!(value["titles"]["01006A800016E000"], "Smash");
    }

    #[test]
    fn encode_decode_round_trips_in_encrypted_vault() {
        let vault = encrypted_vault();
        let bytes = encode(&vault, "dev1", &sample_titles()).unwrap();
        let plain = encode(&Vault::plain(), "dev1", &sample_titles()).unwrap();
        assert_ne!(bytes, plain);
        let index = decode(&vault, &bytes).unwrap();
        assert_eq!(index.titles, sample_titles());
        assert_eq!(index.device_id, "dev1");
    }

    #[test]
    fn decode_with_another_vault_fails() {
        let bytes = encode(&encrypted_vault(), "dev1", &sample_titles()).unwrap();
        let other = Vault::from_mdk([9u8; 32]);
        assert!(matches!(
            decode(&other, &bytes),
            Err(TitleIndexError::Crypto(_))
        ));
    }

    #[test]
    fn decode_rejects_unknown_version() {
        let body = br#"{"version":2,"device_id":"dev1","titles":{}}"#;
        assert!(matches!(
            decode(&Vault::plain(), body),
            Err(TitleIndexError::UnsupportedVersion(2))
        ));
    }

    #[test]
    fn index_paths_in_plain_vault() {
        let plain = Vault::plain();
        assert_eq!(index_dir(&plain, SystemId::Switch), "switch/_titles");
        assert_eq!(
            index_path(&plain, SystemId::Switch, "dev1"),
            "switch/_titles/dev1.json"
        );
    }

    #[test]
    fn index_paths_in_encrypted_vault_hide_names() {
        let vault = encrypted_vault();
        let path = index_path(&vault, SystemId::Switch, "dev1");
        assert!(!path.contains("switch"));
        assert!(!path.contains("_titles"));
        assert!(path.ends_with("/dev1.json"));
        assert!(path.starts_with(&index_dir(&vault, SystemId::Switch)));
    }

    fn index(device: &str, pairs: &[(&str, &str)]) -> TitleIndex {
        TitleIndex {
            version: 1,
            device_id: device.into(),
            titles: pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn merge_keeps_first_device_in_id_order_and_reports_conflict() {
        let (titles, conflicts) = merge(vec![
            index(
                "b",
                &[
                    ("0100000000010000", "Mario B"),
                    ("0100000000020000", "Zelda"),
                ],
            ),
            index("a", &[("0100000000010000", "Mario A")]),
        ]);
        assert_eq!(titles.len(), 2);
        assert_eq!(titles["0100000000010000"], "Mario A");
        assert_eq!(titles["0100000000020000"], "Zelda");
        assert_eq!(
            conflicts,
            vec![TitleConflict {
                title_id: "0100000000010000".into(),
                kept: "Mario A".into(),
                dropped: "Mario B".into(),
                dropped_device: "b".into(),
            }]
        );
    }

    #[test]
    fn merge_same_name_is_not_a_conflict() {
        let (titles, conflicts) = merge(vec![
            index("b", &[("0100000000010000", "Mario")]),
            index("a", &[("0100000000010000", "Mario")]),
        ]);
        assert_eq!(titles.len(), 1);
        assert!(conflicts.is_empty());
    }
}
