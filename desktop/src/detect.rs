//! Finds the desktop emulators Waystone knows (RetroArch, mGBA, melonDS, Lichii) on this PC, or
//! from an executable the user picked (never run: only its path, its dir and a `.app`'s
//! `Info.plist` are read), and proposes a source for each. The rules live in
//! `waystone_core::emulators`; this module probes the disk and logs.

use crate::config::{SyncTarget, WaystoneConfig};
use crate::helpers;
use crate::model::{DetectedSource, ProposedTarget};
use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use waystone_core::emulators::{
    Candidate, EmulatorKind, HostEnv, HostOs, Origin, bundle_root, executable_candidates,
    install_candidates, lpl_content_paths, parse_melonds_ini, parse_melonds_toml,
    parse_mgba_config, recognize_executable, rom_folders,
};
use waystone_core::model::{SaveKind, SystemId};
use waystone_core::retroarch::{DesktopDirs, SaveRoot, desktop_default_dirs, parse_desktop_layout};
use waystone_core::rom_systems::rom_system_for_file;
use waystone_core::title_index::is_title_id;

/// The picked executable is none of the emulators Waystone knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotAnEmulator {
    pub file_name: String,
}

impl NotAnEmulator {
    pub fn new(file_name: impl Into<String>) -> Self {
        Self {
            file_name: file_name.into(),
        }
    }
}

impl std::fmt::Display for NotAnEmulator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let supported: Vec<&str> = EmulatorKind::ALL.iter().map(|k| k.label()).collect();
        write!(
            f,
            "{} is not an emulator Waystone knows. Supported: {}.",
            self.file_name,
            supported.join(", ")
        )
    }
}

impl std::error::Error for NotAnEmulator {}

/// This machine's OS and the environment values the emulators' locations derive from.
pub fn host_env() -> HostEnv {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    HostEnv {
        os: if cfg!(windows) {
            HostOs::Windows
        } else if cfg!(target_os = "macos") {
            HostOs::MacOs
        } else {
            HostOs::Linux
        },
        home: dirs::home_dir().map(|h| h.to_string_lossy().into_owned()),
        appdata: var("APPDATA"),
        local_appdata: var("LOCALAPPDATA"),
        program_files: var("ProgramFiles"),
        program_files_x86: var("ProgramFiles(x86)"),
        system_drive: var("SystemDrive"),
        xdg_config_home: var("XDG_CONFIG_HOME"),
        xdg_data_home: var("XDG_DATA_HOME"),
    }
}

/// Every emulator installed on this PC, as a source to confirm (nothing is added).
pub fn detect_installed(config: &WaystoneConfig) -> Vec<DetectedSource> {
    detect_installed_in(&host_env(), config)
}

pub fn detect_installed_in(env: &HostEnv, config: &WaystoneConfig) -> Vec<DetectedSource> {
    log::info!("[detect] scan start os={:?}", env.os);
    let mut found: Vec<DetectedSource> = Vec::new();
    for kind in EmulatorKind::ALL {
        for cand in install_candidates(kind, env) {
            if !candidate_exists(&cand) {
                continue;
            }
            match propose(&cand, env, config) {
                Ok(d) => {
                    let key = |d: &DetectedSource| {
                        (
                            d.target.adapter.clone(),
                            d.target.path.clone(),
                            d.target.save_dir.clone(),
                        )
                    };
                    if found.iter().any(|f| key(f) == key(&d)) {
                        log::info!(
                            "[detect] {} via {} duplicates an earlier source: skipped",
                            kind.id(),
                            cand.origin.id()
                        );
                    } else {
                        found.push(d);
                    }
                }
                Err(e) => log::warn!("[detect] read {} failed: {e:#}", cand.path),
            }
        }
    }
    log::info!("[detect] scan done: {} source(s)", found.len());
    found
}

/// The emulator `path` is (an executable, a `.app` bundle, an AppImage…) and where it saves.
/// `Err(NotAnEmulator)` when it is none Waystone knows. The executable is never run nor read.
pub fn detect_from_executable(path: &Path, config: &WaystoneConfig) -> Result<DetectedSource> {
    detect_from_executable_in(path, &host_env(), config)
}

