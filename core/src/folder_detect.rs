//! Which adapter a chosen folder holds, read from its listing alone (no I/O here).

use alloc::string::String;
use alloc::vec::Vec;

use crate::adapters::checkpoint::CheckpointAdapter;
use crate::adapters::lichii::SAVE_ROOT as LICHII_SAVE_ROOT;
use crate::adapters::mgba::MgbaAdapter;
use crate::model::SystemId;
use crate::rom_pair::pair_roms;
use crate::rom_systems::{base_name, rom_system_for_file};

const TWILIGHT_MENU_DIR: &str = "_nds/TWiLightMenu";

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
        "jksv" | "lichii" => vec![SystemId::Switch],
        "checkpoint" => vec![SystemId::ThreeDS, SystemId::Switch],
        "mgba" => vec![SystemId::Gba, SystemId::Gbc, SystemId::Gb],
        _ => Vec::new(),
    }
}

fn is_hidden(path: &str) -> bool {
    path.split('/').any(|c| c.starts_with('.'))
}

fn guess(adapter: &'static str, systems: Vec<SystemId>) -> Option<LayoutGuess> {
    Some(LayoutGuess {
        adapter,
        systems,
        saves_beside_roms: false,
    })
}

fn is_switch_title_id(tid: &str) -> bool {
    tid.len() == 16 && tid.starts_with("01")
}

/// Checkpoint's title ids: those of the title dirs holding a `<title>/<slot>/<file>` save.
fn checkpoint_systems(files: &[&String]) -> Option<Vec<SystemId>> {
    let (mut switch, mut three_ds) = (false, false);
    for file in files.iter().filter(|f| f.split('/').count() >= 3) {
        let title_dir = file.split('/').next().unwrap_or("");
        if let Some(tid) = CheckpointAdapter::title_id_of_dir(title_dir) {
            if is_switch_title_id(&tid) {
                switch = true;
            } else {
                three_ds = true;
            }
        }
    }
    match (three_ds, switch) {
        (false, false) => None,
        (true, false) => Some(vec![SystemId::ThreeDS]),
        (false, true) => Some(vec![SystemId::Switch]),
        (true, true) => Some(vec![SystemId::ThreeDS, SystemId::Switch]),
    }
}

/// `files` and `dirs` are relative to the folder, `/`-separated. None: nothing recognizable.
/// Several layouts at once: the first in the order Lichii, TWiLight, Checkpoint, ROM folder,
/// mGBA, JKSV wins.
pub fn detect_layout(files: &[String], dirs: &[String]) -> Option<LayoutGuess> {
    let files: Vec<&String> = files.iter().filter(|f| !is_hidden(f)).collect();
    let dirs: Vec<&String> = dirs.iter().filter(|d| !is_hidden(d)).collect();

    if dirs.iter().any(|d| d.as_str() == LICHII_SAVE_ROOT) {
        return guess("lichii", vec![SystemId::Switch]);
    }
    if dirs
        .iter()
        .any(|d| d.eq_ignore_ascii_case(TWILIGHT_MENU_DIR))
    {
        return guess("twilight", Vec::new());
    }
    if let Some(systems) = checkpoint_systems(&files) {
        return guess("checkpoint", systems);
    }
    if files.iter().any(|f| rom_system_for_file(f).is_some()) {
        let owned: Vec<String> = files.iter().map(|f| (*f).clone()).collect();
        let beside = pair_roms(&owned).iter().any(|p| !p.save_paths.is_empty());
        return Some(LayoutGuess {
            adapter: "rom_keyed",
            systems: Vec::new(),
            saves_beside_roms: beside,
        });
    }
    if files
        .iter()
        .any(|f| MgbaAdapter::is_save_file(base_name(f)))
    {
        return guess("mgba", adapter_systems("mgba"));
    }
    if files.iter().any(|f| f.split('/').count() >= 3) {
        return guess("jksv", vec![SystemId::Switch]);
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
