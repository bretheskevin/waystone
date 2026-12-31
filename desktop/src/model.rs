//! Serializable views the GUI renders (camelCase JSON); built by `crate::actions`.

use crate::config::{KNOWN_ADAPTERS, SyncTarget};
use crate::helpers;
use crate::presets::PRESETS;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use waystone_core::folder_detect;
use waystone_core::model::SystemId;

/// Sync state of one save or target, as `{"kind": ..., "message"?: ...}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum TargetStatus {
    InSync,
    Ahead,
    Behind,
    Conflict,
    Error(String),
}

/// One save of a target; `remote_*` come from the newest head on the server, and
/// `remote_device` is None when that head is this device's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveRow {
    pub target_id: usize,
    pub group_key: String,
    pub name: String,
    pub slot: String,
    pub system: String,
    pub status: TargetStatus,
    pub remote_only: bool,
    pub local_mtime: Option<String>,
    pub remote_mtime: Option<String>,
    pub remote_device: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadInfo {
    pub hash: String,
    pub mtime: String,
    pub device_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictEntry {
    pub target_id: usize,
    pub label: String,
    pub save_key: String,
    pub local: HeadInfo,
    pub remote: HeadInfo,
    pub remote_hash: String,
    /// Newest head mtime; becomes this device's base mtime after keep-remote.
    pub head_mtime: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryView {
    pub target_id: usize,
    pub save_key: String,
    pub label: String,
    pub timestamp: String,
    pub device_id: String,
    pub hash: String,
    pub mtime: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotView {
    pub target_id: usize,
    pub save_key: String,
    pub label: String,
    pub timestamp: String,
    pub file_count: usize,
    pub total_bytes: u64,
}

/// Rows + conflicts of one target scan; `error` is set (and rows empty) when the scan failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetScan {
    pub target_id: usize,
    pub rows: Vec<SaveRow>,
    pub conflicts: Vec<ConflictEntry>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterInfo {
    pub id: String,
    pub label: String,
    pub needs_system: bool,
    pub fixed_system: Option<String>,
    /// The form offers the emulator presets (`presets::PRESETS`) for this adapter.
    pub uses_presets: bool,
    /// Plausible systems of this adapter, best guess first; empty for ROM-keyed adapters.
    pub systems: Vec<String>,
}

/// What a chosen source folder holds, as `{"kind": ...}` (`detect::detect_folder_layout`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FolderLayout {
    /// `systems`: plausible systems, best guess first; one = settled, empty = ROM-keyed adapter.
    Detected {
        adapter: String,
        systems: Vec<String>,
        saves_beside_roms: bool,
    },
    Empty,
    /// No such path, or not a directory.
    Missing,
    /// The folder itself could not be listed.
    Unreadable {
        error: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetInfo {
    pub id: String,
    pub label: String,
    pub needs_save_dir: bool,
}

/// What the "add source" form offers: adapters and emulator presets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCatalog {
    pub adapters: Vec<AdapterInfo>,
    pub presets: Vec<PresetInfo>,
}

/// A source's editable fields: what the source form sends, and what a detected emulator
/// proposes to pre-fill it (`path` `""` when no ROM folder was found).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetInput {
    pub name: String,
    pub path: String,
    pub adapter: String,
    pub system: String,
    pub preset: Option<String>,
    pub save_dir: Option<String>,
    /// `lichii` only: the profile synced (raw uuid hex); None = the first used slot.
    #[serde(default)]
    pub profile: Option<String>,
}

/// A Lichii profile of `profiles.dat`, offered by the source form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LichiiProfileView {
    /// Raw uuid hex (lowercase), what `TargetInput.profile` takes.
    pub id: String,
    pub name: String,
}

/// The target `input` describes; an edit keeps the per-target data the form does not show
/// (`titles`).
/// ROM-keyed adapters have no system (the form sends ""); an adapter tied to one system gets it.
pub fn target_from_input(input: TargetInput, existing: Option<&SyncTarget>) -> SyncTarget {
    let profile = if input.adapter == waystone_core::adapters::lichii::ADAPTER_ID {
        helpers::non_empty(input.profile)
    } else {
        None
    };
    let system = if helpers::is_rom_keyed(&input.adapter) {
        String::new()
    } else if let Some(fixed) = helpers::fixed_system(&input.adapter) {
        fixed.to_string()
    } else {
        input.system
    };
    SyncTarget {
        name: input.name.trim().to_string(),
        path: PathBuf::from(input.path),
        adapter: input.adapter,
        system,
        save_dir: helpers::non_empty(input.save_dir).map(PathBuf::from),
        preset: helpers::non_empty(input.preset),
        titles: existing.map(|t| t.titles.clone()).unwrap_or_default(),
        profile,
    }
}

/// An emulator found on this PC (`crate::detect`), offered as a source to confirm or edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedSource {
    pub emulator: String,
    pub emulator_label: String,
    pub origin: String,
    pub origin_label: String,
    /// The config file or data dir it was read from.
    pub config_path: Option<String>,
    pub target: TargetInput,
    /// Existing ROM folder suggestions, best first.
    pub rom_folders: Vec<String>,
    /// None when it cannot be counted (no folder yet, or an unreadable one).
    pub save_count: Option<usize>,
    pub already_added: bool,
    pub notes: Vec<String>,
}

