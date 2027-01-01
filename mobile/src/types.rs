#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Confidence {
    Strong,
    Weak,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct RawFileEntry {
    pub path: String,
    pub content: Vec<u8>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct RawTree {
    pub files: Vec<RawFileEntry>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct NormalizedSave {
    pub source: String,
    pub system: String,
    pub game_key: String,
    pub display_name: String,
    pub title_id: Option<String>,
    pub serial: Option<String>,
    pub rom_crc: Option<String>,
    pub confidence: Confidence,
    pub slot: String,
    pub kind: String,
    pub group_key: String,
    pub portable: bool,
    pub mtime: String,
    pub files: Vec<FileEntry>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FileEntry {
    pub path: String,
    pub content: Vec<u8>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DeviceHead {
    pub device_id: String,
    pub hash: String,
    pub mtime: String,
}

impl From<DeviceHead> for waystone_core::conflict::DeviceHead {
    fn from(h: DeviceHead) -> Self {
        Self {
            device_id: h.device_id,
            hash: h.hash,
            mtime: h.mtime,
        }
    }
}

impl From<waystone_core::conflict::DeviceHead> for DeviceHead {
    fn from(h: waystone_core::conflict::DeviceHead) -> Self {
        Self {
            device_id: h.device_id,
            hash: h.hash,
            mtime: h.mtime,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct HistoryEntry {
    pub timestamp: String,
    pub device_id: String,
    pub hash: String,
    pub mtime: String,
}

impl From<waystone_sync::HistoryEntry> for HistoryEntry {
    fn from(e: waystone_sync::HistoryEntry) -> Self {
        Self {
            timestamp: e.timestamp,
            device_id: e.device_id,
            hash: e.hash,
            mtime: e.mtime,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct RomPairing {
    pub system: String,
    pub rom_path: String,
    pub save_dir: String,
    pub save_paths: Vec<String>,
    pub flavor: String,
}

/// One person's save space on a shared server (`users/<slug>/`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct User {
    pub slug: String,
    pub name: String,
}

impl From<waystone_core::users::User> for User {
    fn from(u: waystone_core::users::User) -> Self {
        Self {
            slug: u.slug,
            name: u.name,
        }
    }
}