pub fn detect_from_executable_in(
    path: &Path,
    env: &HostEnv,
    config: &WaystoneConfig,
) -> Result<DetectedSource> {
    let path_str = path.to_string_lossy().into_owned();
    let root = PathBuf::from(bundle_root(&path_str));
    let exe_dir = root.parent().map(Path::to_path_buf).unwrap_or_default();
    let siblings = list_siblings(&exe_dir);
    let plist = info_plist(&root);
    let Some(kind) = recognize_executable(&path_str, &siblings, plist.as_deref()) else {
        log::info!(
            "[detect] executable {path_str}: not recognized (siblings={})",
            siblings.len()
        );
        let name = root
            .file_name()
            .map_or_else(|| path_str.clone(), |n| n.to_string_lossy().into_owned());
        return Err(NotAnEmulator::new(name).into());
    };
    log::info!("[detect] executable {path_str}: recognized {}", kind.id());
    let mut notes = Vec::new();
    for cand in executable_candidates(kind, &path_str, &siblings, env) {
        if !candidate_exists(&cand) {
            continue;
        }
        match propose(&cand, env, config) {
            Ok(mut d) => {
                notes.append(&mut d.notes);
                d.notes = notes;
                return Ok(d);
            }
            Err(e) => {
                log::warn!("[detect] read {} failed: {e:#}", cand.path);
                notes.push(format!("Could not read {}: {e:#}", display(&cand.path)));
            }
        }
    }
    let exe_dir = exe_dir.to_string_lossy().into_owned();
    Ok(default_proposal(
        kind,
        env,
        (!exe_dir.is_empty()).then_some(exe_dir.as_str()),
        config,
        notes,
    ))
}

/// Names in `dir` (dirs suffixed `/`), plus the entries of its `user/` and `portable/` dirs.
fn list_siblings(dir: &Path) -> Vec<String> {
    let entries = |d: &Path| -> Vec<(String, bool)> {
        match std::fs::read_dir(d) {
            Ok(rd) => rd
                .flatten()
                .map(|e| {
                    let is_dir = e.path().is_dir();
                    (e.file_name().to_string_lossy().into_owned(), is_dir)
                })
                .collect(),
            Err(e) => {
                log::warn!("[detect] list {} failed: {e}", d.display());
                Vec::new()
            }
        }
    };
    let name = |n: &str, is_dir: bool| {
        if is_dir {
            format!("{n}/")
        } else {
            n.to_string()
        }
    };
    let mut out = Vec::new();
    for (n, is_dir) in entries(dir) {
        out.push(name(&n, is_dir));
        if is_dir && (n == "user" || n == "portable") {
            out.extend(
                entries(&dir.join(&n))
                    .into_iter()
                    .map(|(inner, d)| format!("{n}/{}", name(&inner, d))),
            );
        }
    }
    out.sort();
    out
}

/// A `.app` bundle's `Info.plist` when it is XML text (a binary plist is ignored).
fn info_plist(root: &Path) -> Option<String> {
    let is_app = root
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("app"));
    if !is_app {
        return None;
    }
    let path = root.join("Contents/Info.plist");
    match std::fs::read_to_string(&path) {
        Ok(text) if !text.starts_with("bplist") => Some(text),
        Ok(_) => {
            log::info!("[detect] {} is a binary plist: ignored", path.display());
            None
        }
        Err(e) => {
            log::info!("[detect] read {} failed: {e}", path.display());
            None
        }
    }
}

fn candidate_exists(cand: &Candidate) -> bool {
    let p = Path::new(&cand.path);
    let exists = if cand.kind == EmulatorKind::Lichii {
        p.is_dir()
    } else {
        p.is_file()
    };
    log::info!(
        "[detect] {} candidate {} {}: {}",
        cand.kind.id(),
        cand.origin.id(),
        cand.path,
        if exists { "exists" } else { "missing" }
    );
    exists
}

/// A path as shown to the user: Windows separators on Windows.
fn display(path: &str) -> String {
    if cfg!(windows) {
        path.replace('/', "\\")
    } else {
        path.to_string()
    }
}

fn dir_of(path: &str) -> &str {
    path.rfind(['/', '\\']).map_or("", |i| &path[..i])
}

