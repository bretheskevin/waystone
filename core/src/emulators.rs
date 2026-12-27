//! Desktop emulators Waystone knows (RetroArch, mGBA, melonDS, Lichii): recognizing one from an
//! executable path, where its config or data lives per OS, and reading the save and ROM folders
//! out of its config files. Pure text in: the caller lists the files and reads them.
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::adapters::lichii::DATA_DIR_NAME as LICHII_DIR;
use crate::rom_systems::rom_system_for_file;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EmulatorKind {
    RetroArch,
    Mgba,
    MelonDs,
    Lichii,
}

impl EmulatorKind {
    pub const ALL: [EmulatorKind; 4] = [Self::RetroArch, Self::Mgba, Self::MelonDs, Self::Lichii];

    /// Lowercase id; also the substring an `Info.plist` value is searched for.
    pub fn id(self) -> &'static str {
        match self {
            Self::RetroArch => "retroarch",
            Self::Mgba => "mgba",
            Self::MelonDs => "melonds",
            Self::Lichii => "lichii",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::RetroArch => "RetroArch",
            Self::Mgba => "mGBA",
            Self::MelonDs => "melonDS",
            Self::Lichii => "Lichii",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HostOs {
    Windows,
    MacOs,
    #[default]
    Linux,
}

/// The environment values the per-OS locations derive from (`None` = unset).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HostEnv {
    pub os: HostOs,
    pub home: Option<String>,
    pub appdata: Option<String>,
    pub local_appdata: Option<String>,
    pub program_files: Option<String>,
    pub program_files_x86: Option<String>,
    pub system_drive: Option<String>,
    pub xdg_config_home: Option<String>,
    pub xdg_data_home: Option<String>,
}

/// Why a candidate is listed: next to the executable, the emulator's per-user config or data
/// dir, a Flatpak or Snap sandbox, a known Windows install dir, or (Lichii) its default data dir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Portable,
    Config,
    Flatpak,
    Snap,
    InstallDir,
    Default,
}

impl Origin {
    pub fn id(self) -> &'static str {
        match self {
            Self::Portable => "portable",
            Self::Config => "config",
            Self::Flatpak => "flatpak",
            Self::Snap => "snap",
            Self::InstallDir => "installDir",
            Self::Default => "default",
        }
    }
}

/// A place an emulator may keep its config file (`path`: RetroArch `retroarch.cfg`, mGBA
/// `config.ini`, melonDS `melonDS.toml` / `melonDS.ini`) or, for Lichii, its data dir. Whether
/// it exists is for the caller to check; `exe_dir` is the emulator's own dir when known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub kind: EmulatorKind,
    pub origin: Origin,
    pub path: String,
    pub exe_dir: Option<String>,
}

const FLATPAK_EXPORTS: &str = "/flatpak/exports/bin/";
const SNAP_BIN: &str = "/snap/bin/";

const RETROARCH_CFG: &str = "retroarch.cfg";
/// Linux RetroArch's fallback cfg in the home dir, read only without the XDG one.
const RETROARCH_LEGACY_CFG: &str = ".retroarch.cfg";
/// melonDS's config files, in the order it reads them.
const MELONDS_CONFIGS: [&str; 2] = ["melonDS.toml", "melonDS.ini"];
const MELONDS_PORTABLE_DIR: &str = "portable";
const MGBA_CONFIG: &str = "config.ini";
/// mGBA Qt frontend's settings, next to `config.ini` (recent ROMs).
pub const MGBA_QT_INI: &str = "qt.ini";
/// The file that makes mGBA keep its config next to its executable.
const MGBA_PORTABLE_MARKER: &str = "portable.ini";
const LICHII_PORTABLE_DIR: &str = "user";
/// The dirs next to an executable whose entries [`recognize_executable`] also looks at.
pub const SIBLING_SUBDIRS: [&str; 2] = [LICHII_PORTABLE_DIR, MELONDS_PORTABLE_DIR];

pub(crate) fn is_sep(c: char) -> bool {
    c == '/' || c == '\\'
}

/// `base` + `/` + `rel`: always `/`, whatever separators `base` already holds.
pub(crate) fn join_path(base: &str, rel: &str) -> String {
    let base = base.trim_end_matches(is_sep);
    if rel.is_empty() {
        return base.to_string();
    }
    format!("{base}/{rel}")
}

/// The last component of `path`, whatever its separators.
pub fn file_name(path: &str) -> &str {
    path.rfind(is_sep).map_or(path, |i| &path[i + 1..])
}

/// `path` without its last component (`""` when it has none), whatever its separators.
pub fn dir_name(path: &str) -> &str {
    path.rfind(is_sep).map_or("", |i| &path[..i])
}

fn has_entry(siblings: &[String], name: &str) -> bool {
    siblings
        .iter()
        .any(|s| s.replace('\\', "/").eq_ignore_ascii_case(name))
}

/// `…/X.app/Contents/MacOS/X` → `…/X.app` (case-insensitive, either separator), else `path`.
pub fn bundle_root(path: &str) -> &str {
    const INNER: &[u8] = b".app/contents/macos/";
    path.as_bytes()
        .windows(INNER.len())
        .position(|w| {
            w.iter()
                .zip(INNER)
                .all(|(c, p)| c.to_ascii_lowercase() == *p || (*p == b'/' && *c == b'\\'))
        })
        .map_or(path, |i| &path[..i + ".app".len()])
}

fn kind_from_name(name: &str) -> Option<EmulatorKind> {
    let lower = name.to_ascii_lowercase();
    let stem = [".exe", ".app", ".appimage"]
        .iter()
        .find_map(|ext| lower.strip_suffix(ext))
        .unwrap_or(&lower);
    if stem.starts_with("retroarch") || stem == "org.libretro.retroarch" {
        Some(EmulatorKind::RetroArch)
    } else if stem == "mgba"
        || stem.starts_with("mgba-")
        || stem.starts_with("mgba_")
        || stem == "io.mgba.mgba"
    {
        Some(EmulatorKind::Mgba)
    } else if stem.starts_with("melonds") || stem == "net.kuribo64.melonds" {
        Some(EmulatorKind::MelonDs)
    } else if stem.starts_with("lichii") {
        Some(EmulatorKind::Lichii)
    } else {
        None
    }
}

