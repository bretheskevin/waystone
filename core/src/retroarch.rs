//! RetroArch save layout from `retroarch.cfg` and installed cores' `.info` files (pure text in).
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::emulators::{
    HostEnv, HostOs, dir_name, ini_entries, is_legacy_retroarch_cfg, is_sep, join_path, last_value,
    retroarch_xdg_dir,
};
use crate::model::SystemId;
use crate::rom_systems::{base_name, parent_dir, rom_system};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveRoot {
    ContentDir,
    Dir(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLayout {
    pub root: SaveRoot,
    pub sort_by_core: bool,
    pub sort_by_content: bool,
    pub cores_dir: String,
    pub info_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreInfo {
    pub library_name: String,
    pub extensions: Vec<String>,
}

/// SD-root-relative directories RetroArch uses when the cfg says `"default"` or omits the key
/// (`frontend/drivers/platform_switch.c` / `platform_ctr.c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetroArchDefaults {
    pub save_dir: &'static str,
    pub cores_dir: &'static str,
    pub info_dir: &'static str,
}

pub const SWITCH_DEFAULTS: RetroArchDefaults = RetroArchDefaults {
    save_dir: "retroarch/cores/savefiles",
    cores_dir: "retroarch/cores",
    info_dir: "retroarch/info",
};

pub const CTR_DEFAULTS: RetroArchDefaults = RetroArchDefaults {
    save_dir: "retroarch/cores/savefiles",
    cores_dir: "retroarch/cores",
    info_dir: "retroarch/cores/info",
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetroArchPlatform {
    Switch,
    Ctr,
}

impl RetroArchPlatform {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "switch" => Some(Self::Switch),
            "3ds" => Some(Self::Ctr),
            _ => None,
        }
    }

    pub fn defaults(self) -> RetroArchDefaults {
        match self {
            Self::Switch => SWITCH_DEFAULTS,
            Self::Ctr => CTR_DEFAULTS,
        }
    }
}

/// Last `key = value` per key (quotes stripped); `#`/`;` comments, `[section]` headers and
/// malformed lines ignored.
fn cfg_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    last_value(&ini_entries(text), key, |_| true)
}

/// The value of `key` when the cfg sets it: not missing, empty or `default`.
fn cfg_set<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    cfg_value(text, key).filter(|v| !v.is_empty() && *v != "default")
}

/// SD-root-relative dir from a cfg path, else `default` (missing/empty/"default"/SD root).
fn cfg_dir(text: &str, key: &str, default: &str) -> String {
    cfg_set(text, key)
        .map(|v| v.strip_prefix("sdmc:").unwrap_or(v).trim_matches('/'))
        .filter(|v| !v.is_empty())
        .unwrap_or(default)
        .to_string()
}

/// `config_get_bool`: "true"/"1" or "false"/"0", anything else (or missing) keeps `default`.
fn cfg_bool(text: &str, key: &str, default: bool) -> bool {
    match cfg_value(text, key) {
        Some("true" | "1") => true,
        Some("false" | "0") => false,
        _ => default,
    }
}

/// Saves go next to the content only with `savefiles_in_content_dir = "true"`; otherwise into
/// `savefile_directory`, falling back to the platform default dir. Missing flags take the
/// `config.def.h` defaults: per-core sorting on, per-content sorting and content-dir saves off.
pub fn parse_save_layout(cfg_text: &str, platform: RetroArchPlatform) -> SaveLayout {
    let d = platform.defaults();
    save_layout(
        cfg_text,
        || cfg_dir(cfg_text, "savefile_directory", d.save_dir),
        cfg_dir(cfg_text, "libretro_directory", d.cores_dir),
        cfg_dir(cfg_text, "libretro_info_path", d.info_dir),
    )
}

/// The cfg's save root and sort flags; `save_dir` is the root unless saves go next to the content.
fn save_layout(
    cfg_text: &str,
    save_dir: impl FnOnce() -> String,
    cores_dir: String,
    info_dir: String,
) -> SaveLayout {
    let root = if cfg_bool(cfg_text, "savefiles_in_content_dir", false) {
        SaveRoot::ContentDir
    } else {
        SaveRoot::Dir(save_dir())
    };
    SaveLayout {
        root,
        sort_by_core: cfg_bool(cfg_text, "sort_savefiles_enable", true),
        sort_by_content: cfg_bool(cfg_text, "sort_savefiles_by_content_enable", false),
        cores_dir,
        info_dir,
    }
}

