use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::adapters::Adapter;
use crate::model::*;
use crate::title_index::is_title_id;

pub const ADAPTER_ID: &str = "lichii";
pub const SAVE_ROOT: &str = "nand/user/save";
pub const PROFILES_PATH: &str = "nand/system/save/8000000000000010/su/avators/profiles.dat";
pub const SIZE_FILE: &str = ".yuzu_save_size";
/// The name of Lichii's dirs under the XDG base dirs and `%APPDATA%` (`EDEN_DIR` in Lichii's
/// `fs_paths.h`).
pub const DATA_DIR_NAME: &str = "lichii";

/// The legacy layout's dir under `SAVE_ROOT`, itself 16 hex digits like a title id.
pub const LEGACY_ROOT: &str = "0000000000000000";
const DEVICE_USER: &str = "00000000000000000000000000000000";
const SLOT_MAIN: &str = "main";
const SLOT_DEVICE: &str = "device";
pub const SLOTS: [&str; 2] = [SLOT_MAIN, SLOT_DEVICE];
const PROFILES_OFFSET: usize = 0x10;
const PROFILE_SIZE: usize = 0xC8;
const MAX_PROFILES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LichiiProfile {
    pub uuid: [u8; 16],
    pub username: String,
}

impl LichiiProfile {
    pub fn legacy_dir(&self) -> String {
        let half = |r: core::ops::Range<usize>| {
            let mut b = [0u8; 8];
            b.copy_from_slice(&self.uuid[r]);
            u64::from_le_bytes(b)
        };
        format!("{:016X}{:016X}", half(8..16), half(0..8))
    }

    pub fn raw_id(&self) -> String {
        hex::encode(self.uuid)
    }
}

