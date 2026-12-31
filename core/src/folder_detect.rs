//! Which adapter a chosen folder holds, read from its listing alone (no I/O here).

use alloc::string::String;
use alloc::vec::Vec;

use crate::adapters::checkpoint::CheckpointAdapter;
use crate::adapters::lichii::{ADAPTER_ID as LICHII_ADAPTER, SAVE_ROOT as LICHII_SAVE_ROOT};
use crate::adapters::mgba::MgbaAdapter;
use crate::model::SystemId;
use crate::rom_pair::{is_hidden, pair_roms};
use crate::rom_systems::{GLOBAL_SAVE_DIR, base_name, extension, parent_dir, rom_system_for_file};
use crate::title_index::is_title_id;

/// Deepest entry the prober lists, in path components (`nand/user/save` is 3).
pub const MAX_DEPTH: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutGuess {
    pub adapter: &'static str,
    /// Plausible systems, best guess first; empty for ROM-keyed adapters.
    pub systems: Vec<SystemId>,
    pub saves_beside_roms: bool,
}

/// The systems an adapter can hold, best guess first; empty for ROM-keyed adapters.
pub fn adapter_systems(adapter: &str) -> Vec<SystemId> {
    match adapter {
        "jksv" | LICHII_ADAPTER => vec![SystemId::Switch],
        "checkpoint" => vec![SystemId::ThreeDS, SystemId::Switch],
        "mgba" => vec![SystemId::Gba, SystemId::Gbc, SystemId::Gb],
        _ => Vec::new(),
    }
}

fn visible(paths: &[String]) -> Vec<&str> {
    paths
        .iter()
        .map(String::as_str)
        .filter(|p| !is_hidden(p))
        .collect()
}

/// `adapter` with all of its plausible systems.
fn guess(adapter: &'static str) -> Option<LayoutGuess> {
    Some(LayoutGuess {
        adapter,
        systems: adapter_systems(adapter),
        saves_beside_roms: false,
    })
}

/// A save file in a `<title>/<slot>/<file>` tree (JKSV, Checkpoint).
fn is_title_slot_file(path: &str) -> bool {
    path.split('/').count() >= 3
}

/// ROM extensions that save data uses too (Pokémon: Let's Go's `savedata.bin`).
const SAVE_DATA_ROM_EXTS: &[&str] = &["bin", "img"];

fn has_save_data_ext(path: &str) -> bool {
    extension(base_name(path)).is_some_and(|ext| {
        SAVE_DATA_ROM_EXTS
            .iter()
            .any(|e| e.eq_ignore_ascii_case(ext))
    })
}

/// A ROM file. In a `<title>/<slot>/` tree only an extension save data doesn't use counts: a
/// JKSV save named `savedata.bin` is not a PSX ROM.
fn is_rom(path: &str) -> bool {
    rom_system_for_file(path).is_some() && !(is_title_slot_file(path) && has_save_data_ext(path))
}

/// A loose mGBA save. mGBA writes them flat: a `.sav` in a `<title>/<slot>/` tree is a Switch
/// game's own save data (Breath of the Wild's `0/game_data.sav`).
fn is_loose_mgba_save(path: &str) -> bool {
    !is_title_slot_file(path) && MgbaAdapter::is_save_file(path)
}

fn is_switch_title_id(tid: &str) -> bool {
    is_title_id(tid) && tid.starts_with("01")
}

/// The systems of the Checkpoint title dirs holding a `<title>/<slot>/<file>` save, in
/// [`adapter_systems`] order; empty when no title dir has a title id.
fn checkpoint_systems(files: &[&str]) -> Vec<SystemId> {
    let (mut three_ds, mut switch) = (false, false);
    let title_ids = files
        .iter()
        .filter(|f| is_title_slot_file(f))
        .filter_map(|f| CheckpointAdapter::title_id_of_dir(f.split('/').next()?));
    for tid in title_ids {
        if is_switch_title_id(&tid) {
            switch = true;
        } else {
            three_ds = true;
        }
    }
    adapter_systems("checkpoint")
        .into_iter()
        .filter(|s| match s {
            SystemId::Switch => switch,
            SystemId::ThreeDS => three_ds,
            _ => false,
        })
        .collect()
}