fn plist_string<'a>(plist: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("<key>{key}</key>");
    let after = &plist[plist.find(&needle)? + needle.len()..];
    let value = after.trim_start().strip_prefix("<string>")?;
    Some(value[..value.find("</string>")?].trim())
}

/// `CFBundleName` / `CFBundleExecutable` / `CFBundleIdentifier`: the name rules, then any value
/// containing an emulator's id (`com.endrift.mgba`).
fn kind_from_plist(plist: &str) -> Option<EmulatorKind> {
    let values: Vec<&str> = ["CFBundleName", "CFBundleExecutable", "CFBundleIdentifier"]
        .iter()
        .filter_map(|k| plist_string(plist, k))
        .collect();
    values.iter().find_map(|v| kind_from_name(v)).or_else(|| {
        values.iter().find_map(|v| {
            let lower = v.to_ascii_lowercase();
            EmulatorKind::ALL
                .into_iter()
                .find(|k| lower.contains(k.id()))
        })
    })
}

/// A renamed executable, told apart by the files its emulator keeps next to it.
fn kind_from_siblings(siblings: &[String]) -> Option<EmulatorKind> {
    let has = |name: &str| has_entry(siblings, name);
    if has(RETROARCH_CFG) {
        Some(EmulatorKind::RetroArch)
    } else if MELONDS_CONFIGS
        .iter()
        .any(|n| has(n) || has(&join_path(MELONDS_PORTABLE_DIR, n)))
    {
        Some(EmulatorKind::MelonDs)
    } else if has(MGBA_PORTABLE_MARKER) && (has(MGBA_QT_INI) || has(MGBA_CONFIG)) {
        Some(EmulatorKind::Mgba)
    } else if has(&join_path(LICHII_PORTABLE_DIR, "nand/")) {
        Some(EmulatorKind::Lichii)
    } else {
        None
    }
}

/// Which emulator `path` is (an executable, a `.app` bundle or a path inside one, an AppImage, a
/// Flatpak export): its name, then the bundle's `Info.plist`, then `siblings` (names in its dir,
/// dirs suffixed `/`, plus entries one level into the [`SIBLING_SUBDIRS`]).
pub fn recognize_executable(
    path: &str,
    siblings: &[String],
    info_plist: Option<&str>,
) -> Option<EmulatorKind> {
    kind_from_name(file_name(bundle_root(path).trim_end_matches(is_sep)))
        .or_else(|| info_plist.and_then(kind_from_plist))
        .or_else(|| kind_from_siblings(siblings))
}

/// An absolute XDG variable (relative ones are ignored, as the spec says), else `home/fallback`.
pub fn xdg_dir(var: Option<&str>, home: Option<&str>, fallback: &str) -> Option<String> {
    var.filter(|v| v.starts_with('/'))
        .map(|v| v.trim_end_matches('/').to_string())
        .or_else(|| home.map(|h| join_path(h, fallback)))
}

/// `$XDG_DATA_HOME`'s default, under the home dir.
pub const XDG_DATA_FALLBACK: &str = ".local/share";

fn config_home(env: &HostEnv) -> Option<String> {
    xdg_dir(
        env.xdg_config_home.as_deref(),
        env.home.as_deref(),
        ".config",
    )
}

/// Linux RetroArch's own dir, `$XDG_CONFIG_HOME/retroarch`: its cfg and its default dirs.
pub(crate) fn retroarch_xdg_dir(env: &HostEnv) -> Option<String> {
    config_home(env).map(|d| join_path(&d, "retroarch"))
}

/// The cfg is the legacy `~/.retroarch.cfg`, which keeps none of RetroArch's dirs next to it.
pub(crate) fn is_legacy_retroarch_cfg(path: &str) -> bool {
    file_name(path) == RETROARCH_LEGACY_CFG
}

struct Candidates {
    kind: EmulatorKind,
    list: Vec<Candidate>,
}

impl Candidates {
    fn add(&mut self, origin: Origin, dir: Option<&str>, rel: &str) {
        if let Some(dir) = dir {
            self.list.push(Candidate {
                kind: self.kind,
                origin,
                path: join_path(dir, rel),
                exe_dir: None,
            });
        }
    }

    /// melonDS reads `melonDS.toml`, and the legacy `melonDS.ini` when there is none.
    fn add_melonds(&mut self, origin: Origin, dir: Option<&str>) {
        for name in MELONDS_CONFIGS {
            self.add(origin, dir, name);
        }
    }

    fn add_install_dir(&mut self, base: Option<&str>, rel: &str) {
        if let Some(base) = base {
            let dir = join_path(base, rel);
            self.list.push(Candidate {
                kind: self.kind,
                origin: Origin::InstallDir,
                path: join_path(&dir, RETROARCH_CFG),
                exe_dir: Some(dir),
            });
        }
    }
}