fn file_name_of(path: &str) -> &str {
    path.rfind(['/', '\\']).map_or(path, |i| &path[i + 1..])
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

/// Existing dirs only, in order.
fn existing_dirs(dirs: Vec<String>) -> Vec<String> {
    dirs.into_iter().filter(|d| Path::new(d).is_dir()).collect()
}

fn origin_label(kind: EmulatorKind, cand: &Candidate) -> String {
    match cand.origin {
        Origin::Portable => "Portable install next to the app".into(),
        Origin::Config => format!("{}'s settings ({})", kind.label(), file_name_of(&cand.path)),
        Origin::Flatpak => "Flatpak install".into(),
        Origin::Snap => "Snap install".into(),
        Origin::InstallDir => "Install folder".into(),
        Origin::Default => "Default location".into(),
    }
}

fn source_name(kind: EmulatorKind, origin: Origin) -> String {
    match origin {
        Origin::Flatpak => format!("{} (Flatpak)", kind.label()),
        Origin::Snap => format!("{} (Snap)", kind.label()),
        _ => kind.label().to_string(),
    }
}

fn no_rom_folder_note(from: &str) -> String {
    format!("No ROM folder in {from}: choose the folder holding your ROMs.")
}

/// What one emulator's files yield, in core's path form.
struct Found {
    target: ProposedTarget,
    rom_folders: Vec<String>,
    notes: Vec<String>,
}

fn rom_keyed(name: String, path: String, preset: &str, save_dir: Option<String>) -> ProposedTarget {
    ProposedTarget {
        name,
        path,
        adapter: "rom_keyed".into(),
        system: String::new(),
        preset: Some(preset.into()),
        save_dir,
    }
}

fn propose(cand: &Candidate, env: &HostEnv, config: &WaystoneConfig) -> Result<DetectedSource> {
    let name = source_name(cand.kind, cand.origin);
    let found = match cand.kind {
        EmulatorKind::RetroArch => propose_retroarch(cand, env, name)?,
        EmulatorKind::Mgba => propose_mgba(cand, name)?,
        EmulatorKind::MelonDs => propose_melonds(cand, name)?,
        EmulatorKind::Lichii => Found {
            target: ProposedTarget {
                name,
                path: cand.path.clone(),
                adapter: helpers::LICHII_ADAPTER.into(),
                system: "switch".into(),
                preset: None,
                save_dir: None,
            },
            rom_folders: Vec::new(),
            notes: Vec::new(),
        },
    };
    let d = finish(
        cand.kind,
        cand.origin,
        origin_label(cand.kind, cand),
        Some(cand.path.as_str()),
        found,
        config,
    );
    log::info!(
        "[detect] found {} via {} at {}, saves={}",
        cand.kind.id(),
        cand.origin.id(),
        cand.path,
        d.save_count.map_or("?".to_string(), |n| n.to_string())
    );
    Ok(d)
}

/// Content paths of every playlist in `dir` and `dir/builtin`.
fn playlist_content(dir: &str) -> (usize, Vec<String>) {
    let mut lists = 0;
    let mut out = Vec::new();
    for d in [PathBuf::from(dir), Path::new(dir).join("builtin")] {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lpl")))
            .collect();
        files.sort();
        for f in files {
            match read(&f) {
                Ok(text) => {
                    lists += 1;
                    out.extend(lpl_content_paths(&text));
                }
                Err(e) => log::warn!("[detect] read {} failed: {e:#}", f.display()),
            }
        }
    }
    (lists, out)
}

fn propose_retroarch(cand: &Candidate, env: &HostEnv, name: String) -> Result<Found> {
    let text = read(Path::new(&cand.path))?;
    let home = env.home.as_deref();
    let exe_dir = cand.exe_dir.as_deref();
    let (def_save, def_playlist) = desktop_default_dirs(env.os, dir_of(&cand.path), home, exe_dir);
    let ra = parse_desktop_layout(
        &text,
        &DesktopDirs {
            home,
            exe_dir,
            default_save_dir: def_save.as_deref(),
            default_playlist_dir: def_playlist.as_deref(),
        },
    );
    let (lists, content) = ra
        .playlist_dir
        .as_deref()
        .map(playlist_content)
        .unwrap_or_default();
    let extra: Vec<String> = ra.browser_dir.iter().cloned().collect();
    let roms = existing_dirs(rom_folders(&content, &extra));
    log::info!(
        "[detect] retroarch cfg {}: save root {:?}, playlists {} ({lists} read), rom folders {}",
        cand.path,
        ra.layout.root,
        ra.playlist_dir.as_deref().unwrap_or("none"),
        roms.len()
    );
    let path = roms.first().cloned().unwrap_or_default();
    let mut notes = Vec::new();
    let save_dir = match ra.layout.root {
        SaveRoot::Dir(d) if !d.is_empty() => Some(d),
        SaveRoot::Dir(_) => {
            notes.push(
                "RetroArch's save folder is relative to its app: choose RetroArch's app to resolve it."
                    .to_string(),
            );
            None
        }
        SaveRoot::ContentDir => (!path.is_empty()).then(|| path.clone()),
    };
    if path.is_empty() {
        notes.push(no_rom_folder_note("RetroArch's playlists"));
    }
    Ok(Found {
        target: rom_keyed(name, path, "retroarch", save_dir),
        rom_folders: roms,
        notes,
    })
}

/// The handheld system most of `recent` ROMs belong to (GBA when none).
fn mgba_system(recent: &[String]) -> SystemId {
    let order = [SystemId::Gba, SystemId::Gbc, SystemId::Gb];
    let count = |s: SystemId| {
        recent
            .iter()
            .filter(|r| rom_system_for_file(&r.replace('\\', "/")).is_some_and(|rs| rs.system == s))
            .count()
    };
    order
        .iter()
        .copied()
        .rev()
        .max_by_key(|s| count(*s))
        .filter(|s| count(*s) > 0)
        .unwrap_or(SystemId::Gba)
}

fn propose_mgba(cand: &Candidate, name: String) -> Result<Found> {
    let config_ini = read(Path::new(&cand.path))?;
    let qt_path = Path::new(dir_of(&cand.path)).join("qt.ini");
    let qt_ini = if qt_path.is_file() {
        read(&qt_path)
            .inspect_err(|e| log::warn!("[detect] read {} failed: {e:#}", qt_path.display()))
            .ok()
    } else {
        None
    };
    let cfg = parse_mgba_config(&config_ini, qt_ini.as_deref());
    let system = mgba_system(&cfg.recent);
    let mut notes = Vec::new();
    let (path, roms) = match &cfg.savegame_path {
        Some(p) => (p.clone(), Vec::new()),
        None => {
            let extra: Vec<String> = cfg.last_directory.iter().cloned().collect();
            let roms = existing_dirs(rom_folders(&cfg.recent, &extra));
            if roms.is_empty() {
                notes
                    .push("mGBA keeps saves next to the ROMs: choose your ROM folder.".to_string());
            }
            (roms.first().cloned().unwrap_or_default(), roms)
        }
    };
    log::info!(
        "[detect] mgba config {}: save folder {}, recent {}, system {}, rom folders {}",
        cand.path,
        cfg.savegame_path.as_deref().unwrap_or("next to the ROMs"),
        cfg.recent.len(),
        system.as_str(),
        roms.len()
    );
    Ok(Found {
        target: ProposedTarget {
            name,
            path,
            adapter: "mgba".into(),
            system: system.as_str().into(),
            preset: None,
            save_dir: None,
        },
        rom_folders: roms,
        notes,
    })
}

fn propose_melonds(cand: &Candidate, name: String) -> Result<Found> {
    let text = read(Path::new(&cand.path))?;
    let cfg = if cand.path.to_ascii_lowercase().ends_with(".ini") {
        parse_melonds_ini(&text)
    } else {
        parse_melonds_toml(&text)
    };
    let extra: Vec<String> = cfg.last_rom_folder.iter().cloned().collect();
    let roms = existing_dirs(rom_folders(&cfg.recent, &extra));
    log::info!(
        "[detect] melonds config {}: save folder {}, recent {}, rom folders {}",
        cand.path,
        cfg.save_file_path.as_deref().unwrap_or("next to the ROMs"),
        cfg.recent.len(),
        roms.len()
    );
    let path = roms.first().cloned().unwrap_or_default();
    let mut notes = Vec::new();
    if path.is_empty() {
        notes.push(no_rom_folder_note("melonDS's recent games"));
    }
    Ok(Found {
        target: rom_keyed(name, path, "melonds", cfg.save_file_path),
        rom_folders: roms,
        notes,
    })
}

/// A recognized emulator with nothing at any of its places: where it would save by default.
fn default_proposal(
    kind: EmulatorKind,
    env: &HostEnv,
    exe_dir: Option<&str>,
    config: &WaystoneConfig,
    mut notes: Vec<String>,
) -> DetectedSource {
    let first = install_candidates(kind, env).into_iter().next();
    let expected = first.as_ref().map(|c| c.path.clone()).unwrap_or_default();
    let name = kind.label().to_string();
    let target = match kind {
        EmulatorKind::RetroArch => {
            let (save, _) =
                desktop_default_dirs(env.os, dir_of(&expected), env.home.as_deref(), exe_dir);
            rom_keyed(name, String::new(), "retroarch", save)
        }
        EmulatorKind::Mgba => ProposedTarget {
            name,
            path: String::new(),
            adapter: "mgba".into(),
            system: SystemId::Gba.as_str().into(),
            preset: None,
            save_dir: None,
        },
        EmulatorKind::MelonDs => rom_keyed(name, String::new(), "melonds", None),
        EmulatorKind::Lichii => ProposedTarget {
            name,
            path: expected,
            adapter: helpers::LICHII_ADAPTER.into(),
            system: "switch".into(),
            preset: None,
            save_dir: None,
        },
    };
    notes.push(format!(
        "{} has not saved anything at its usual place yet. Check the folders below before adding.",
        kind.label()
    ));
    log::info!(
        "[detect] {} has nothing on disk: proposing its default location {}",
        kind.id(),
        target.save_dir.as_deref().unwrap_or(&target.path)
    );
    let mut d = finish(
        kind,
        Origin::Default,
        "Default location".into(),
        None,
        Found {
            target,
            rom_folders: Vec::new(),
            notes,
        },
        config,
    );
    d.save_count = None;
    d
}

fn sync_target(t: &ProposedTarget) -> SyncTarget {
    SyncTarget {
        save_dir: t.save_dir.as_ref().map(PathBuf::from),
        preset: t.preset.clone(),
        ..SyncTarget::plain(&t.name, Path::new(&t.path), &t.adapter, &t.system)
    }
}

/// Counts, flags and converts `found` to the DTO (display paths).
fn finish(
    kind: EmulatorKind,
    origin: Origin,
    origin_label: String,
    config_path: Option<&str>,
    found: Found,
    config: &WaystoneConfig,
) -> DetectedSource {
    let t = sync_target(&found.target);
    let save_count = count_saves(kind, &t);
    let already_added = already_added(&t, config);
    let p = found.target;
    DetectedSource {
        emulator: kind.id().into(),
        emulator_label: kind.label().into(),
        origin: origin.id().into(),
        origin_label,
        config_path: config_path.map(display),
        target: ProposedTarget {
            path: display(&p.path),
            save_dir: p.save_dir.as_deref().map(display),
            ..p
        },
        rom_folders: found.rom_folders.iter().map(|r| display(r)).collect(),
        save_count,
        already_added,
        notes: found.notes,
    }
}

fn count_saves(kind: EmulatorKind, t: &SyncTarget) -> Option<usize> {
    if t.path.as_os_str().is_empty() {
        return None;
    }
    let counted = if helpers::is_rom_keyed(&t.adapter) {
        helpers::rom_pairings(t).map(|ps| ps.iter().filter(|p| !p.save_paths.is_empty()).count())
    } else if helpers::is_lichii(&t.adapter) {
        lichii_title_count(&t.path)
    } else {
        helpers::load_target_saves(t).map(|saves| {
            saves
                .iter()
                .filter(|s| s.id.kind != SaveKind::SaveState)
                .count()
        })
    };
    counted
        .inspect_err(|e| {
            log::warn!(
                "[detect] count {} saves in {} failed: {e:#}",
                kind.id(),
                t.path.display()
            )
        })
        .ok()
}

/// Distinct title ids with a save dir under Lichii's `nand/user/save` (both layouts).
fn lichii_title_count(data_dir: &Path) -> Result<usize> {
    let root = data_dir.join(helpers::LICHII_SAVE_ROOT);
    let mut titles = BTreeSet::new();
    for file in helpers::walkdir(&root)? {
        let Ok(rel) = file.strip_prefix(&root) else {
            continue;
        };
        let Some(dirs) = rel.parent() else { continue };
        for c in dirs.components() {
            let c = c.as_os_str().to_string_lossy();
            if is_title_id(&c) && c != "0000000000000000" {
                titles.insert(c.to_ascii_lowercase());
            }
        }
    }
    Ok(titles.len())
}

fn same_path(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// A configured target syncs the same folders already.
fn already_added(t: &SyncTarget, config: &WaystoneConfig) -> bool {
    config.targets.iter().any(|c| {
        c.adapter == t.adapter
            && same_path(&c.path, &t.path)
            && (!helpers::is_rom_keyed(&t.adapter)
                || match (&c.save_dir, &t.save_dir) {
                    (None, None) => true,
                    (Some(a), Some(b)) => same_path(a, b),
                    _ => false,
                })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::validate_sync_target;

    fn write(p: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    fn s(p: &Path) -> String {
        p.to_str().unwrap().to_string()
    }

    fn linux_env(tmp: &Path) -> HostEnv {
        HostEnv {
            os: HostOs::Linux,
            home: Some(s(&tmp.join("home"))),
            ..HostEnv::default()
        }
    }

    fn windows_env(tmp: &Path) -> HostEnv {
        HostEnv {
            os: HostOs::Windows,
            home: Some(s(&tmp.join("home"))),
            appdata: Some(s(&tmp.join("AppData/Roaming"))),
            local_appdata: Some(s(&tmp.join("AppData/Local"))),
            ..HostEnv::default()
        }
    }

    fn macos_env(tmp: &Path) -> HostEnv {
        HostEnv {
            os: HostOs::MacOs,
            home: Some(s(&tmp.join("home"))),
            ..HostEnv::default()
        }
    }

    fn assert_valid(d: &DetectedSource) {
        assert!(!d.target.path.is_empty(), "{d:?}");
        validate_sync_target(&sync_target(&d.target)).unwrap();
    }

    /// A Linux RetroArch whose cfg points at `~/.config/retroarch/{saves,playlists}`, with one GBA
    /// ROM in a playlist and its save.
    fn linux_retroarch(tmp: &Path) {
        let ra = tmp.join("home/.config/retroarch");
        write(
            &ra.join("retroarch.cfg"),
            b"savefile_directory = \"~/.config/retroarch/saves\"\nplaylist_directory = \"~/.config/retroarch/playlists\"\n",
        );
        let rom = tmp.join("roms/gba/a.gba");
        write(&rom, b"rom");
        write(
            &ra.join("playlists/GBA.lpl"),
            format!(r#"{{"items":[{{"path":"{}"}}]}}"#, s(&rom)).as_bytes(),
        );
        write(&ra.join("saves/a.srm"), b"save");
    }

    #[test]
    fn linux_retroarch_config_is_proposed_with_its_saves_and_rom_folder() {
        let tmp = tempfile::tempdir().unwrap();
        linux_retroarch(tmp.path());
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        assert_eq!(found.len(), 1, "{found:?}");
        let d = &found[0];
        assert_eq!(d.emulator, "retroarch");
        assert_eq!(d.emulator_label, "RetroArch");
        assert_eq!(d.origin, "config");
        assert_eq!(d.origin_label, "RetroArch's settings (retroarch.cfg)");
        assert_eq!(
            d.config_path.as_deref(),
            Some(s(&tmp.path().join("home/.config/retroarch/retroarch.cfg")).as_str())
        );
        assert_eq!(d.target.name, "RetroArch");
        assert_eq!(d.target.adapter, "rom_keyed");
        assert_eq!(d.target.preset.as_deref(), Some("retroarch"));
        assert_eq!(
            d.target.save_dir.as_deref(),
            Some(s(&tmp.path().join("home/.config/retroarch/saves")).as_str())
        );
        let roms = s(&tmp.path().join("roms/gba"));
        assert_eq!(d.target.path, roms);
        assert_eq!(d.rom_folders, vec![roms]);
        assert_eq!(d.save_count, Some(1));
        assert!(!d.already_added);
        assert_valid(d);
    }

    #[test]
    fn a_configured_target_with_the_same_folders_is_already_added() {
        let tmp = tempfile::tempdir().unwrap();
        linux_retroarch(tmp.path());
        let config = WaystoneConfig {
            targets: vec![SyncTarget {
                save_dir: Some(tmp.path().join("home/.config/retroarch/saves")),
                preset: Some("retroarch".into()),
                ..SyncTarget::plain("Mine", &tmp.path().join("roms/gba"), "rom_keyed", "")
            }],
            ..WaystoneConfig::default()
        };
        let found = detect_installed_in(&linux_env(tmp.path()), &config);
        assert!(found[0].already_added);

        let other_saves = WaystoneConfig {
            targets: vec![SyncTarget {
                save_dir: Some(tmp.path().join("elsewhere")),
                ..config.targets[0].clone()
            }],
            ..WaystoneConfig::default()
        };
        let found = detect_installed_in(&linux_env(tmp.path()), &other_saves);
        assert!(
            !found[0].already_added,
            "another save dir is another source"
        );
    }

    #[test]
    fn flatpak_retroarch_is_named_after_its_sandbox() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            &tmp.path()
                .join("home/.var/app/org.libretro.RetroArch/config/retroarch/retroarch.cfg"),
            b"",
        );
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].origin, "flatpak");
        assert_eq!(found[0].origin_label, "Flatpak install");
        assert_eq!(found[0].target.name, "RetroArch (Flatpak)");
        assert_eq!(
            found[0].target.save_dir.as_deref(),
            Some(
                s(&tmp
                    .path()
                    .join("home/.var/app/org.libretro.RetroArch/config/retroarch/saves"))
                .as_str()
            ),
            "the default save dir sits next to the cfg"
        );
        assert_eq!(found[0].target.path, "");
        assert_eq!(found[0].save_count, None);
        assert!(
            found[0].notes.contains(
                &"No ROM folder in RetroArch's playlists: choose the folder holding your ROMs."
                    .to_string()
            ),
            "{:?}",
            found[0].notes
        );
    }

    #[test]
    fn windows_mgba_with_a_save_folder_is_an_mgba_source() {
        let tmp = tempfile::tempdir().unwrap();
        let saves = tmp.path().join("mgba-saves");
        write(
            &tmp.path().join("AppData/Roaming/mGBA/config.ini"),
            format!("[ports.qt]\nsavegamePath={}\n", s(&saves)).as_bytes(),
        );
        write(&saves.join("Pokemon.sav"), b"save");
        let found = detect_installed_in(&windows_env(tmp.path()), &WaystoneConfig::default());
        assert_eq!(found.len(), 1, "{found:?}");
        let d = &found[0];
        assert_eq!(d.emulator, "mgba");
        assert_eq!(d.origin_label, "mGBA's settings (config.ini)");
        assert_eq!(d.target.adapter, "mgba");
        assert_eq!(d.target.system, "gba");
        assert_eq!(d.target.path, s(&saves));
        assert_eq!(d.target.preset, None);
        assert_eq!(d.target.save_dir, None);
        assert_eq!(d.save_count, Some(1));
        assert_valid(d);
    }

    #[test]
    fn mgba_without_a_save_folder_takes_the_system_and_folder_of_its_recent_roms() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("home/.config/mgba");
        let gb = tmp.path().join("gb");
        write(&gb.join("Tetris.gb"), b"rom");
        write(&gb.join("Tetris.sav"), b"save");
        write(&cfg.join("config.ini"), b"[ports.qt]\nsavegamePath=\n");
        write(
            &cfg.join("qt.ini"),
            format!(
                "[mru]\n0={}\n1={}\n",
                s(&gb.join("Tetris.gb")),
                s(&gb.join("Mario.gb"))
            )
            .as_bytes(),
        );
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        let d = &found[0];
        assert_eq!(d.target.system, "gb");
        assert_eq!(d.target.path, s(&gb));
        assert_eq!(d.rom_folders, vec![s(&gb)]);
        assert_eq!(d.save_count, Some(1));
        assert_valid(d);
    }

    #[test]
    fn mgba_with_no_rom_folder_asks_for_one() {
        let tmp = tempfile::tempdir().unwrap();
        write(&tmp.path().join("home/.config/mgba/config.ini"), b"");
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        let d = &found[0];
        assert_eq!(d.target.path, "");
        assert_eq!(d.target.system, "gba");
        assert_eq!(d.save_count, None);
        assert_eq!(
            d.notes,
            vec!["mGBA keeps saves next to the ROMs: choose your ROM folder.".to_string()]
        );
    }

    #[test]
    fn macos_melonds_is_a_rom_keyed_source_on_its_last_rom_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let ds = tmp.path().join("ds");
        write(
            &tmp.path()
                .join("home/Library/Preferences/melonDS/melonDS.toml"),
            format!("LastROMFolder = \"{}\"\n", s(&ds)).as_bytes(),
        );
        write(&ds.join("game.nds"), b"rom");
        write(&ds.join("game.sav"), b"save");
        let found = detect_installed_in(&macos_env(tmp.path()), &WaystoneConfig::default());
        assert_eq!(found.len(), 1, "{found:?}");
        let d = &found[0];
        assert_eq!(d.emulator, "melonds");
        assert_eq!(d.origin_label, "melonDS's settings (melonDS.toml)");
        assert_eq!(d.target.adapter, "rom_keyed");
        assert_eq!(d.target.preset.as_deref(), Some("melonds"));
        assert_eq!(d.target.save_dir, None);
        assert_eq!(d.target.path, s(&ds));
        assert_eq!(d.save_count, Some(1));
        assert_valid(d);
    }

    #[test]
    fn lichii_data_dir_counts_its_games() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("home/.local/share/lichii");
        write(
            &data.join(
                "nand/user/save/0000000000000000/0123456789abcdef0123456789abcdef/0100000000010000/file.bin",
            ),
            b"save",
        );
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        assert_eq!(found.len(), 1, "{found:?}");
        let d = &found[0];
        assert_eq!(d.emulator, "lichii");
        assert_eq!(d.origin, "default");
        assert_eq!(d.origin_label, "Default location");
        assert_eq!(d.target.adapter, "lichii");
        assert_eq!(d.target.system, "switch");
        assert_eq!(d.target.path, s(&data));
        assert!(d.rom_folders.is_empty());
        assert_eq!(d.save_count, Some(1));
        assert_valid(d);
    }

    #[test]
    fn nothing_installed_finds_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("home")).unwrap();
        for env in [
            linux_env(tmp.path()),
            windows_env(tmp.path()),
            macos_env(tmp.path()),
        ] {
            assert!(detect_installed_in(&env, &WaystoneConfig::default()).is_empty());
        }
    }

    #[test]
    fn a_cfg_that_is_a_directory_is_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("home/.config/retroarch/retroarch.cfg")).unwrap();
        assert!(detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default()).is_empty());
    }

    #[test]
    fn portable_windows_retroarch_resolves_its_relative_save_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Emu/RetroArch-Win64");
        write(&dir.join("retroarch.exe"), b"");
        write(
            &dir.join("retroarch.cfg"),
            b"savefile_directory = \":\\saves\"\n",
        );
        let d = detect_from_executable_in(
            &dir.join("retroarch.exe"),
            &windows_env(tmp.path()),
            &WaystoneConfig::default(),
        )
        .unwrap();
        assert_eq!(d.emulator, "retroarch");
        assert_eq!(d.origin, "portable");
        assert_eq!(d.origin_label, "Portable install next to the app");
        assert_eq!(
            d.target.save_dir.as_deref(),
            Some(s(&dir.join("saves")).as_str())
        );
    }

    #[test]
    fn portable_lichii_uses_its_user_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Emu/lichii");
        write(&dir.join("lichii.exe"), b"");
        std::fs::create_dir_all(dir.join("user/nand")).unwrap();
        let d = detect_from_executable_in(
            &dir.join("lichii.exe"),
            &windows_env(tmp.path()),
            &WaystoneConfig::default(),
        )
        .unwrap();
        assert_eq!(d.emulator, "lichii");
        assert_eq!(d.origin, "portable");
        assert_eq!(d.target.path, s(&dir.join("user")));
        assert_eq!(d.save_count, Some(0));
        assert_valid(&d);
    }

    #[test]
    fn a_renamed_melonds_is_recognized_by_its_config() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("x");
        write(&dir.join("emu.exe"), b"");
        write(&dir.join("melonDS.toml"), b"");
        let d = detect_from_executable_in(
            &dir.join("emu.exe"),
            &windows_env(tmp.path()),
            &WaystoneConfig::default(),
        )
        .unwrap();
        assert_eq!(d.emulator, "melonds");
        assert_eq!(d.origin, "portable");
        assert_eq!(
            d.config_path.as_deref(),
            Some(s(&dir.join("melonDS.toml")).as_str())
        );
    }

    #[test]
    fn an_unknown_executable_is_not_an_emulator() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("x/notepad.exe");
        write(&exe, b"");
        let err =
            detect_from_executable_in(&exe, &windows_env(tmp.path()), &WaystoneConfig::default())
                .unwrap_err();
        assert!(err.downcast_ref::<NotAnEmulator>().is_some());
        assert_eq!(
            err.to_string(),
            "notepad.exe is not an emulator Waystone knows. Supported: RetroArch, mGBA, melonDS, Lichii."
        );
    }

    #[test]
    fn a_recognized_executable_with_nothing_saved_proposes_the_default_location() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("bin/retroarch");
        write(&exe, b"");
        let d = detect_from_executable_in(&exe, &linux_env(tmp.path()), &WaystoneConfig::default())
            .unwrap();
        assert_eq!(d.emulator, "retroarch");
        assert_eq!(d.origin, "default");
        assert_eq!(d.origin_label, "Default location");
        assert_eq!(
            d.target.save_dir.as_deref(),
            Some(s(&tmp.path().join("home/.config/retroarch/saves")).as_str())
        );
        assert_eq!(d.save_count, None);
        assert!(
            d.notes.contains(
                &"RetroArch has not saved anything at its usual place yet. Check the folders below before adding."
                    .to_string()
            ),
            "{:?}",
            d.notes
        );
    }

    #[test]
    fn a_mac_app_bundle_is_recognized_from_its_info_plist() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("Applications/Emu.app");
        write(&app.join("Contents/MacOS/Emu"), b"");
        write(
            &app.join("Contents/Info.plist"),
            b"<?xml version=\"1.0\"?><plist><dict><key>CFBundleIdentifier</key><string>com.endrift.mgba</string></dict></plist>",
        );
        let d = detect_from_executable_in(
            &app.join("Contents/MacOS/Emu"),
            &macos_env(tmp.path()),
            &WaystoneConfig::default(),
        )
        .unwrap();
        assert_eq!(d.emulator, "mgba");
        assert_eq!(d.origin, "default");
    }
}
