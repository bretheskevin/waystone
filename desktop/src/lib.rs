//! Waystone desktop: UI-agnostic sync actions, DTOs and the CLI, shared by the desktop shells.

pub mod actions;
pub mod auto_sync;
pub mod cli;
pub mod cli_session;
pub mod config;
pub mod detect;
pub mod helpers;
pub mod keychain;
pub mod logging;
pub mod model;
pub mod net_status;
mod pipeline;
pub mod presets;
pub mod save_io;
pub mod settings;
pub mod sources;
pub mod sync_lock;
pub mod sync_run;
pub mod vault_ops;
pub mod watch;
pub mod webdav;

pub use actions::SessionCreds;
pub use detect::{detect_folder_layout, detect_from_executable, detect_installed};
pub use model::source_catalog;

pub const APP_VERSION: &str = env!("WAYSTONE_VERSION");
pub const APP_TARGET: &str = env!("WAYSTONE_TARGET");