/// Where `kind` keeps its config (or Lichii its data) on `env.os` when no executable was picked:
/// the native per-user location first, then Flatpak and Snap (Linux), then the usual Windows
/// install dirs (RetroArch, which reads `retroarch.cfg` next to its executable first). Within
/// one origin but [`Origin::InstallDir`] (each its own install), the emulator reads the first
/// that exists: `melonDS.ini` only without `melonDS.toml`, `~/.retroarch.cfg` only without the
/// XDG one.
pub fn install_candidates(kind: EmulatorKind, env: &HostEnv) -> Vec<Candidate> {
    use EmulatorKind::*;
    use HostOs::*;
    let home = env.home.as_deref();
    let config_home = config_home(env);
    let config_home = config_home.as_deref();
    let in_home = |rel: &str| home.map(|h| join_path(h, rel));
    let mut c = Candidates {
        kind,
        list: Vec::new(),
    };
    match (kind, env.os) {
        (RetroArch, Windows) => {
            c.add(
                Origin::Config,
                env.appdata.as_deref(),
                "RetroArch/retroarch.cfg",
            );
            let drive = env.system_drive.as_deref();
            c.add_install_dir(drive, "RetroArch-Win64");
            c.add_install_dir(drive, "RetroArch");
            c.add_install_dir(
                env.program_files_x86.as_deref(),
                "Steam/steamapps/common/RetroArch",
            );
            c.add_install_dir(env.program_files.as_deref(), "RetroArch");
        }
        (RetroArch, MacOs) => c.add(
            Origin::Config,
            home,
            "Library/Application Support/RetroArch/config/retroarch.cfg",
        ),
        (RetroArch, Linux) => {
            let own_dir = retroarch_xdg_dir(env);
            c.add(Origin::Config, own_dir.as_deref(), RETROARCH_CFG);
            c.add(Origin::Config, home, RETROARCH_LEGACY_CFG);
            c.add(
                Origin::Flatpak,
                home,
                ".var/app/org.libretro.RetroArch/config/retroarch/retroarch.cfg",
            );
            c.add(
                Origin::Snap,
                home,
                "snap/retroarch/current/.config/retroarch/retroarch.cfg",
            );
        }
        (Mgba, Windows) => c.add(Origin::Config, env.appdata.as_deref(), "mGBA/config.ini"),
        (Mgba, os) => {
            c.add(Origin::Config, config_home, "mgba/config.ini");
            if os == Linux {
                c.add(
                    Origin::Flatpak,
                    home,
                    ".var/app/io.mgba.mGBA/config/mgba/config.ini",
                );
            }
        }
        (MelonDs, Windows) => {
            let dir = env
                .local_appdata
                .as_deref()
                .map(|d| join_path(d, "melonDS/melonDS"));
            c.add_melonds(Origin::Config, dir.as_deref());
        }
        (MelonDs, MacOs) => {
            let dir = in_home("Library/Preferences/melonDS");
            c.add_melonds(Origin::Config, dir.as_deref());
        }
        (MelonDs, Linux) => {
            let dir = config_home.map(|d| join_path(d, "melonDS"));
            c.add_melonds(Origin::Config, dir.as_deref());
            let flatpak = in_home(".var/app/net.kuribo64.melonDS/config/melonDS");
            c.add_melonds(Origin::Flatpak, flatpak.as_deref());
        }
        (Lichii, Windows) => c.add(Origin::Default, env.appdata.as_deref(), LICHII_DIR),
        (Lichii, _) => {
            let data_home = xdg_dir(env.xdg_data_home.as_deref(), home, XDG_DATA_FALLBACK);
            c.add(Origin::Default, data_home.as_deref(), LICHII_DIR);
        }
    }
    c.list
}

/// Candidates for the executable the user picked: its portable locations (next to the
/// executable, or to the `.app` bundle) first, the Flatpak or Snap ones first instead when it is
/// a Flatpak export or a `/snap/bin` launcher, then [`install_candidates`] but the Windows
/// install dirs (other installs, whose config the picked one never reads). Every candidate
/// carries the executable's dir as `exe_dir`.
pub fn executable_candidates(
    kind: EmulatorKind,
    exe_path: &str,
    siblings: &[String],
    env: &HostEnv,
) -> Vec<Candidate> {
    let root = bundle_root(exe_path).trim_end_matches(is_sep);
    let exe_dir = Some(dir_name(root)).filter(|d| !d.is_empty());
    let normalized = root.replace('\\', "/");
    let sandbox = if normalized.contains(FLATPAK_EXPORTS) {
        Some(Origin::Flatpak)
    } else if normalized.starts_with(SNAP_BIN) {
        Some(Origin::Snap)
    } else {
        None
    };
    let mut c = Candidates {
        kind,
        list: Vec::new(),
    };
    if sandbox.is_none() {
        match kind {
            EmulatorKind::RetroArch => c.add(Origin::Portable, exe_dir, RETROARCH_CFG),
            EmulatorKind::Mgba => {
                if has_entry(siblings, MGBA_PORTABLE_MARKER) {
                    c.add(Origin::Portable, exe_dir, MGBA_CONFIG);
                }
            }
            EmulatorKind::MelonDs => {
                let portable = exe_dir.map(|d| join_path(d, MELONDS_PORTABLE_DIR));
                c.add_melonds(Origin::Portable, portable.as_deref());
                if env.os == HostOs::Windows {
                    c.add_melonds(Origin::Portable, exe_dir);
                }
            }
            EmulatorKind::Lichii => c.add(Origin::Portable, exe_dir, LICHII_PORTABLE_DIR),
        }
    }
    let installed: Vec<Candidate> = install_candidates(kind, env)
        .into_iter()
        .filter(|i| i.origin != Origin::InstallDir)
        .collect();
    c.list.extend(
        installed
            .iter()
            .filter(|i| Some(i.origin) == sandbox)
            .cloned(),
    );
    c.list
        .extend(installed.into_iter().filter(|i| Some(i.origin) != sandbox));
    let mut out: Vec<Candidate> = Vec::with_capacity(c.list.len());
    for mut cand in c.list {
        if out.iter().any(|o| o.path == cand.path) {
            continue;
        }
        cand.exe_dir = exe_dir.map(String::from);
        out.push(cand);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MgbaConfig {
    pub savegame_path: Option<String>,
    pub last_directory: Option<String>,
    pub recent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MelonDsConfig {
    pub save_file_path: Option<String>,
    pub last_rom_folder: Option<String>,
    pub recent: Vec<String>,
}

fn unquote(v: &str) -> &str {
    v.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(v)
}

pub(crate) fn non_empty(v: &str) -> Option<String> {
    (!v.is_empty()).then(|| v.to_string())
}

/// `(section, key, value)` of each `key=value` line (trimmed, `"` stripped); `;`/`#` comments
/// and malformed lines skipped.
pub(crate) fn ini_entries(text: &str) -> Vec<(&str, &str, &str)> {
    let mut section = "";
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim();
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            out.push((section, k.trim(), unquote(v.trim())));
        }
    }
    out
}

/// The value of the last `key` among `entries` ([`ini_entries`]) whose section `in_section`
/// accepts.
pub(crate) fn last_value<'a>(
    entries: &[(&'a str, &'a str, &'a str)],
    key: &str,
    in_section: impl Fn(&str) -> bool,
) -> Option<&'a str> {
    entries
        .iter()
        .rev()
        .find(|(s, k, _)| *k == key && in_section(s))
        .map(|(_, _, v)| *v)
}

/// Values of `<prefix><n>` keys (n = 0..9) in key order, empty ones skipped.
fn numbered<'a>(entries: impl Iterator<Item = (&'a str, &'a str)>, prefix: &str) -> Vec<String> {
    let mut found: Vec<(u8, &str)> = entries
        .filter_map(|(k, v)| {
            let n: u8 = k.strip_prefix(prefix)?.parse().ok()?;
            (n <= 9 && !v.is_empty()).then_some((n, v))
        })
        .collect();
    found.sort_by_key(|(n, _)| *n);
    found.into_iter().map(|(_, v)| v.to_string()).collect()
}