/// Human label of an adapter id; an adapter without one shows its id.
pub fn adapter_label(id: &str) -> &str {
    match id {
        "jksv" => "JKSV (Switch)",
        "mgba" => "mGBA",
        "rom_keyed" => "ROM folder",
        "twilight" => "TWiLight Menu++",
        "checkpoint" => "Checkpoint (3DS)",
        "lichii" => "Lichii (Switch emulator)",
        other => other,
    }
}

/// `systems` by the names the config and the UI use.
pub fn system_names(systems: &[SystemId]) -> Vec<String> {
    systems.iter().map(|s| s.as_str().to_string()).collect()
}

pub fn source_catalog() -> SourceCatalog {
    SourceCatalog {
        adapters: KNOWN_ADAPTERS
            .iter()
            .map(|&id| AdapterInfo {
                id: id.to_string(),
                label: adapter_label(id).to_string(),
                needs_system: !helpers::is_rom_keyed(id),
                fixed_system: helpers::fixed_system(id).map(str::to_string),
                uses_presets: helpers::uses_presets(id),
                systems: system_names(&folder_detect::adapter_systems(id)),
            })
            .collect(),
        presets: PRESETS
            .iter()
            .map(|p| PresetInfo {
                id: p.id.to_string(),
                label: p.label.to_string(),
                needs_save_dir: p.needs_save_dir,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn target_status_serializes_as_kind_and_optional_message() {
        let v = |s: TargetStatus| serde_json::to_value(s).unwrap();
        assert_eq!(v(TargetStatus::Conflict), json!({"kind": "conflict"}));
        assert_eq!(v(TargetStatus::InSync), json!({"kind": "inSync"}));
        assert_eq!(v(TargetStatus::Behind), json!({"kind": "behind"}));
        assert_eq!(
            v(TargetStatus::Error("x".into())),
            json!({"kind": "error", "message": "x"})
        );
    }

    #[test]
    fn save_row_serializes_camel_case_with_null_options() {
        let row = SaveRow {
            target_id: 2,
            group_key: "gba/ZELDA/battery".into(),
            name: "Zelda".into(),
            slot: "battery".into(),
            system: "gba".into(),
            status: TargetStatus::Behind,
            remote_only: true,
            local_mtime: None,
            remote_mtime: Some("2026-01-01T00:00:00Z".into()),
            remote_device: Some("dev-b".into()),
        };
        assert_eq!(
            serde_json::to_value(row).unwrap(),
            json!({
                "targetId": 2,
                "groupKey": "gba/ZELDA/battery",
                "name": "Zelda",
                "slot": "battery",
                "system": "gba",
                "status": {"kind": "behind"},
                "remoteOnly": true,
                "localMtime": null,
                "remoteMtime": "2026-01-01T00:00:00Z",
                "remoteDevice": "dev-b"
            })
        );
    }

    #[test]
    fn conflict_entry_and_outcomes_serialize_camel_case() {
        let c = ConflictEntry {
            target_id: 0,
            label: "G (main)".into(),
            save_key: "switch/g/main".into(),
            local: HeadInfo {
                hash: "l".into(),
                mtime: "m1".into(),
                device_id: None,
            },
            remote: HeadInfo {
                hash: "r".into(),
                mtime: "m2".into(),
                device_id: Some("d".into()),
            },
            remote_hash: "r".into(),
            head_mtime: "m2".into(),
        };
        let v = serde_json::to_value(c).unwrap();
        assert_eq!(v["saveKey"], "switch/g/main");
        assert_eq!(v["local"]["deviceId"], serde_json::Value::Null);
        assert_eq!(v["remote"]["deviceId"], "d");
        assert_eq!(v["remoteHash"], "r");
        assert_eq!(v["headMtime"], "m2");
        assert!(v.get("queued").is_none());

        let s = TargetScan {
            target_id: 1,
            rows: vec![],
            conflicts: vec![],
            error: Some("boom".into()),
        };
        assert_eq!(
            serde_json::to_value(s).unwrap(),
            json!({"targetId": 1, "rows": [], "conflicts": [], "error": "boom"})
        );
    }

    #[test]
    fn history_and_snapshot_views_serialize_camel_case() {
        let h = HistoryView {
            target_id: 0,
            save_key: "k".into(),
            label: "l".into(),
            timestamp: "t".into(),
            device_id: "d".into(),
            hash: "h".into(),
            mtime: "m".into(),
        };
        let v = serde_json::to_value(h).unwrap();
        assert_eq!(v["deviceId"], "d");
        assert_eq!(v["saveKey"], "k");
        let s = SnapshotView {
            target_id: 0,
            save_key: "k".into(),
            label: "l".into(),
            timestamp: "t".into(),
            file_count: 3,
            total_bytes: 10,
        };
        let v = serde_json::to_value(s).unwrap();
        assert_eq!(v["fileCount"], 3);
        assert_eq!(v["totalBytes"], 10);
    }

    #[test]
    fn source_catalog_lists_every_known_adapter_and_preset() {
        let cat = source_catalog();
        let ids: Vec<&str> = cat.adapters.iter().map(|a| a.id.as_str()).collect();
        for known in crate::config::KNOWN_ADAPTERS {
            assert!(ids.contains(known), "missing adapter {known}");
        }
        let presets: Vec<&str> = cat.presets.iter().map(|p| p.id.as_str()).collect();
        for p in crate::presets::PRESETS {
            assert!(presets.contains(&p.id), "missing preset {}", p.id);
        }
    }

    #[test]
    fn source_catalog_flags_rom_keyed_and_lichii_adapters() {
        let cat = source_catalog();
        let get = |id: &str| cat.adapters.iter().find(|a| a.id == id).unwrap().clone();
        assert!(!get("rom_keyed").needs_system && !get("twilight").needs_system);
        assert!(get("jksv").needs_system);
        assert_eq!(get("lichii").fixed_system.as_deref(), Some("switch"));
        assert_eq!(get("lichii").label, "Lichii (Switch emulator)");
        assert_eq!(get("jksv").fixed_system, None);
        assert!(get("rom_keyed").uses_presets);
        assert!(!get("twilight").uses_presets && !get("jksv").uses_presets);
        assert_eq!(get("mgba").label, "mGBA");
        let v = serde_json::to_value(&cat).unwrap();
        assert_eq!(v["adapters"][0]["needsSystem"], true);
        assert!(v["adapters"][0].get("fixedSystem").is_some());
        assert_eq!(v["adapters"][0]["usesPresets"], false);
        assert!(v["presets"][0].get("needsSaveDir").is_some());
    }

    #[test]
    fn source_catalog_adapters_carry_their_plausible_systems() {
        let cat = source_catalog();
        let get = |id: &str| {
            cat.adapters
                .iter()
                .find(|a| a.id == id)
                .unwrap()
                .systems
                .clone()
        };
        assert_eq!(get("jksv"), ["switch"]);
        assert_eq!(get("checkpoint"), ["3ds", "switch"]);
        assert_eq!(get("mgba"), ["gba", "gbc", "gb"]);
        assert_eq!(get("lichii"), ["switch"]);
        assert!(get("rom_keyed").is_empty() && get("twilight").is_empty());
        let v = serde_json::to_value(&cat).unwrap();
        assert!(v["adapters"][0]["systems"].is_array());
    }

    #[test]
    fn folder_layout_serializes_tagged_camel_case() {
        let detected = FolderLayout::Detected {
            adapter: "rom_keyed".into(),
            systems: vec![],
            saves_beside_roms: true,
        };
        assert_eq!(
            serde_json::to_value(&detected).unwrap(),
            json!({"kind": "detected", "adapter": "rom_keyed", "systems": [], "savesBesideRoms": true})
        );
        assert_eq!(
            serde_json::to_value(FolderLayout::Empty).unwrap(),
            json!({"kind": "empty"})
        );
        assert_eq!(
            serde_json::to_value(FolderLayout::Missing).unwrap(),
            json!({"kind": "missing"})
        );
        assert_eq!(
            serde_json::to_value(FolderLayout::Unreadable {
                error: "denied".into()
            })
            .unwrap(),
            json!({"kind": "unreadable", "error": "denied"})
        );
    }

    #[test]
    fn detected_source_serializes_camel_case() {
        let d = DetectedSource {
            emulator: "retroarch".into(),
            emulator_label: "RetroArch".into(),
            origin: "config".into(),
            origin_label: "RetroArch's settings (retroarch.cfg)".into(),
            config_path: Some("/h/.config/retroarch/retroarch.cfg".into()),
            target: TargetInput {
                name: "RetroArch".into(),
                path: "/roms/gba".into(),
                adapter: "rom_keyed".into(),
                system: String::new(),
                preset: Some("retroarch".into()),
                save_dir: Some("/h/.config/retroarch/saves".into()),
                profile: None,
            },
            rom_folders: vec!["/roms/gba".into()],
            save_count: Some(1),
            already_added: false,
            notes: vec![],
        };
        assert_eq!(
            serde_json::to_value(d).unwrap(),
            json!({
                "emulator": "retroarch",
                "emulatorLabel": "RetroArch",
                "origin": "config",
                "originLabel": "RetroArch's settings (retroarch.cfg)",
                "configPath": "/h/.config/retroarch/retroarch.cfg",
                "target": {
                    "name": "RetroArch",
                    "path": "/roms/gba",
                    "adapter": "rom_keyed",
                    "system": "",
                    "preset": "retroarch",
                    "saveDir": "/h/.config/retroarch/saves",
                    "profile": null
                },
                "romFolders": ["/roms/gba"],
                "saveCount": 1,
                "alreadyAdded": false,
                "notes": []
            })
        );
    }

    #[test]
    fn unknown_adapter_label_falls_back_to_its_id() {
        assert_eq!(adapter_label("brand_new"), "brand_new");
        assert_eq!(adapter_label("checkpoint"), "Checkpoint (3DS)");
    }

    #[test]
    fn target_input_builds_a_target_and_keeps_titles_on_edit() {
        let input: TargetInput = serde_json::from_value(json!({
            "name": "Lichii", "path": "/l", "adapter": "lichii", "system": "switch",
            "preset": null, "saveDir": ""
        }))
        .unwrap();
        let fresh = target_from_input(input.clone(), None);
        assert_eq!(
            fresh,
            SyncTarget::plain("Lichii", std::path::Path::new("/l"), "lichii", "switch")
        );
        let mut old = fresh.clone();
        old.titles.insert("0100".into(), "Game".into());
        let edited = target_from_input(input, Some(&old));
        assert_eq!(edited.titles.get("0100").map(String::as_str), Some("Game"));

        let with_dir: TargetInput = serde_json::from_value(json!({
            "name": "R", "path": "/r", "adapter": "rom_keyed", "system": "",
            "preset": "retroarch", "saveDir": "/s"
        }))
        .unwrap();
        let t = target_from_input(with_dir, None);
        assert_eq!(t.save_dir.as_deref(), Some(std::path::Path::new("/s")));
        assert_eq!(t.preset.as_deref(), Some("retroarch"));
    }

    #[test]
    fn target_input_keeps_a_lichii_profile_and_drops_it_elsewhere() {
        let lichii: TargetInput = serde_json::from_value(json!({
            "name": "L", "path": "/l", "adapter": "lichii", "system": "switch",
            "preset": null, "saveDir": null, "profile": "00112233445566778899aabbccddeeff"
        }))
        .unwrap();
        assert_eq!(
            target_from_input(lichii, None).profile.as_deref(),
            Some("00112233445566778899aabbccddeeff")
        );
        let blank: TargetInput = serde_json::from_value(json!({
            "name": "L", "path": "/l", "adapter": "lichii", "system": "switch",
            "preset": null, "saveDir": null, "profile": ""
        }))
        .unwrap();
        assert_eq!(target_from_input(blank, None).profile, None);
        let other: TargetInput = serde_json::from_value(json!({
            "name": "J", "path": "/j", "adapter": "jksv", "system": "switch",
            "preset": null, "saveDir": null, "profile": "0011"
        }))
        .unwrap();
        assert_eq!(target_from_input(other, None).profile, None);
    }

    #[test]
    fn lichii_profile_view_serializes_camel_case() {
        let v = LichiiProfileView {
            id: "00ff".into(),
            name: "Kevin".into(),
        };
        assert_eq!(
            serde_json::to_value(v).unwrap(),
            json!({"id": "00ff", "name": "Kevin"})
        );
    }

    #[test]
    fn rom_keyed_adapters_ignore_the_submitted_system_and_validate() {
        for adapter in ["rom_keyed", "twilight"] {
            let input: TargetInput = serde_json::from_value(json!({
                "name": "Roms", "path": "/roms", "adapter": adapter, "system": "gba",
                "preset": null, "saveDir": null
            }))
            .unwrap();
            let t = target_from_input(input, None);
            assert_eq!(t.system, "", "{adapter}");
            crate::config::validate_sync_target(&t).unwrap();
        }
        let lichii: TargetInput = serde_json::from_value(json!({
            "name": "L", "path": "/l", "adapter": "lichii", "system": "",
            "preset": null, "saveDir": null
        }))
        .unwrap();
        let t = target_from_input(lichii, None);
        assert_eq!(t.system, "switch");
        crate::config::validate_sync_target(&t).unwrap();
    }
}