pub fn parse_core_info(info_text: &str) -> Option<CoreInfo> {
    let library_name = cfg_value(info_text, "corename")?.to_string();
    let extensions = cfg_value(info_text, "supported_extensions")?
        .split('|')
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    Some(CoreInfo {
        library_name,
        extensions,
    })
}

fn preferred_cores(system: SystemId) -> &'static [&'static str] {
    match system {
        SystemId::Nds => &["melonDS", "melonDS DS", "DeSmuME"],
        SystemId::Gba => &["mGBA", "gpSP", "VBA-M"],
        SystemId::Gb => &["Gambatte", "SameBoy", "Gearboy", "mGBA"],
        SystemId::Nes => &["Nestopia", "Mesen", "FCEUmm", "QuickNES"],
        SystemId::Snes => &["Snes9x", "bsnes"],
        SystemId::Md => &["Genesis Plus GX", "PicoDrive"],
        SystemId::Sms | SystemId::Gg => &["Genesis Plus GX", "PicoDrive", "Gearsystem"],
        SystemId::Ngp => &["Beetle NeoPop", "RACE"],
        SystemId::N64 => &["Mupen64Plus-Next", "ParaLLEl N64"],
        SystemId::Psx => &["Beetle PSX", "PCSX-ReARMed", "SwanStation"],
        _ => &[],
    }
}

