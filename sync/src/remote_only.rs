use crate::WebDav;
use crate::orchestration::href_last_segment;
use std::collections::{BTreeMap, BTreeSet};
use waystone_core::adapters::lichii;
use waystone_core::crypto::Vault;
use waystone_core::model::{
    Confidence, GameRef, NormalizedSave, SaveId, SaveKind, SystemId, build_group_key,
    normalize_game_name,
};
use waystone_core::rom_systems::slot_names;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomRef {
    pub system: SystemId,
    pub rom_id: String,
    pub display_name: String,
}

fn remote_only_save(rom: &RomRef, slot: &str) -> NormalizedSave {
    NormalizedSave {
        id: SaveId {
            source: "rom_keyed".into(),
            system: rom.system,
            game: GameRef {
                key: rom.rom_id.clone(),
                display_name: rom.display_name.clone(),
                confidence: Confidence::Strong,
                title_id: None,
                serial: None,
                rom_crc: None,
            },
            slot: slot.into(),
            kind: SaveKind::Battery,
        },
        group_key: build_group_key(rom.system, &rom.rom_id, slot),
        portable: true,
        mtime: String::new(),
        files: Vec::new(),
    }
}

/// `(index into keys, slot)` of every slot the server holds for `keys[i]` that is not local.
fn missing_remote_slots(
    vault: &Vault,
    system: SystemId,
    keys: &[&str],
    slots: &[impl AsRef<str>],
    local_group_keys: &BTreeSet<String>,
    dav: &dyn WebDav,
    tag: &str,
) -> Vec<(usize, String)> {
    let sys_name = system.as_str();
    let pending: Vec<usize> = (0..keys.len())
        .filter(|&i| {
            slots
                .iter()
                .any(|s| !local_group_keys.contains(&build_group_key(system, keys[i], s.as_ref())))
        })
        .collect();
    if pending.is_empty() {
        return Vec::new();
    }
    let sys_seg = vault.path_segment(sys_name);
    let games: BTreeSet<String> = match dav.propfind(&sys_seg) {
        Ok(h) => h.iter().map(|x| href_last_segment(x).to_string()).collect(),
        Err(e) => {
            log::warn!("[{tag}] remote-only: PROPFIND {sys_name} failed: {e}");
            return Vec::new();
        }
    };
    log::info!(
        "[{tag}] remote set {sys_name}: {} entr(ies), {} game(s) to check",
        games.len(),
        pending.len()
    );
    let mut out = Vec::new();
    for i in pending {
        let key = keys[i];
        let game_seg = vault.path_segment(key);
        if !games.contains(&game_seg) {
            continue;
        }
        let remote_slots: BTreeSet<String> = match dav.propfind(&format!("{sys_seg}/{game_seg}")) {
            Ok(h) => h.iter().map(|x| href_last_segment(x).to_string()).collect(),
            Err(e) => {
                log::warn!("[{tag}] remote-only: PROPFIND {sys_name}/{key} failed: {e}");
                continue;
            }
        };
        for slot in slots.iter().map(AsRef::as_ref) {
            let gk = build_group_key(system, key, slot);
            if local_group_keys.contains(&gk) || !remote_slots.contains(&vault.path_segment(slot)) {
                continue;
            }
            log::info!("[{tag}] remote-only {gk}");
            out.push((i, slot.to_string()));
        }
    }
    out
}

/// ROM slots present on the server but not locally (3DS semantics); remote-only saves have no files.
pub fn remote_only_saves(
    vault: &Vault,
    roms: &[RomRef],
    local_group_keys: &BTreeSet<String>,
    dav: &dyn WebDav,
) -> Vec<NormalizedSave> {
    let mut by_system: BTreeMap<&str, (SystemId, Vec<&RomRef>)> = BTreeMap::new();
    for r in roms {
        by_system
            .entry(r.system.as_str())
            .or_insert((r.system, Vec::new()))
            .1
            .push(r);
    }
    let mut out = Vec::new();
    for (system, group) in by_system.into_values() {
        let keys: Vec<&str> = group.iter().map(|r| r.rom_id.as_str()).collect();
        let found = missing_remote_slots(
            vault,
            system,
            &keys,
            &slot_names(system),
            local_group_keys,
            dav,
            "roms",
        );
        out.extend(
            found
                .into_iter()
                .map(|(i, slot)| remote_only_save(group[i], &slot)),
        );
    }
    log::info!("[roms] remote-only probe done: {} slot(s)", out.len());
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleRef {
    pub title_id: String,
    pub display_name: String,
}

/// Switch title slots (`main`, `device`) on the server but not local, for an emulator keyed by title id.
pub fn remote_only_titles(
    vault: &Vault,
    titles: &[TitleRef],
    local_group_keys: &BTreeSet<String>,
    dav: &dyn WebDav,
) -> Vec<NormalizedSave> {
    let keys: Vec<String> = titles
        .iter()
        .map(|t| normalize_game_name(&t.display_name))
        .collect();
    let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    let out: Vec<NormalizedSave> = missing_remote_slots(
        vault,
        SystemId::Switch,
        &key_refs,
        &lichii::SLOTS,
        local_group_keys,
        dav,
        "titles",
    )
    .into_iter()
    .map(|(i, slot)| {
        lichii::title_save(
            &titles[i].title_id,
            &titles[i].display_name,
            &slot,
            Vec::new(),
        )
    })
    .collect();
    log::info!(
        "[titles] remote-only probe done: {} slot(s) for {} title(s)",
        out.len(),
        titles.len()
    );
    out
}