/// mGBA's `config.ini` (`savegamePath` empty or missing = saves next to the ROM;
/// `lastDirectory`) and its Qt frontend's `qt.ini` (`[mru]` `0`…`9` = recent ROMs). The
/// `[ports.qt]` section, the one the Qt frontend writes, wins over any other section.
pub fn parse_mgba_config(config_ini: &str, qt_ini: Option<&str>) -> MgbaConfig {
    let entries = ini_entries(config_ini);
    let value = |key: &str| {
        last_value(&entries, key, |s| s == "ports.qt")
            .or_else(|| last_value(&entries, key, |s| s != "ports.qt"))
            .and_then(non_empty)
    };
    let recent = qt_ini
        .map(|qt| {
            let entries = ini_entries(qt);
            numbered(
                entries
                    .iter()
                    .filter(|(s, _, _)| *s == "mru")
                    .map(|(_, k, v)| (*k, *v)),
                "",
            )
        })
        .unwrap_or_default();
    MgbaConfig {
        savegame_path: value("savegamePath"),
        last_directory: value("lastDirectory"),
        recent,
    }
}

/// The body of a TOML string whose opening quote was just read: basic (`"`, escapes decoded) or
/// literal (`'`). `None` when it does not close on its line.
fn toml_string(chars: &mut core::str::Chars<'_>, quote: char) -> Option<String> {
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\n' => return None,
            c if c == quote => return Some(out),
            '\\' if quote == '"' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                e @ ('u' | 'U') => {
                    let len = if e == 'u' { 4 } else { 8 };
                    let hex: String = chars.by_ref().take(len).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// The TOML string `value` holds, unless it is empty or not a string.
fn toml_scalar_string(value: &str) -> Option<String> {
    let mut chars = value.chars();
    match chars.next()? {
        q @ ('"' | '\'') => toml_string(&mut chars, q).filter(|v| !v.is_empty()),
        _ => None,
    }
}

/// The strings of a TOML array starting at `[`, or `None` while it is not closed yet.
fn toml_string_array(value: &str) -> Option<Vec<String>> {
    let mut chars = value.chars();
    if chars.next()? != '[' {
        return Some(Vec::new());
    }
    let mut items = Vec::new();
    let mut depth = 1;
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' => items.push(toml_string(&mut chars, c)?),
            '#' => {
                chars.by_ref().find(|c| *c == '\n');
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(items);
                }
            }
            _ => {}
        }
    }
    None
}

/// melonDS's `melonDS.toml` (melonDS 1.0+, `src/frontend/qt_sdl/Config.cpp`): top-level
/// `LastROMFolder` and `RecentROM`, and `[Instance0]` `SaveFilePath` (empty = next to the ROM).
pub fn parse_melonds_toml(text: &str) -> MelonDsConfig {
    let mut out = MelonDsConfig::default();
    let mut table = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            let name = line.trim_start_matches('[').split(']').next().unwrap_or("");
            table = name.trim().to_string();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().trim_matches('"');
        let value = value.trim();
        match (table.as_str(), key) {
            ("", "LastROMFolder") => {
                out.last_rom_folder = toml_scalar_string(value);
            }
            ("", "RecentROM") => {
                let mut buf = value.to_string();
                let items = loop {
                    if let Some(items) = toml_string_array(&buf) {
                        break items;
                    }
                    match lines.next() {
                        Some(next) => {
                            buf.push('\n');
                            buf.push_str(next);
                        }
                        None => break Vec::new(),
                    }
                };
                out.recent = items.into_iter().filter(|v| !v.is_empty()).collect();
            }
            ("Instance0", "SaveFilePath") => {
                out.save_file_path = toml_scalar_string(value);
            }
            _ => {}
        }
    }
    out
}

/// melonDS's legacy `melonDS.ini` (before 1.0): `SaveFilePath`, `LastROMFolder`,
/// `RecentROM_0`…`RecentROM_9`.
pub fn parse_melonds_ini(text: &str) -> MelonDsConfig {
    let entries = ini_entries(text);
    let value = |key: &str| last_value(&entries, key, |_| true).and_then(non_empty);
    MelonDsConfig {
        save_file_path: value("SaveFilePath"),
        last_rom_folder: value("LastROMFolder"),
        recent: numbered(entries.iter().map(|(_, k, v)| (*k, *v)), "RecentROM_"),
    }
}

