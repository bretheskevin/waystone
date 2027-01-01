#![no_std]

#[macro_use]
extern crate alloc;

pub mod adapters;
pub mod conflict;
pub mod crc32;
pub mod dsv;
pub mod emulators;
pub mod folder_detect;
pub mod iso9660;
pub mod model;
pub mod nds_banner;
pub mod packaging;
pub mod path;
pub mod retroarch;
pub mod rom_art;
pub mod rom_flavor;
pub mod rom_id;
pub mod rom_pair;
pub mod rom_systems;
pub mod title_index;
pub mod url;
pub mod users;
pub mod version;