/// `files` and `dirs` are relative to the folder, `/`-separated. None: nothing recognizable.
/// Several layouts at once: the first in the order Lichii, TWiLight, Checkpoint, ROM folder,
/// mGBA, JKSV wins.
pub fn detect_layout(listed_files: &[String], dirs: &[String]) -> Option<LayoutGuess> {
    let (files, dirs) = (visible(listed_files), visible(dirs));

    if dirs.contains(&LICHII_SAVE_ROOT) {
        return guess(LICHII_ADAPTER);
    }
    let twilight_menu_dir = parent_dir(GLOBAL_SAVE_DIR);
    if dirs
        .iter()
        .any(|d| d.eq_ignore_ascii_case(twilight_menu_dir))
    {
        return guess("twilight");
    }
    let checkpoint = checkpoint_systems(&files);
    if !checkpoint.is_empty() {
        return Some(LayoutGuess {
            adapter: "checkpoint",
            systems: checkpoint,
            saves_beside_roms: false,
        });
    }
    if files.iter().any(|f| is_rom(f)) {
        // pair_roms skips hidden entries itself.
        let beside = pair_roms(listed_files)
            .iter()
            .any(|p| !p.save_paths.is_empty());
        return Some(LayoutGuess {
            adapter: "rom_keyed",
            systems: Vec::new(),
            saves_beside_roms: beside,
        });
    }
    if files.iter().any(|f| is_loose_mgba_save(f)) {
        return guess("mgba");
    }
    if files.iter().any(|f| is_title_slot_file(f)) {
        return guess("jksv");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    fn list(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| p.to_string()).collect()
    }

    fn detect(files: &[&str], dirs: &[&str]) -> Option<LayoutGuess> {
        detect_layout(&list(files), &list(dirs))
    }

    fn guess(adapter: &'static str, systems: &[SystemId], beside: bool) -> Option<LayoutGuess> {
        Some(LayoutGuess {
            adapter,
            systems: systems.to_vec(),
            saves_beside_roms: beside,
        })
    }

    #[test]
    fn lichii_save_root_dir() {
        assert_eq!(
            detect(&[], &["nand", "nand/user", "nand/user/save"]),
            guess("lichii", &[SystemId::Switch], false)
        );
    }

    #[test]
    fn lichii_wins_over_anything() {
        assert_eq!(
            detect(
                &["nand/user/save/0100000000010000/1/main", "roms/x.gba"],
                &["nand/user/save", "_nds/TWiLightMenu"]
            ),
            guess("lichii", &[SystemId::Switch], false)
        );
    }

    #[test]
    fn twilight_menu_dir_case_insensitive() {
        assert_eq!(
            detect(&[], &["_nds", "_NDS/twilightmenu"]),
            guess("twilight", &[], false)
        );
    }

    #[test]
    fn twilight_wins_over_roms() {
        assert_eq!(
            detect(
                &["roms/nds/x.nds", "roms/nds/x.sav"],
                &["_nds/TWiLightMenu"]
            ),
            guess("twilight", &[], false)
        );
    }

    #[test]
    fn checkpoint_switch_title_dirs() {
        assert_eq!(
            detect(
                &[
                    "0x01006A800016E000 Super Smash Bros. Ultimate/20230715-143052/data.bin",
                    "0x0100000000010000/slot1/save.dat",
                ],
                &[]
            ),
            guess("checkpoint", &[SystemId::Switch], false)
        );
    }

    #[test]
    fn checkpoint_3ds_title_dirs() {
        assert_eq!(
            detect(&["0x0055D Pokemon X/main/main"], &[]),
            guess("checkpoint", &[SystemId::ThreeDS], false)
        );
    }

    #[test]
    fn checkpoint_3ds_full_title_id_is_not_switch() {
        assert_eq!(
            detect(&["0x0004000000055D00 Pokemon X/main/main"], &[]),
            guess("checkpoint", &[SystemId::ThreeDS], false)
        );
    }

    #[test]
    fn checkpoint_mixed_title_dirs() {
        assert_eq!(
            detect(
                &[
                    "0x0055D Pokemon X/main/main",
                    "0x0100000000010000 Mario/slot1/save.dat",
                ],
                &[]
            ),
            guess("checkpoint", &[SystemId::ThreeDS, SystemId::Switch], false)
        );
    }

    #[test]
    fn checkpoint_wins_over_roms() {
        assert_eq!(
            detect(&["0x0055D Pokemon X/main/main", "x.gba"], &[]),
            guess("checkpoint", &[SystemId::ThreeDS], false)
        );
    }

    #[test]
    fn non_hex_title_dir_is_not_checkpoint() {
        assert_eq!(
            detect(&["0xZZ Name/slot/f"], &[]),
            guess("jksv", &[SystemId::Switch], false)
        );
    }

    #[test]
    fn rom_folder_with_saves_beside() {
        assert_eq!(
            detect(&["x.gba", "x.sav"], &[]),
            guess("rom_keyed", &[], true)
        );
    }

    #[test]
    fn rom_folder_without_saves() {
        assert_eq!(detect(&["x.gba"], &[]), guess("rom_keyed", &[], false));
    }

    #[test]
    fn rom_folder_wins_over_jksv_depth() {
        assert_eq!(
            detect(&["gba/x.gba", "gba/saves/x.sav"], &[]),
            guess("rom_keyed", &[], true)
        );
    }

    #[test]
    fn loose_mgba_saves() {
        let mgba = guess("mgba", &[SystemId::Gba, SystemId::Gbc, SystemId::Gb], false);
        assert_eq!(detect(&["Pokemon Emerald.sav"], &[]), mgba);
        assert_eq!(detect(&["Zelda.sa2"], &[]), mgba);
        assert_eq!(detect(&["Zelda.ss1"], &[]), mgba);
    }

    #[test]
    fn jksv_save_data_named_like_a_rom_is_not_a_rom() {
        assert_eq!(
            detect(
                &["Pokemon Lets Go Pikachu/Player - 2023.07.15/savedata.bin"],
                &[]
            ),
            guess("jksv", &[SystemId::Switch], false)
        );
        assert_eq!(
            detect(&["Game/main/save_data/system_data.IMG"], &[]),
            guess("jksv", &[SystemId::Switch], false)
        );
    }

    #[test]
    fn jksv_sav_files_are_not_mgba_saves() {
        assert_eq!(
            detect(
                &[
                    "Zelda BotW/Player - 2023.07.15/0/game_data.sav",
                    "Zelda BotW/Player - 2023.07.15/option.sav"
                ],
                &[]
            ),
            guess("jksv", &[SystemId::Switch], false)
        );
    }

    #[test]
    fn bin_rom_outside_a_title_slot_tree_is_a_rom() {
        assert_eq!(detect(&["Crash.bin"], &[]), guess("rom_keyed", &[], false));
        assert_eq!(
            detect(&["psx/Crash.bin"], &[]),
            guess("rom_keyed", &[], false)
        );
        assert_eq!(
            detect(&["roms/psx/Crash.cue", "roms/psx/Crash.bin"], &[]),
            guess("rom_keyed", &[], false)
        );
        assert_eq!(
            detect(&["roms/gba/x.gba"], &[]),
            guess("rom_keyed", &[], false)
        );
    }

    #[test]
    fn jksv_title_slot_file() {
        assert_eq!(
            detect(&["Game/main/save.dat"], &["Game", "Game/main"]),
            guess("jksv", &[SystemId::Switch], false)
        );
    }

    #[test]
    fn hidden_entries_are_ignored() {
        assert_eq!(detect(&[".DS_Store", "._x.gba"], &[]), None);
        assert_eq!(detect(&[".git/objects/ab/cd"], &[".git"]), None);
        assert_eq!(detect(&[], &[".x/nand/user/save"]), None);
    }

    #[test]
    fn unrecognizable_or_empty_is_none() {
        assert_eq!(detect(&[], &[]), None);
        assert_eq!(detect(&["notes.txt", "a/b.txt"], &["a"]), None);
    }

    #[test]
    fn adapter_systems_table() {
        assert_eq!(adapter_systems("jksv"), vec![SystemId::Switch]);
        assert_eq!(
            adapter_systems("checkpoint"),
            vec![SystemId::ThreeDS, SystemId::Switch]
        );
        assert_eq!(
            adapter_systems("mgba"),
            vec![SystemId::Gba, SystemId::Gbc, SystemId::Gb]
        );
        assert_eq!(adapter_systems("lichii"), vec![SystemId::Switch]);
        assert!(adapter_systems("rom_keyed").is_empty());
        assert!(adapter_systems("twilight").is_empty());
        assert!(adapter_systems("nope").is_empty());
    }
}