/// `a.zip#inner.gba` → `a.zip` (RetroArch's archive entry syntax); a `#` that follows no archive
/// is part of the file name (`Best #1.gba`).
fn archive_of(path: &str) -> &str {
    path.match_indices('#')
        .map(|(i, _)| &path[..i])
        .find(|prefix| {
            let lower = prefix.to_ascii_lowercase();
            lower.ends_with(".zip") || lower.ends_with(".7z")
        })
        .unwrap_or(path)
}

/// Content paths of a RetroArch playlist (`*.lpl`, JSON `{"items":[{"path":…}]}`); an archive
/// entry `a.zip#inner.gba` gives `a.zip`. Anything unreadable gives nothing.
pub fn lpl_content_paths(json: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    value
        .get("items")
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|i| i.get("path")?.as_str())
                .map(archive_of)
                .filter(|p| !p.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

struct RomFolder<'a> {
    path: &'a str,
    key: String,
    roms: usize,
}

fn add_folder<'a>(folders: &mut Vec<RomFolder<'a>>, path: &'a str, roms: usize) {
    let trimmed = path.trim_end_matches(is_sep);
    let path = if trimmed.is_empty() { path } else { trimmed };
    if path.is_empty() {
        return;
    }
    let key = path.replace('\\', "/");
    match folders.iter_mut().find(|f| f.key == key) {
        Some(f) => f.roms += roms,
        None => folders.push(RomFolder { path, key, roms }),
    }
}

/// `outer` holds `inner` (by whole path segments: `/r/gb` does not hold `/r/gba`).
fn holds(outer: &str, inner: &str) -> bool {
    inner
        .strip_prefix(outer)
        .is_some_and(|rest| !rest.is_empty() && (outer.ends_with('/') || rest.starts_with('/')))
}