pub fn parse_profiles(bytes: &[u8]) -> Vec<LichiiProfile> {
    if bytes.len() < PROFILES_OFFSET + MAX_PROFILES * PROFILE_SIZE {
        return Vec::new();
    }
    (0..MAX_PROFILES)
        .filter_map(|i| {
            let user = &bytes[PROFILES_OFFSET + i * PROFILE_SIZE..][..PROFILE_SIZE];
            let mut uuid = [0u8; 16];
            uuid.copy_from_slice(&user[..0x10]);
            if uuid.iter().all(|&b| b == 0) {
                return None;
            }
            let name = &user[0x28..0x48];
            let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            Some(LichiiProfile {
                uuid,
                username: String::from_utf8_lossy(&name[..len]).into_owned(),
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    Legacy,
    Future,
}

struct Located<'a> {
    title_id: String,
    slot: &'static str,
    layout: Layout,
    rel: &'a str,
}

/// `TID & ~0xFF`: the title dir of an account save in the future layout.
fn account_dir_title_id(title_id: &str) -> Option<String> {
    let id = u64::from_str_radix(title_id, 16).ok()?;
    Some(format!("{:016X}", id & !0xFF))
}

fn future_keys<'l, 'a: 'l>(
    located: impl IntoIterator<Item = &'l Located<'a>>,
) -> BTreeSet<(String, &'static str)> {
    located
        .into_iter()
        .filter(|l| l.layout == Layout::Future)
        .map(|l| (l.title_id.clone(), l.slot))
        .collect()
}

/// The `lichii` save of `title_id`'s `slot`, keyed by its game name like the console's saves.
pub fn title_save(
    title_id: &str,
    name: &str,
    slot: &str,
    files: Vec<(String, Vec<u8>)>,
) -> NormalizedSave {
    let key = normalize_game_name(name);
    NormalizedSave {
        id: SaveId {
            source: ADAPTER_ID.into(),
            system: SystemId::Switch,
            game: GameRef {
                key: key.clone(),
                display_name: name.into(),
                confidence: Confidence::Strong,
                title_id: Some(title_id.into()),
                serial: None,
                rom_crc: None,
            },
            slot: slot.into(),
            kind: SaveKind::Native,
        },
        group_key: build_group_key(SystemId::Switch, &key, slot),
        portable: true,
        mtime: String::new(),
        files,
    }
}

pub struct LichiiAdapter {
    profile_legacy: String,
    profile_raw: String,
    titles: BTreeMap<String, String>,
    future: BTreeSet<(String, &'static str)>,
}

impl LichiiAdapter {
    /// `existing`: the paths already under `SAVE_ROOT`; they pick the layout `save_dir_rel` uses.
    pub fn new<'p>(
        profile: LichiiProfile,
        titles: BTreeMap<String, String>,
        existing: impl IntoIterator<Item = &'p str>,
    ) -> Self {
        let mut adapter = Self {
            profile_legacy: profile.legacy_dir(),
            profile_raw: profile.raw_id(),
            titles: titles
                .into_iter()
                .map(|(tid, name)| (tid.to_ascii_uppercase(), name))
                .collect(),
            future: BTreeSet::new(),
        };
        let located: Vec<Located> = existing
            .into_iter()
            .filter_map(|path| adapter.locate(path))
            .collect();
        adapter.future = future_keys(&located);
        adapter
    }

    fn locate<'a>(&self, path: &'a str) -> Option<Located<'a>> {
        let (head, rest) = path.split_once('/')?;
        let (slot, layout, tid, rel) = match head {
            LEGACY_ROOT => {
                let (user, rest) = rest.split_once('/')?;
                let slot = if user == DEVICE_USER {
                    SLOT_DEVICE
                } else if user.eq_ignore_ascii_case(&self.profile_legacy) {
                    SLOT_MAIN
                } else {
                    return None;
                };
                let (tid, rel) = rest.split_once('/')?;
                (slot, Layout::Legacy, tid, rel)
            }
            "account" => {
                let (user, rest) = rest.split_once('/')?;
                if !user.eq_ignore_ascii_case(&self.profile_raw) {
                    return None;
                }
                let (tid, rest) = rest.split_once('/')?;
                (SLOT_MAIN, Layout::Future, tid, rest.strip_prefix("0/")?)
            }
            "device" => {
                let (tid, rest) = rest.split_once('/')?;
                (SLOT_DEVICE, Layout::Future, tid, rest.strip_prefix("0/")?)
            }
            _ => return None,
        };
        if !is_title_id(tid) || rel.is_empty() {
            return None;
        }
        Some(Located {
            title_id: tid.to_ascii_uppercase(),
            slot,
            layout,
            rel,
        })
    }

    /// `title_id` must already be uppercase; `None` for a slot other than `main` / `device`.
    fn future_key(title_id: &str, slot: &str) -> Option<(String, &'static str)> {
        match slot {
            SLOT_DEVICE => Some((title_id.to_string(), SLOT_DEVICE)),
            SLOT_MAIN => Some((account_dir_title_id(title_id)?, SLOT_MAIN)),
            _ => None,
        }
    }

    /// The save dir of `title_id`'s `slot` under `SAVE_ROOT`; `None` when `title_id` is not a
    /// 16-hex title id or `slot` is unknown, so neither ever becomes a path.
    pub fn save_dir_rel(&self, title_id: &str, slot: &str) -> Option<String> {
        if !is_title_id(title_id) {
            return None;
        }
        let tid = title_id.to_ascii_uppercase();
        let key = Self::future_key(&tid, slot)?;
        let future = self.future.contains(&key);
        Some(match (key.1, future) {
            (SLOT_DEVICE, true) => format!("device/{}/0", key.0),
            (SLOT_DEVICE, false) => format!("{LEGACY_ROOT}/{DEVICE_USER}/{tid}"),
            (_, true) => format!("account/{}/{}/0", self.profile_raw, key.0),
            (_, false) => format!("{LEGACY_ROOT}/{}/{tid}", self.profile_legacy),
        })
    }

    pub fn unmapped_title_ids(&self, raw: &RawTree) -> Vec<String> {
        raw.files
            .iter()
            .filter_map(|f| self.locate(&f.path))
            .map(|l| l.title_id)
            .filter(|tid| !self.titles.contains_key(tid))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

impl Adapter for LichiiAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn systems(&self) -> &[SystemId] {
        &[SystemId::Switch]
    }

    fn normalize(&self, raw: &RawTree) -> Vec<NormalizedSave> {
        type SaveFiles = Vec<(String, Vec<u8>)>;
        let located: Vec<(Located, &RawFile)> = raw
            .files
            .iter()
            .filter_map(|f| self.locate(&f.path).map(|l| (l, f)))
            .collect();
        let future = future_keys(located.iter().map(|(l, _)| l));

        let mut groups: BTreeMap<(String, &'static str), SaveFiles> = BTreeMap::new();
        for (l, file) in located {
            if l.rel == SIZE_FILE {
                continue;
            }
            if l.layout == Layout::Legacy
                && Self::future_key(&l.title_id, l.slot).is_some_and(|k| future.contains(&k))
            {
                continue;
            }
            groups
                .entry((l.title_id, l.slot))
                .or_default()
                .push((l.rel.to_string(), file.content.clone()));
        }

        let mut saves: Vec<NormalizedSave> = groups
            .into_iter()
            .filter_map(|((title_id, slot), mut files)| {
                let name = self.titles.get(&title_id)?;
                files.sort_by(|a, b| a.0.cmp(&b.0));
                Some(title_save(&title_id, name, slot, files))
            })
            .collect();
        saves.sort_by(|a, b| a.group_key.cmp(&b.group_key));
        saves
    }

    fn to_native(&self, save: &NormalizedSave) -> RawTree {
        let Some(dir) = save
            .id
            .game
            .title_id
            .as_deref()
            .and_then(|tid| self.save_dir_rel(tid, &save.id.slot))
        else {
            return RawTree { files: Vec::new() };
        };
        RawTree {
            files: save
                .files
                .iter()
                .map(|(rel, content)| RawFile {
                    path: format!("{dir}/{rel}"),
                    content: content.clone(),
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::jksv::JksvAdapter;

    const UUID: [u8; 16] = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ];
    const OTHER_UUID: [u8; 16] = [0x42; 16];
    const LEGACY: &str = "FFEEDDCCBBAA99887766554433221100";
    const RAW: &str = "00112233445566778899aabbccddeeff";
    const ZERO_USER: &str = "00000000000000000000000000000000";
    const SMO: &str = "0100000000010000";
    const ZELDA: &str = "01007EF00011E000";
    const UNKNOWN: &str = "0100000000099000";

    fn profile() -> LichiiProfile {
        LichiiProfile {
            uuid: UUID,
            username: "kevin".into(),
        }
    }

    fn titles() -> BTreeMap<String, String> {
        let mut t = BTreeMap::new();
        t.insert(SMO.to_string(), "Super Mario Odyssey".to_string());
        t.insert(ZELDA.to_ascii_lowercase(), "Zelda BOTW".to_string());
        t
    }

    fn file(path: &str, content: &[u8]) -> RawFile {
        RawFile {
            path: path.into(),
            content: content.to_vec(),
        }
    }

    fn profiles_dat(users: &[([u8; 16], &str)]) -> Vec<u8> {
        let mut buf = vec![0u8; 0x650];
        for (i, (uuid, name)) in users.iter().enumerate() {
            let base = 0x10 + i * 0xC8;
            buf[base..base + 0x10].copy_from_slice(uuid);
            buf[base + 0x10..base + 0x20].copy_from_slice(uuid);
            buf[base + 0x28..base + 0x28 + name.len()].copy_from_slice(name.as_bytes());
        }
        buf
    }

    fn mixed_tree() -> RawTree {
        RawTree {
            files: vec![
                file(&format!("0000000000000000/{LEGACY}/{SMO}/save.dat"), &[1]),
                file(
                    &format!("0000000000000000/{LEGACY}/{SMO}/{SIZE_FILE}"),
                    &[9],
                ),
                file(
                    &format!("0000000000000000/{ZERO_USER}/{SMO}/device.bin"),
                    &[2],
                ),
                file(&format!("account/{RAW}/{ZELDA}/0/game.sav"), &[3]),
                file(&format!("account/{RAW}/{ZELDA}/0/{SIZE_FILE}"), &[7]),
                file(&format!("0000000000000000/{LEGACY}/{UNKNOWN}/x.bin"), &[4]),
                file(
                    &format!("0000000000000000/42424242424242424242424242424242/{SMO}/o.bin"),
                    &[5],
                ),
                file(
                    &format!("account/42424242424242424242424242424242/{SMO}/0/o.bin"),
                    &[5],
                ),
                file(&format!("cache/0000000000000000/{SMO}/c.bin"), &[6]),
                file(&format!("0000000000000000/{LEGACY}/notatitle/x.bin"), &[6]),
            ],
        }
    }

    fn adapter_for(tree: &RawTree) -> LichiiAdapter {
        LichiiAdapter::new(
            profile(),
            titles(),
            tree.files.iter().map(|f| f.path.as_str()),
        )
    }

    #[test]
    fn parse_profiles_returns_used_slots_in_order() {
        let buf = profiles_dat(&[(UUID, "kevin"), (OTHER_UUID, "guest")]);
        let profiles = parse_profiles(&buf);
        assert_eq!(
            profiles,
            vec![
                LichiiProfile {
                    uuid: UUID,
                    username: "kevin".into()
                },
                LichiiProfile {
                    uuid: OTHER_UUID,
                    username: "guest".into()
                },
            ]
        );
    }

    #[test]
    fn parse_profiles_skips_empty_slots_between_users() {
        let mut buf = profiles_dat(&[(UUID, "kevin")]);
        let base = 0x10 + 3 * 0xC8;
        buf[base..base + 0x10].copy_from_slice(&OTHER_UUID);
        buf[base + 0x28..base + 0x2D].copy_from_slice(b"guest");
        let names: Vec<_> = parse_profiles(&buf)
            .into_iter()
            .map(|p| p.username)
            .collect();
        assert_eq!(names, vec!["kevin".to_string(), "guest".to_string()]);
    }

    #[test]
    fn parse_profiles_on_truncated_buffer_is_empty() {
        let buf = profiles_dat(&[(UUID, "kevin")]);
        assert!(parse_profiles(&buf[..0x64F]).is_empty());
    }

    #[test]
    fn profile_dir_names() {
        assert_eq!(profile().legacy_dir(), LEGACY);
        assert_eq!(profile().raw_id(), RAW);
    }

    #[test]
    fn adapter_identity() {
        let adapter = adapter_for(&RawTree { files: vec![] });
        assert_eq!(adapter.id(), "lichii");
        assert_eq!(adapter.systems(), &[SystemId::Switch]);
    }

    #[test]
    fn normalize_recognizes_this_profile_and_device_saves() {
        let tree = mixed_tree();
        let saves = adapter_for(&tree).normalize(&tree);
        let keys: Vec<_> = saves.iter().map(|s| s.group_key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "switch/supermarioodyssey/device",
                "switch/supermarioodyssey/main",
                "switch/zeldabotw/main",
            ]
        );
        let main = &saves[1];
        assert_eq!(main.files, vec![("save.dat".to_string(), vec![1])]);
        assert_eq!(saves[0].files, vec![("device.bin".to_string(), vec![2])]);
        assert_eq!(saves[2].files, vec![("game.sav".to_string(), vec![3])]);
    }

    #[test]
    fn normalize_keeps_size_file_below_save_root() {
        let tree = RawTree {
            files: vec![file(
                &format!("0000000000000000/{LEGACY}/{SMO}/sub/{SIZE_FILE}"),
                &[8],
            )],
        };
        let saves = adapter_for(&tree).normalize(&tree);
        assert_eq!(saves.len(), 1);
        assert_eq!(saves[0].files[0].0, format!("sub/{SIZE_FILE}"));
    }

    #[test]
    fn normalize_fills_save_identity() {
        let tree = mixed_tree();
        let saves = adapter_for(&tree).normalize(&tree);
        let zelda = saves
            .iter()
            .find(|s| s.group_key.contains("zelda"))
            .unwrap();
        assert_eq!(zelda.id.source, "lichii");
        assert_eq!(zelda.id.system, SystemId::Switch);
        assert_eq!(zelda.id.slot, "main");
        assert_eq!(zelda.id.kind, SaveKind::Native);
        assert!(zelda.portable);
        assert_eq!(zelda.mtime, "");
        assert_eq!(
            zelda.id.game,
            GameRef {
                key: "zeldabotw".into(),
                display_name: "Zelda BOTW".into(),
                confidence: Confidence::Strong,
                title_id: Some(ZELDA.into()),
                serial: None,
                rom_crc: None,
            }
        );
    }

    #[test]
    fn group_key_matches_jksv_for_the_same_game_name() {
        let tree = mixed_tree();
        let saves = adapter_for(&tree).normalize(&tree);
        let jksv = JksvAdapter::new(SystemId::Switch).normalize(&RawTree {
            files: vec![file("Super Mario Odyssey/main/x", &[0])],
        });
        assert_eq!(jksv[0].group_key, "switch/supermarioodyssey/main");
        assert!(saves.iter().any(|s| s.group_key == jksv[0].group_key));
    }

    #[test]
    fn unmapped_titles_are_listed_not_synced() {
        let tree = mixed_tree();
        let adapter = adapter_for(&tree);
        let saves = adapter.normalize(&tree);
        assert!(
            saves
                .iter()
                .all(|s| s.id.game.title_id.as_deref() != Some(UNKNOWN))
        );
        let mut twice = tree.clone();
        twice.files.push(file(
            &format!("0000000000000000/{ZERO_USER}/{UNKNOWN}/d.bin"),
            &[1],
        ));
        assert_eq!(
            adapter.unmapped_title_ids(&twice),
            vec![UNKNOWN.to_string()]
        );
    }

    #[test]
    fn future_layout_wins_over_legacy_for_the_same_save() {
        let tree = RawTree {
            files: vec![
                file(&format!("0000000000000000/{LEGACY}/{SMO}/old.dat"), &[1]),
                file(&format!("account/{RAW}/{SMO}/0/new.dat"), &[2]),
                file(
                    &format!("0000000000000000/{ZERO_USER}/{SMO}/dold.dat"),
                    &[3],
                ),
                file(&format!("device/{SMO}/0/dnew.dat"), &[4]),
            ],
        };
        let saves = adapter_for(&tree).normalize(&tree);
        assert_eq!(saves.len(), 2);
        assert_eq!(saves[0].files, vec![("dnew.dat".to_string(), vec![4])]);
        assert_eq!(saves[1].files, vec![("new.dat".to_string(), vec![2])]);
    }

    #[test]
    fn legacy_profile_dir_matches_case_insensitively() {
        let tree = RawTree {
            files: vec![file(
                &format!(
                    "0000000000000000/{}/{SMO}/save.dat",
                    LEGACY.to_ascii_lowercase()
                ),
                &[1],
            )],
        };
        let saves = adapter_for(&tree).normalize(&tree);
        assert_eq!(saves.len(), 1);
    }

    #[test]
    fn to_native_round_trips_legacy_layout() {
        let tree = RawTree {
            files: vec![
                file(&format!("0000000000000000/{LEGACY}/{SMO}/dir/b.bin"), &[2]),
                file(&format!("0000000000000000/{LEGACY}/{SMO}/save.dat"), &[1]),
            ],
        };
        let adapter = adapter_for(&tree);
        let saves = adapter.normalize(&tree);
        let native = adapter.to_native(&saves[0]);
        assert_eq!(native, tree);
    }

    #[test]
    fn to_native_round_trips_future_layout() {
        let tree = RawTree {
            files: vec![
                file(&format!("account/{RAW}/{ZELDA}/0/game.sav"), &[3]),
                file(&format!("device/{ZELDA}/0/sys.bin"), &[4]),
            ],
        };
        let adapter = adapter_for(&tree);
        let saves = adapter.normalize(&tree);
        let mut native: Vec<RawFile> = saves
            .iter()
            .flat_map(|s| adapter.to_native(s).files)
            .collect();
        native.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(native, tree.files);
    }

    #[test]
    fn to_native_without_title_id_is_empty() {
        let tree = mixed_tree();
        let adapter = adapter_for(&tree);
        let mut save = adapter.normalize(&tree).remove(0);
        save.id.game.title_id = None;
        assert!(adapter.to_native(&save).files.is_empty());
    }

    #[test]
    fn to_native_with_unknown_slot_is_empty() {
        let tree = mixed_tree();
        let adapter = adapter_for(&tree);
        let mut save = adapter.normalize(&tree).remove(0);
        save.id.slot = "slot1".into();
        assert!(adapter.to_native(&save).files.is_empty());
    }

    #[test]
    fn save_dir_rel_uses_legacy_for_unseen_titles() {
        let tree = mixed_tree();
        let adapter = adapter_for(&tree);
        assert_eq!(
            adapter.save_dir_rel(UNKNOWN, "main"),
            Some(format!("0000000000000000/{LEGACY}/{UNKNOWN}"))
        );
        assert_eq!(
            adapter.save_dir_rel(UNKNOWN, "device"),
            Some(format!("0000000000000000/{ZERO_USER}/{UNKNOWN}"))
        );
        assert_eq!(
            adapter.save_dir_rel(&ZELDA.to_ascii_lowercase(), "main"),
            Some(format!("account/{RAW}/{ZELDA}/0"))
        );
        assert_eq!(
            adapter.save_dir_rel(ZELDA, "device"),
            Some(format!("0000000000000000/{ZERO_USER}/{ZELDA}"))
        );
    }

    #[test]
    fn save_dir_rel_rejects_a_malformed_title_id_or_slot() {
        let adapter = adapter_for(&mixed_tree());
        assert_eq!(adapter.save_dir_rel("../../../../etc", "main"), None);
        assert_eq!(adapter.save_dir_rel("+100000000010000", "main"), None);
        assert_eq!(adapter.save_dir_rel(SMO, "slot1"), None);
    }

    #[test]
    fn account_profile_dir_matches_case_insensitively() {
        let tree = RawTree {
            files: vec![file(
                &format!("account/{}/{ZELDA}/0/game.sav", RAW.to_ascii_uppercase()),
                &[3],
            )],
        };
        let saves = adapter_for(&tree).normalize(&tree);
        assert_eq!(saves.len(), 1);
        assert_eq!(saves[0].group_key, "switch/zeldabotw/main");
    }
}