fn runs(core: &CoreInfo, exts: &[&str]) -> bool {
    core.extensions
        .iter()
        .any(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Installed cores that run `system`, preferred ones first, then alphabetically.
pub fn ranked_cores(system: SystemId, installed: &[CoreInfo]) -> Vec<&str> {
    let Some(rs) = rom_system(system) else {
        return Vec::new();
    };
    let prefs = preferred_cores(system);
    let rank = |name: &str| {
        prefs
            .iter()
            .position(|p| p.eq_ignore_ascii_case(name))
            .unwrap_or(prefs.len())
    };
    let mut cores: Vec<&str> = installed
        .iter()
        .filter(|c| runs(c, rs.rom_exts))
        .map(|c| c.library_name.as_str())
        .collect();
    cores.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
    cores.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    cores
}

/// True when `folder` is named after installed cores none of which runs `system`.
pub fn is_foreign_core_folder(system: SystemId, installed: &[CoreInfo], folder: &str) -> bool {
    let Some(rs) = rom_system(system) else {
        return false;
    };
    let mut named = installed
        .iter()
        .filter(|c| c.library_name.eq_ignore_ascii_case(folder))
        .peekable();
    named.peek().is_some() && !named.any(|c| runs(c, rs.rom_exts))
}

/// The per-core save sub-folder RetroArch uses for `system`: an installed core whose folder
/// already exists (on-disk spelling), else the preferred installed core, else the alphabetically
/// first one.
pub fn core_save_folder(
    system: SystemId,
    installed: &[CoreInfo],
    existing_subdirs: &[String],
) -> Option<String> {
    let candidates = ranked_cores(system, installed);
    candidates
        .iter()
        .find_map(|c| {
            existing_subdirs
                .iter()
                .find(|d| d.eq_ignore_ascii_case(c))
                .cloned()
        })
        .or_else(|| candidates.first().map(|c| c.to_string()))
}

fn push_dir(base: &mut String, name: &str) {
    if name.is_empty() {
        return;
    }
    if !base.is_empty() {
        base.push('/');
    }
    base.push_str(name);
}

/// `base` + `/<content dir name>` + `/<core>` per the sort flags: where RetroArch keeps
/// `rom_path`'s save under that save root (runloop.c `runloop_path_set_redirect`, which also
/// sorts a content-dir root and never sorts an empty one).
pub fn sorted_save_dir(
    layout: &SaveLayout,
    base: &str,
    core_folder: Option<&str>,
    rom_path: &str,
) -> String {
    let mut out = base.to_string();
    if out.is_empty() {
        return out;
    }
    if layout.sort_by_content {
        push_dir(&mut out, base_name(parent_dir(rom_path)));
    }
    if layout.sort_by_core
        && let Some(core) = core_folder
    {
        push_dir(&mut out, core);
    }
    out
}

/// Absolute dirs a desktop RetroArch resolves its paths against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DesktopDirs<'a> {
    pub home: Option<&'a str>,
    pub exe_dir: Option<&'a str>,
    pub default_save_dir: Option<&'a str>,
    pub default_playlist_dir: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopRetroArch {
    pub layout: SaveLayout,
    pub playlist_dir: Option<String>,
    pub browser_dir: Option<String>,
}

/// A path value as desktop RetroArch reads it: a leading `~` is the home dir, a leading `:` the
/// executable's dir (Windows writes `:\saves`). `None` when that dir is unknown.
fn expand_desktop_path(value: &str, dirs: &DesktopDirs) -> Option<String> {
    let under = |base: &str, rest: &str| join_path(base, rest.trim_start_matches(is_sep));
    let path = if let Some(rest) = value.strip_prefix('~') {
        under(dirs.home?, rest)
    } else if let Some(rest) = value.strip_prefix(':') {
        under(dirs.exe_dir?, rest)
    } else {
        value.to_string()
    };
    let trimmed = path.trim_end_matches(is_sep);
    if trimmed.is_empty() || trimmed.ends_with(':') {
        Some(path)
    } else {
        Some(trimmed.to_string())
    }
}

/// `Some(expanded)` when the cfg sets `key` (not missing, empty or `default`).
fn desktop_dir(text: &str, key: &str, dirs: &DesktopDirs) -> Option<Option<String>> {
    cfg_set(text, key).map(|v| expand_desktop_path(v, dirs))
}

/// A desktop `retroarch.cfg`: like [`parse_save_layout`], with absolute dirs (`Dir("")` when the
/// save dir cannot be resolved), plus the playlist dir and the file browser's start dir (a ROM
/// folder hint). `cores_dir` / `info_dir` are `""` when the cfg leaves them to the defaults.
pub fn parse_desktop_layout(cfg_text: &str, dirs: &DesktopDirs) -> DesktopRetroArch {
    let set = |key: &str| desktop_dir(cfg_text, key, dirs);
    DesktopRetroArch {
        layout: save_layout(
            cfg_text,
            || match set("savefile_directory") {
                Some(dir) => dir.unwrap_or_default(),
                None => dirs.default_save_dir.unwrap_or("").to_string(),
            },
            set("libretro_directory").flatten().unwrap_or_default(),
            set("libretro_info_path").flatten().unwrap_or_default(),
        ),
        playlist_dir: match set("playlist_directory") {
            Some(dir) => dir,
            None => dirs.default_playlist_dir.map(String::from),
        },
        browser_dir: set("rgui_browser_directory").flatten(),
    }
}

/// Desktop RetroArch's default save and playlist dirs for the cfg at `config_path`
/// (`frontend/drivers/platform_win32.c`, `platform_unix.c`, `platform_darwin.m`): next to the
/// executable on Windows, `~/Documents/RetroArch` on macOS, and on Linux the dir holding the cfg
/// (`$XDG_CONFIG_HOME/retroarch`, or a Flatpak or Snap sandbox's own), but
/// `$XDG_CONFIG_HOME/retroarch` still for the legacy `~/.retroarch.cfg`.
pub fn desktop_default_dirs(
    config_path: &str,
    env: &HostEnv,
    exe_dir: Option<&str>,
) -> (Option<String>, Option<String>) {
    let base = match env.os {
        HostOs::Windows => exe_dir.map(String::from),
        HostOs::Linux if is_legacy_retroarch_cfg(config_path) => retroarch_xdg_dir(env),
        HostOs::Linux => Some(dir_name(config_path))
            .filter(|d| !d.is_empty())
            .map(String::from),
        HostOs::MacOs => env
            .home
            .as_deref()
            .map(|h| join_path(h, "Documents/RetroArch")),
    };
    match base {
        Some(base) => (
            Some(join_path(&base, "saves")),
            Some(join_path(&base, "playlists")),
        ),
        None => (None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER_CFG: &str = r#"# RetroArch config
savefile_directory = "/retroarch/cores/savefiles"
savefiles_in_content_dir = "false"
sort_savefiles_enable = "true"
sort_savefiles_by_content_enable = "false"
libretro_directory = "/retroarch/cores"
garbage line without equals
"#;

    const MELONDS_INFO: &str = r#"# Software Information
display_name = "Nintendo - DS (melonDS)"
supported_extensions = "nds|ids|dsi"
corename = "melonDS"
"#;

    fn dir(s: &str) -> SaveRoot {
        SaveRoot::Dir(s.to_string())
    }

    fn core(name: &str, exts: &[&str]) -> CoreInfo {
        CoreInfo {
            library_name: name.to_string(),
            extensions: exts.iter().map(|e| e.to_string()).collect(),
        }
    }

    fn layout(root: SaveRoot, by_core: bool, by_content: bool) -> SaveLayout {
        SaveLayout {
            root,
            sort_by_core: by_core,
            sort_by_content: by_content,
            cores_dir: "retroarch/cores".to_string(),
            info_dir: "retroarch/info".to_string(),
        }
    }

    const SW: RetroArchPlatform = RetroArchPlatform::Switch;
    const CTR: RetroArchPlatform = RetroArchPlatform::Ctr;

    #[test]
    fn parses_the_user_switch_cfg() {
        let l = parse_save_layout(USER_CFG, SW);
        assert_eq!(l, layout(dir("retroarch/cores/savefiles"), true, false));
    }

    #[test]
    fn platform_parse_and_defaults() {
        assert_eq!(RetroArchPlatform::parse("switch"), Some(SW));
        assert_eq!(RetroArchPlatform::parse("3ds"), Some(CTR));
        assert_eq!(RetroArchPlatform::parse("wii"), None);
        assert_eq!(SW.defaults(), SWITCH_DEFAULTS);
        assert_eq!(CTR.defaults(), CTR_DEFAULTS);
    }

    #[test]
    fn default_or_missing_save_dir_is_the_platform_default() {
        for platform in [SW, CTR] {
            for cfg in [
                "savefile_directory = \"default\"",
                "savefile_directory = \"\"",
                "savefile_directory = \"/\"",
                "sort_savefiles_enable = \"true\"",
                "",
            ] {
                assert_eq!(
                    parse_save_layout(cfg, platform).root,
                    dir("retroarch/cores/savefiles"),
                    "{cfg}"
                );
            }
        }
    }

    #[test]
    fn content_dir_only_when_enabled() {
        for platform in [SW, CTR] {
            assert_eq!(
                parse_save_layout(
                    "savefile_directory = \"/x\"\nsavefiles_in_content_dir = \"true\"",
                    platform
                )
                .root,
                SaveRoot::ContentDir
            );
        }
    }

    #[test]
    fn info_dir_default_differs_per_platform() {
        let sw = parse_save_layout("", SW);
        assert_eq!(
            (sw.cores_dir.as_str(), sw.info_dir.as_str()),
            ("retroarch/cores", "retroarch/info")
        );
        let ctr = parse_save_layout("", CTR);
        assert_eq!(ctr.root, dir("retroarch/cores/savefiles"));
        assert_eq!(
            (ctr.cores_dir.as_str(), ctr.info_dir.as_str()),
            ("retroarch/cores", "retroarch/cores/info")
        );
        let def = parse_save_layout(
            "libretro_directory = \"default\"\nlibretro_info_path = \"default\"",
            CTR,
        );
        assert_eq!(def.info_dir, "retroarch/cores/info");
    }

    #[test]
    fn save_root_is_normalized() {
        assert_eq!(
            parse_save_layout("savefile_directory = \"sdmc:/x/\"", SW).root,
            dir("x")
        );
        assert_eq!(
            parse_save_layout("savefile_directory = /x", SW).root,
            dir("x")
        );
    }

    #[test]
    fn comments_and_dirs_defaults() {
        let l = parse_save_layout(
            "# savefile_directory = \"/nope\"\nlibretro_directory = \"default\"\nlibretro_info_path = \"sdmc:/ra/info/\"\n",
            SW,
        );
        assert_eq!(l.root, dir("retroarch/cores/savefiles"));
        assert_eq!(l.cores_dir, "retroarch/cores");
        assert_eq!(l.info_dir, "ra/info");
    }

    #[test]
    fn missing_sort_flags_take_retroarch_defaults() {
        let l = parse_save_layout("", SW);
        assert!(l.sort_by_core && !l.sort_by_content);
        let l = parse_save_layout(
            "sort_savefiles_enable = \"false\"\nsort_savefiles_by_content_enable = \"1\"",
            CTR,
        );
        assert!(!l.sort_by_core && l.sort_by_content);
        let l = parse_save_layout(
            "sort_savefiles_enable = \"0\"\nsavefiles_in_content_dir = \"1\"",
            SW,
        );
        assert!(!l.sort_by_core);
        assert_eq!(l.root, SaveRoot::ContentDir);
        assert!(parse_save_layout("sort_savefiles_enable = \"maybe\"", SW).sort_by_core);
    }

    #[test]
    fn parses_melonds_info() {
        assert_eq!(
            parse_core_info(MELONDS_INFO),
            Some(core("melonDS", &["nds", "ids", "dsi"]))
        );
        assert_eq!(
            parse_core_info("supported_extensions = \"NDS\""),
            None,
            "missing corename"
        );
        assert_eq!(parse_core_info("corename = \"x\""), None);
    }

    #[test]
    fn core_folder_prefers_known_core() {
        let installed = [core("mGBA", &["gba", "gb"]), core("melonDS", &["nds"])];
        assert_eq!(
            core_save_folder(SystemId::Gba, &installed, &[]),
            Some("mGBA".to_string())
        );
    }

    #[test]
    fn core_folder_existing_subdir_wins() {
        let installed = [core("gpSP", &["gba"]), core("mGBA", &["gba"])];
        assert_eq!(
            core_save_folder(SystemId::Gba, &installed, &["gpsp".to_string()]),
            Some("gpsp".to_string())
        );
        assert_eq!(
            core_save_folder(SystemId::Gba, &installed, &[]),
            Some("mGBA".to_string())
        );
    }

    #[test]
    fn core_folder_unknown_cores_alphabetical_and_none() {
        let installed = [core("Zeta", &["gba"]), core("Alpha", &["gba"])];
        assert_eq!(
            core_save_folder(SystemId::Gba, &installed, &[]),
            Some("Alpha".to_string())
        );
        assert_eq!(
            core_save_folder(SystemId::Nds, &[core("mGBA", &["gba"])], &[]),
            None
        );
    }

    #[test]
    fn ranked_and_foreign_cores() {
        let installed = [
            core("mGBA", &["gba", "gb"]),
            core("Nestopia", &["nes"]),
            core("gpSP", &["gba"]),
        ];
        assert_eq!(ranked_cores(SystemId::Gba, &installed), ["mGBA", "gpSP"]);
        assert!(is_foreign_core_folder(
            SystemId::Gba,
            &installed,
            "nestopia"
        ));
        assert!(!is_foreign_core_folder(SystemId::Gba, &installed, "MGBA"));
        assert!(!is_foreign_core_folder(SystemId::Gba, &installed, "gba"));
    }

    #[test]
    fn sorted_dir_is_content_then_core() {
        let rom = "roms/gba/Zelda.gba";
        let base = "ra/saves";
        let sorted = |by_core, by_content, core| {
            sorted_save_dir(&layout(dir(base), by_core, by_content), base, core, rom)
        };
        assert_eq!(sorted(false, false, Some("mGBA")), "ra/saves");
        assert_eq!(sorted(true, false, Some("mGBA")), "ra/saves/mGBA");
        assert_eq!(sorted(false, true, Some("mGBA")), "ra/saves/gba");
        assert_eq!(sorted(true, true, Some("mGBA")), "ra/saves/gba/mGBA");
        assert_eq!(sorted(true, true, None), "ra/saves/gba");
        let content = layout(SaveRoot::ContentDir, true, true);
        assert_eq!(
            sorted_save_dir(&content, "roms/gba", Some("mGBA"), rom),
            "roms/gba/gba/mGBA"
        );
        assert_eq!(sorted_save_dir(&content, "", Some("mGBA"), "X.gba"), "");
    }

    const DIRS: DesktopDirs<'static> = DesktopDirs {
        home: Some("/home/u"),
        exe_dir: Some("C:/RA"),
        default_save_dir: Some("/def/saves"),
        default_playlist_dir: Some("/def/playlists"),
    };

    #[test]
    fn desktop_save_dir_expands_exe_and_home_prefixes() {
        assert_eq!(
            parse_desktop_layout("savefile_directory = \":\\saves\"\n", &DIRS)
                .layout
                .root,
            dir("C:/RA/saves")
        );
        assert_eq!(
            parse_desktop_layout("savefile_directory = \":/saves/\"\n", &DIRS)
                .layout
                .root,
            dir("C:/RA/saves")
        );
        assert_eq!(
            parse_desktop_layout("savefile_directory = \"~/s\"", &DIRS)
                .layout
                .root,
            dir("/home/u/s")
        );
        assert_eq!(
            parse_desktop_layout("savefile_directory = \"D:\\Saves\"", &DIRS)
                .layout
                .root,
            dir("D:\\Saves")
        );
        let no_exe = DesktopDirs {
            exe_dir: None,
            ..DIRS
        };
        assert_eq!(
            parse_desktop_layout("savefile_directory = \":\\saves\"", &no_exe)
                .layout
                .root,
            dir("")
        );
    }

    #[test]
    fn desktop_save_dir_defaults_and_content_dir() {
        for cfg in [
            "savefile_directory = \"default\"",
            "savefile_directory = \"\"",
            "",
        ] {
            assert_eq!(
                parse_desktop_layout(cfg, &DIRS).layout.root,
                dir("/def/saves"),
                "{cfg}"
            );
        }
        let none = DesktopDirs::default();
        assert_eq!(parse_desktop_layout("", &none).layout.root, dir(""));
        let l = parse_desktop_layout(
            "savefile_directory = \"/x\"\nsavefiles_in_content_dir = \"true\"",
            &DIRS,
        )
        .layout;
        assert_eq!(l.root, SaveRoot::ContentDir);
        assert!(l.sort_by_core && !l.sort_by_content);
        assert_eq!((l.cores_dir.as_str(), l.info_dir.as_str()), ("", ""));
        let l = parse_desktop_layout(
            "libretro_directory = \":\\cores\"\nlibretro_info_path = \"~/info\"\nsort_savefiles_enable = \"false\"",
            &DIRS,
        )
        .layout;
        assert_eq!(
            (l.cores_dir.as_str(), l.info_dir.as_str()),
            ("C:/RA/cores", "/home/u/info")
        );
        assert!(!l.sort_by_core);
    }

    #[test]
    fn desktop_playlist_and_browser_dirs() {
        let d = parse_desktop_layout("", &DIRS);
        assert_eq!(d.playlist_dir.as_deref(), Some("/def/playlists"));
        assert_eq!(d.browser_dir, None);
        let d = parse_desktop_layout(
            "playlist_directory = \"default\"\nrgui_browser_directory = \"default\"",
            &DIRS,
        );
        assert_eq!(d.playlist_dir.as_deref(), Some("/def/playlists"));
        assert_eq!(d.browser_dir, None);
        let d = parse_desktop_layout(
            "playlist_directory = \"~/pl\"\nrgui_browser_directory = \":\\roms\"",
            &DIRS,
        );
        assert_eq!(d.playlist_dir.as_deref(), Some("/home/u/pl"));
        assert_eq!(d.browser_dir.as_deref(), Some("C:/RA/roms"));
        let no_exe = DesktopDirs {
            exe_dir: None,
            ..DIRS
        };
        let d = parse_desktop_layout("playlist_directory = \":\\pl\"", &no_exe);
        assert_eq!(d.playlist_dir, None);
    }

    #[test]
    fn desktop_default_dirs_per_os() {
        let env = |os: HostOs, home: Option<&str>| HostEnv {
            os,
            home: home.map(String::from),
            ..HostEnv::default()
        };
        let pair = |base: &str| {
            (
                Some(format!("{base}/saves")),
                Some(format!("{base}/playlists")),
            )
        };
        let linux = env(HostOs::Linux, Some("/home/u"));
        assert_eq!(
            desktop_default_dirs("/home/u/.config/retroarch/retroarch.cfg", &linux, None),
            pair("/home/u/.config/retroarch")
        );
        assert_eq!(
            desktop_default_dirs(
                "/home/u/.var/app/org.libretro.RetroArch/config/retroarch/retroarch.cfg",
                &linux,
                None
            ),
            pair("/home/u/.var/app/org.libretro.RetroArch/config/retroarch")
        );
        assert_eq!(
            desktop_default_dirs("/home/u/.retroarch.cfg", &linux, None),
            pair("/home/u/.config/retroarch"),
            "the legacy cfg keeps RetroArch's dirs under the XDG config dir"
        );
        let xdg = HostEnv {
            xdg_config_home: Some("/xdg".into()),
            ..linux.clone()
        };
        assert_eq!(
            desktop_default_dirs("/home/u/.retroarch.cfg", &xdg, None),
            pair("/xdg/retroarch")
        );
        assert_eq!(desktop_default_dirs("", &linux, None), (None, None));
        assert_eq!(
            desktop_default_dirs(
                "/Users/u/Library/Application Support/RetroArch/config/retroarch.cfg",
                &env(HostOs::MacOs, Some("/Users/u")),
                None
            ),
            pair("/Users/u/Documents/RetroArch")
        );
        let windows = env(HostOs::Windows, None);
        assert_eq!(
            desktop_default_dirs("C:/RA/retroarch.cfg", &windows, Some("C:/RA")),
            pair("C:/RA")
        );
        assert_eq!(
            desktop_default_dirs("C:/x/retroarch.cfg", &windows, None),
            (None, None)
        );
        assert_eq!(
            desktop_default_dirs("/c/retroarch.cfg", &env(HostOs::MacOs, None), None),
            (None, None)
        );
    }
}
