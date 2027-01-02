use alloc::vec::Vec;

pub mod checkpoint;
pub(crate) mod folder_layout;
pub mod jksv;
pub mod lichii;
pub mod lichii_games;
pub mod mgba;
pub mod rom_keyed;

use crate::model::{NormalizedSave, RawTree, SystemId};

pub trait Adapter {
    fn id(&self) -> &str;
    fn systems(&self) -> &[SystemId];
    fn normalize(&self, raw: &RawTree) -> Vec<NormalizedSave>;
    fn to_native(&self, save: &NormalizedSave) -> RawTree;
}

/// The paths under a source folder that an adapter reads (relative, `/`-separated); empty
/// means the whole folder.
pub fn watched_paths(adapter_id: &str) -> &'static [&'static str] {
    match adapter_id {
        lichii::ADAPTER_ID => &[lichii::SAVE_ROOT, lichii::PROFILES_PATH],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lichii_watches_only_its_save_root_and_profiles() {
        assert_eq!(
            watched_paths("lichii"),
            [
                "nand/user/save",
                "nand/system/save/8000000000000010/su/avators/profiles.dat"
            ]
        );
    }

    #[test]
    fn other_adapters_watch_their_whole_folder() {
        assert!(watched_paths("rom_keyed").is_empty());
        assert!(watched_paths("jksv").is_empty());
    }
}