/// The folders holding the ROMs among `rom_paths` (files a known system uses), plus
/// `extra_dirs`: once each, a folder inside another listed one folded into it, the folders with
/// the most ROMs first (then first seen).
pub fn rom_folders(rom_paths: &[String], extra_dirs: &[String]) -> Vec<String> {
    let mut folders: Vec<RomFolder<'_>> = Vec::new();
    for rom in rom_paths {
        if rom_system_for_file(file_name(rom)).is_some() {
            add_folder(&mut folders, dir_name(rom), 1);
        }
    }
    for dir in extra_dirs {
        add_folder(&mut folders, dir, 0);
    }
    let mut kept: Vec<RomFolder<'_>> = Vec::new();
    let mut folded: Vec<(String, usize)> = Vec::new();
    for f in &folders {
        let outermost = folders
            .iter()
            .filter(|o| holds(&o.key, &f.key))
            .min_by_key(|o| o.key.len());
        match outermost {
            Some(o) => folded.push((o.key.clone(), f.roms)),
            None => kept.push(RomFolder {
                path: f.path,
                key: f.key.clone(),
                roms: f.roms,
            }),
        }
    }
    for (key, roms) in folded {
        if let Some(k) = kept.iter_mut().find(|k| k.key == key) {
            k.roms += roms;
        }
    }
    kept.sort_by_key(|f| core::cmp::Reverse(f.roms));
    kept.into_iter().map(|f| f.path.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn linux() -> HostEnv {
        HostEnv {
            os: HostOs::Linux,
            home: Some("/home/u".into()),
            ..HostEnv::default()
        }
    }

    fn macos() -> HostEnv {
        HostEnv {
            os: HostOs::MacOs,
            home: Some("/Users/u".into()),
            ..HostEnv::default()
        }
    }

    fn windows() -> HostEnv {
        HostEnv {
            os: HostOs::Windows,
            home: Some("C:\\Users\\u".into()),
            appdata: Some("C:\\Users\\u\\AppData\\Roaming".into()),
            local_appdata: Some("C:\\Users\\u\\AppData\\Local".into()),
            program_files: Some("C:\\Program Files".into()),
            program_files_x86: Some("C:\\Program Files (x86)".into()),
            system_drive: Some("C:".into()),
            ..HostEnv::default()
        }
    }

    fn paths(c: &[Candidate]) -> Vec<&str> {
        c.iter().map(|c| c.path.as_str()).collect()
    }

    fn find<'a>(c: &'a [Candidate], path: &str) -> &'a Candidate {
        c.iter()
            .find(|c| c.path == path)
            .unwrap_or_else(|| panic!("{path} not in {:?}", paths(c)))
    }

    fn rec(path: &str) -> Option<EmulatorKind> {
        recognize_executable(path, &[], None)
    }

    use EmulatorKind::*;

    #[test]
    fn ids_and_labels() {
        assert_eq!(
            EmulatorKind::ALL.map(EmulatorKind::id),
            ["retroarch", "mgba", "melonds", "lichii"]
        );
        assert_eq!(
            EmulatorKind::ALL.map(EmulatorKind::label),
            ["RetroArch", "mGBA", "melonDS", "Lichii"]
        );
        assert_eq!(
            [
                Origin::Portable,
                Origin::Config,
                Origin::Flatpak,
                Origin::Snap,
                Origin::InstallDir,
                Origin::Default
            ]
            .map(Origin::id),
            [
                "portable",
                "config",
                "flatpak",
                "snap",
                "installDir",
                "default"
            ]
        );
    }

    #[test]
    fn recognizes_executables_by_name() {
        assert_eq!(rec("C:/Emu/retroarch.exe"), Some(RetroArch));
        assert_eq!(rec("C:\\Emu\\RetroArch.EXE"), Some(RetroArch));
        assert_eq!(rec("/Applications/RetroArch.app"), Some(RetroArch));
        assert_eq!(rec("/Applications/RetroArch.app/"), Some(RetroArch));
        assert_eq!(
            rec("/Applications/mGBA.app/Contents/MacOS/mGBA"),
            Some(Mgba)
        );
        assert_eq!(
            rec("/home/u/Apps/lichii-linux-x86_64.AppImage"),
            Some(Lichii)
        );
        assert_eq!(rec("/home/u/melonDS-x86_64.AppImage"), Some(MelonDs));
        assert_eq!(
            rec("/var/lib/flatpak/exports/bin/org.libretro.RetroArch"),
            Some(RetroArch)
        );
        assert_eq!(
            rec("/home/u/.local/share/flatpak/exports/bin/io.mgba.mGBA"),
            Some(Mgba)
        );
        assert_eq!(
            rec("/var/lib/flatpak/exports/bin/net.kuribo64.melonDS"),
            Some(MelonDs)
        );
        assert_eq!(rec("/usr/bin/mgba-qt"), Some(Mgba));
        assert_eq!(rec("/usr/bin/mgba"), Some(Mgba));
        assert_eq!(rec("C:/x/mGBA_0.10.exe"), Some(Mgba));
        assert_eq!(rec("/snap/bin/retroarch"), Some(RetroArch));
        assert_eq!(rec("C:/x/notepad.exe"), None);
        assert_eq!(rec("C:/x/mgbatool.exe"), None);
        assert_eq!(rec(""), None);
    }

    #[test]
    fn recognizes_renamed_executables_by_siblings() {
        let r = |p: &str, sib: &[&str]| recognize_executable(p, &s(sib), None);
        assert_eq!(r("C:\\x\\game.exe", &["retroarch.cfg"]), Some(RetroArch));
        assert_eq!(r("C:/x/game.exe", &["user/", "user/nand/"]), Some(Lichii));
        assert_eq!(r("C:/x/game.exe", &["user/"]), None);
        assert_eq!(r("C:/x/game.exe", &["portable.ini", "qt.ini"]), Some(Mgba));
        assert_eq!(
            r("C:/x/game.exe", &["portable.ini", "config.ini"]),
            Some(Mgba)
        );
        assert_eq!(r("C:/x/game.exe", &["portable.ini"]), None);
        assert_eq!(r("C:/x/game.exe", &["melonDS.toml"]), Some(MelonDs));
        assert_eq!(r("C:/x/game.exe", &["MELONDS.INI"]), Some(MelonDs));
        assert_eq!(
            r("/x/game", &["portable/", "portable/melonDS.toml"]),
            Some(MelonDs)
        );
        assert_eq!(r("C:/x/notepad.exe", &["readme.txt"]), None);
    }

    #[test]
    fn recognizes_bundles_by_info_plist() {
        let plist =
            "<plist><dict>\n<key>CFBundleName</key>\n<string>melonDS</string>\n</dict></plist>";
        assert_eq!(
            recognize_executable("/Applications/Foo.app", &[], Some(plist)),
            Some(MelonDs)
        );
        let plist = "<dict><key>CFBundleIdentifier</key><string>com.endrift.mgba</string></dict>";
        assert_eq!(
            recognize_executable("/Applications/Foo.app", &[], Some(plist)),
            Some(Mgba)
        );
        let plist = "<dict><key>CFBundleGetInfoString</key><string>retroarch</string></dict>";
        assert_eq!(
            recognize_executable("/Applications/Foo.app", &[], Some(plist)),
            None,
            "only name, executable and identifier keys count"
        );
    }

    #[test]
    fn bundle_root_strips_the_inner_executable() {
        assert_eq!(
            bundle_root("/Applications/mGBA.app/Contents/MacOS/mGBA"),
            "/Applications/mGBA.app"
        );
        assert_eq!(
            bundle_root("/Applications/mGBA.app"),
            "/Applications/mGBA.app"
        );
        assert_eq!(bundle_root("C:/x/retroarch.exe"), "C:/x/retroarch.exe");
    }

    #[test]
    fn retroarch_linux_candidates() {
        let c = install_candidates(RetroArch, &linux());
        assert_eq!(c[0].path, "/home/u/.config/retroarch/retroarch.cfg");
        assert_eq!(c[0].origin, Origin::Config);
        assert_eq!(c[0].exe_dir, None);
        assert_eq!(find(&c, "/home/u/.retroarch.cfg").origin, Origin::Config);
        assert_eq!(
            find(
                &c,
                "/home/u/.var/app/org.libretro.RetroArch/config/retroarch/retroarch.cfg"
            )
            .origin,
            Origin::Flatpak
        );
        assert_eq!(
            find(
                &c,
                "/home/u/snap/retroarch/current/.config/retroarch/retroarch.cfg"
            )
            .origin,
            Origin::Snap
        );

        let mut env = linux();
        env.xdg_config_home = Some("/xdg/".into());
        assert_eq!(
            install_candidates(RetroArch, &env)[0].path,
            "/xdg/retroarch/retroarch.cfg"
        );
        env.xdg_config_home = Some("relative/cfg".into());
        assert_eq!(
            install_candidates(RetroArch, &env)[0].path,
            "/home/u/.config/retroarch/retroarch.cfg"
        );
    }

    #[test]
    fn retroarch_windows_and_macos_candidates() {
        let c = install_candidates(RetroArch, &windows());
        assert_eq!(
            c[0].path,
            "C:\\Users\\u\\AppData\\Roaming/RetroArch/retroarch.cfg"
        );
        assert_eq!(c[0].origin, Origin::Config);
        for dir in [
            "C:/RetroArch-Win64",
            "C:/RetroArch",
            "C:\\Program Files (x86)/Steam/steamapps/common/RetroArch",
            "C:\\Program Files/RetroArch",
        ] {
            let cand = find(&c, &format!("{dir}/retroarch.cfg"));
            assert_eq!(cand.origin, Origin::InstallDir);
            assert_eq!(cand.exe_dir.as_deref(), Some(dir));
        }
        assert!(c.iter().all(|c| c.origin != Origin::Flatpak));

        let c = install_candidates(RetroArch, &macos());
        assert_eq!(
            paths(&c),
            ["/Users/u/Library/Application Support/RetroArch/config/retroarch.cfg"]
        );
        assert!(install_candidates(RetroArch, &HostEnv::default()).is_empty());
    }

    #[test]
    fn mgba_candidates() {
        assert_eq!(
            paths(&install_candidates(Mgba, &macos())),
            ["/Users/u/.config/mgba/config.ini"]
        );
        assert_eq!(
            paths(&install_candidates(Mgba, &linux())),
            [
                "/home/u/.config/mgba/config.ini",
                "/home/u/.var/app/io.mgba.mGBA/config/mgba/config.ini"
            ]
        );
        assert_eq!(
            paths(&install_candidates(Mgba, &windows())),
            ["C:\\Users\\u\\AppData\\Roaming/mGBA/config.ini"]
        );
    }

    #[test]
    fn melonds_candidates() {
        assert_eq!(
            paths(&install_candidates(MelonDs, &macos())),
            [
                "/Users/u/Library/Preferences/melonDS/melonDS.toml",
                "/Users/u/Library/Preferences/melonDS/melonDS.ini"
            ]
        );
        let c = install_candidates(MelonDs, &linux());
        assert_eq!(
            paths(&c),
            [
                "/home/u/.config/melonDS/melonDS.toml",
                "/home/u/.config/melonDS/melonDS.ini",
                "/home/u/.var/app/net.kuribo64.melonDS/config/melonDS/melonDS.toml",
                "/home/u/.var/app/net.kuribo64.melonDS/config/melonDS/melonDS.ini"
            ]
        );
        assert_eq!(c[2].origin, Origin::Flatpak);
        assert_eq!(
            paths(&install_candidates(MelonDs, &windows())),
            [
                "C:\\Users\\u\\AppData\\Local/melonDS/melonDS/melonDS.toml",
                "C:\\Users\\u\\AppData\\Local/melonDS/melonDS/melonDS.ini"
            ]
        );
    }

    #[test]
    fn lichii_candidates() {
        assert_eq!(
            paths(&install_candidates(Lichii, &linux())),
            ["/home/u/.local/share/lichii"]
        );
        assert_eq!(
            paths(&install_candidates(Lichii, &macos())),
            ["/Users/u/.local/share/lichii"]
        );
        let mut env = linux();
        env.xdg_data_home = Some("/data".into());
        assert_eq!(paths(&install_candidates(Lichii, &env)), ["/data/lichii"]);
        env.xdg_data_home = Some("data".into());
        assert_eq!(
            paths(&install_candidates(Lichii, &env)),
            ["/home/u/.local/share/lichii"]
        );
        assert_eq!(
            paths(&install_candidates(Lichii, &windows())),
            ["C:\\Users\\u\\AppData\\Roaming/lichii"]
        );
    }

    #[test]
    fn melonds_executable_candidates_start_portable() {
        let c = executable_candidates(MelonDs, "C:/Emu/melonDS/melonDS.exe", &[], &windows());
        assert_eq!(
            paths(&c[..4]),
            [
                "C:/Emu/melonDS/portable/melonDS.toml",
                "C:/Emu/melonDS/portable/melonDS.ini",
                "C:/Emu/melonDS/melonDS.toml",
                "C:/Emu/melonDS/melonDS.ini"
            ]
        );
        assert!(c[..4].iter().all(|c| c.origin == Origin::Portable));
        assert!(
            c.iter()
                .all(|c| c.exe_dir.as_deref() == Some("C:/Emu/melonDS"))
        );
        find(
            &c,
            "C:\\Users\\u\\AppData\\Local/melonDS/melonDS/melonDS.toml",
        );

        let c = executable_candidates(MelonDs, "/Apps/melonDS.app", &[], &macos());
        assert_eq!(c[0].path, "/Apps/portable/melonDS.toml");
        assert_eq!(c[0].exe_dir.as_deref(), Some("/Apps"));
        assert!(!paths(&c).contains(&"/Apps/melonDS.toml"));
    }

    #[test]
    fn mgba_portable_only_with_portable_ini() {
        let c = executable_candidates(
            Mgba,
            "C:\\Emu\\mGBA\\mGBA.exe",
            &s(&["portable.ini"]),
            &windows(),
        );
        assert_eq!(c[0].path, "C:\\Emu\\mGBA/config.ini");
        assert_eq!(c[0].origin, Origin::Portable);
        let c = executable_candidates(Mgba, "C:/Emu/mGBA/mGBA.exe", &[], &windows());
        assert!(c.iter().all(|c| c.origin != Origin::Portable));
        assert_eq!(c[0].path, "C:\\Users\\u\\AppData\\Roaming/mGBA/config.ini");
        assert_eq!(c[0].exe_dir.as_deref(), Some("C:/Emu/mGBA"));
    }

    #[test]
    fn lichii_and_retroarch_executable_candidates() {
        let c = executable_candidates(Lichii, "C:/Emu/lichii/lichii.exe", &[], &windows());
        assert_eq!(c[0].path, "C:/Emu/lichii/user");
        assert_eq!(c[0].origin, Origin::Portable);

        let c = executable_candidates(RetroArch, "C:/RA/retroarch.exe", &[], &windows());
        assert_eq!(c[0].path, "C:/RA/retroarch.cfg");
        assert_eq!(c[0].origin, Origin::Portable);
        assert!(
            c.iter().all(|c| c.origin != Origin::InstallDir),
            "another install's cfg is never the picked one's: {:?}",
            paths(&c)
        );
        assert!(c.iter().all(|c| c.exe_dir.as_deref() == Some("C:/RA")));
        let c = executable_candidates(
            RetroArch,
            "C:/RetroArch-Win64/retroarch.exe",
            &[],
            &windows(),
        );
        assert_eq!(
            paths(&c),
            [
                "C:/RetroArch-Win64/retroarch.cfg",
                "C:\\Users\\u\\AppData\\Roaming/RetroArch/retroarch.cfg"
            ]
        );

        let c = executable_candidates(
            RetroArch,
            "/var/lib/flatpak/exports/bin/org.libretro.RetroArch",
            &[],
            &linux(),
        );
        assert_eq!(c[0].origin, Origin::Flatpak);
        assert_eq!(
            c[0].path,
            "/home/u/.var/app/org.libretro.RetroArch/config/retroarch/retroarch.cfg"
        );
        assert_eq!(
            c.iter().filter(|c| c.origin == Origin::Flatpak).count(),
            1,
            "no duplicate"
        );

        let c = executable_candidates(RetroArch, "/snap/bin/retroarch", &[], &linux());
        assert_eq!(c[0].origin, Origin::Snap);
    }

    #[test]
    fn parses_mgba_config_and_mru() {
        let c = parse_mgba_config(
            "[ports.qt]\nsavegamePath=/s\nlastDirectory=/roms/gba\n",
            Some("[mru]\n0=/roms/gba/a.gba\n1=/roms/gb/b.gb\n"),
        );
        assert_eq!(c.savegame_path.as_deref(), Some("/s"));
        assert_eq!(c.last_directory.as_deref(), Some("/roms/gba"));
        assert_eq!(c.recent, s(&["/roms/gba/a.gba", "/roms/gb/b.gb"]));

        let c = parse_mgba_config("[ports.qt]\nsavegamePath=\n", None);
        assert_eq!(c, MgbaConfig::default());
    }

    #[test]
    fn mgba_ports_qt_section_wins() {
        let c = parse_mgba_config(
            "[ports.qt]\nsavegamePath=\"/qt\"\n[gba.core]\nsavegamePath=/core\nlastDirectory=/l\n",
            Some("[general]\n0=/nope.gba\n[mru]\n2=/c.gba\n0=/a.gba\n1=\n"),
        );
        assert_eq!(c.savegame_path.as_deref(), Some("/qt"));
        assert_eq!(c.last_directory.as_deref(), Some("/l"));
        assert_eq!(c.recent, s(&["/a.gba", "/c.gba"]));
    }

    #[test]
    fn parses_melonds_toml() {
        let text = r#"LastROMFolder = "C:\\Roms\\DS"
RecentROM = ["/r/a.nds", "/r/b.nds"]

[Instance0]
SaveFilePath = "/saves"

[Instance1]
SaveFilePath = "/other"
"#;
        let c = parse_melonds_toml(text);
        assert_eq!(c.last_rom_folder.as_deref(), Some("C:\\Roms\\DS"));
        assert_eq!(c.recent, s(&["/r/a.nds", "/r/b.nds"]));
        assert_eq!(c.save_file_path.as_deref(), Some("/saves"));

        let c = parse_melonds_toml(
            "[Instance1]\nSaveFilePath = \"/other\"\n[Instance0]\nSaveFilePath = \"\"\n",
        );
        assert_eq!(c.save_file_path, None);
    }

    #[test]
    fn parses_melonds_toml_multiline_arrays_and_quotes() {
        let text = "RecentROM = [\n  \"/r/a \\\"x\\\".nds\",\n  '/r/b.nds',\n  \"\",\n]\nLastROMFolder = '' # none\n[Instance0.Audio]\nSaveFilePath = \"/no\"\n";
        let c = parse_melonds_toml(text);
        assert_eq!(c.recent, s(&["/r/a \"x\".nds", "/r/b.nds"]));
        assert_eq!(c.last_rom_folder, None);
        assert_eq!(c.save_file_path, None);
    }

    #[test]
    fn parses_melonds_ini() {
        let c = parse_melonds_ini("SaveFilePath=\nLastROMFolder=/r\nRecentROM_0=/r/a.nds\n");
        assert_eq!(c.save_file_path, None);
        assert_eq!(c.last_rom_folder.as_deref(), Some("/r"));
        assert_eq!(c.recent, s(&["/r/a.nds"]));
        let c = parse_melonds_ini("RecentROM_1=/b.nds\nRecentROM_0=/a.nds\nSaveFilePath=/s\n");
        assert_eq!(c.recent, s(&["/a.nds", "/b.nds"]));
        assert_eq!(c.save_file_path.as_deref(), Some("/s"));
    }

    #[test]
    fn reads_playlist_content_paths() {
        let json = r#"{"version":"1.5","items":[
            {"path":"/roms/a.zip#a.gba","label":"A"},
            {"path":"C:\\roms\\b.nds"},
            {"path":""},
            {"label":"no path"},
            {"path":"/roms/gba/Best #1.gba"},
            {"path":"/roms/C.7Z#c.nds"}
        ]}"#;
        assert_eq!(
            lpl_content_paths(json),
            s(&[
                "/roms/a.zip",
                "C:\\roms\\b.nds",
                "/roms/gba/Best #1.gba",
                "/roms/C.7Z"
            ])
        );
        assert!(lpl_content_paths("not json").is_empty());
        assert!(lpl_content_paths("{\"items\":3}").is_empty());
    }

    #[test]
    fn rom_folders_group_and_rank() {
        assert_eq!(
            rom_folders(
                &s(&[
                    "/r/nds/c.nds",
                    "/r/gba/a.gba",
                    "/r/gba/b.gba",
                    "/x/readme.txt"
                ]),
                &[]
            ),
            s(&["/r/gba", "/r/nds"])
        );
        assert_eq!(
            rom_folders(&s(&["/r/a.gba", "/r/sub/b.gba"]), &[]),
            s(&["/r"])
        );
        assert_eq!(
            rom_folders(&s(&["/r/gba/a.gba"]), &s(&["/r/gba/"])),
            s(&["/r/gba"])
        );
        assert_eq!(
            rom_folders(&s(&["/r/gb/a.gb", "/r/gba/b.gba"]), &[]),
            s(&["/r/gb", "/r/gba"]),
            "segment prefix, not string prefix"
        );
        assert_eq!(
            rom_folders(&s(&["C:\\r\\a.gba", "C:/r/sub/b.gba"]), &s(&["/extra"])),
            s(&["C:\\r", "/extra"])
        );
    }
}
