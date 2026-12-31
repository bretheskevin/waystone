//! Finds the desktop emulators Waystone knows (RetroArch, mGBA, melonDS, Lichii) on this PC, or
//! from an executable the user picked (never run: only its path, its dir and a `.app`'s
//! `Info.plist` are read), and proposes a source for each. The rules live in
//! `waystone_core::emulators`; this module probes the disk and logs.

use crate::config::{SyncTarget, WaystoneConfig};
use crate::helpers;
use crate::model::{DetectedSource, FolderLayout, TargetInput, system_names, target_from_input};
use anyhow::{Context, Result};
use std::collections::{BTreeSet, VecDeque};
use std::fs::ReadDir;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use waystone_core::adapters::lichii::LEGACY_ROOT as LICHII_LEGACY_ROOT;
use waystone_core::emulators::{
    Candidate, EmulatorKind, HostEnv, HostOs, MGBA_QT_INI, Origin, SIBLING_SUBDIRS, bundle_root,
    dir_name, executable_candidates, file_name, install_candidates, lpl_content_paths,
    parse_melonds_ini, parse_melonds_toml, parse_mgba_config, recognize_executable, rom_folders,
};
use waystone_core::folder_detect::{MAX_DEPTH as FOLDER_MAX_DEPTH, detect_layout};
use waystone_core::model::{RawFile, RawTree, SaveKind, SystemId};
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
fn host_env() -> HostEnv {
    let var = |k: &str| helpers::non_empty(std::env::var(k).ok());
    HostEnv {
        os: if cfg!(windows) {
            HostOs::Windows
        } else if cfg!(target_os = "macos") {
            HostOs::MacOs
        } else {
            HostOs::Linux
        },
        home: helpers::home_dir_text(),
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

fn detect_installed_in(env: &HostEnv, config: &WaystoneConfig) -> Vec<DetectedSource> {
    log::info!("[detect] scan start os={:?}", env.os);
    let mut found: Vec<DetectedSource> = Vec::new();
    for kind in EmulatorKind::ALL {
        let mut read_origins: Vec<Origin> = Vec::new();
        for cand in install_candidates(kind, env) {
            if cand.origin != Origin::InstallDir && read_origins.contains(&cand.origin) {
                log::info!(
                    "[detect] {} candidate {} {}: skipped, the emulator reads an earlier one",
                    kind.id(),
                    cand.origin.id(),
                    cand.path
                );
                continue;
            }
            let Some(proposed) = propose_existing(&cand, env, config) else {
                continue;
            };
            read_origins.push(cand.origin);
            let Ok(d) = proposed else {
                continue;
            };
            if found.iter().any(|f| same_install(f, &d)) {
                log::info!(
                    "[detect] {} via {} duplicates an earlier source: skipped",
                    kind.id(),
                    cand.origin.id()
                );
            } else {
                found.push(d);
            }
        }
    }
    log::info!("[detect] scan done: {} source(s)", found.len());
    found
}

/// Two installs of one emulator that would sync the same folders (two that point at no folder yet
/// are not the same; two emulators sharing a ROM folder are both offered).
fn same_install(a: &DetectedSource, b: &DetectedSource) -> bool {
    a.emulator == b.emulator
        && (!a.target.path.is_empty() || a.target.save_dir.is_some())
        && same_folders(
            &target_from_input(a.target.clone(), None),
            &target_from_input(b.target.clone(), None),
        )
}

/// `a` and `b` sync the same saves with the same adapter: two rom-keyed sources with an emulator
/// save dir each by that dir (whatever their ROM folders), any other pair by their folder.
fn same_folders(a: &SyncTarget, b: &SyncTarget) -> bool {
    if a.adapter != b.adapter {
        return false;
    }
    if !helpers::is_rom_keyed(&a.adapter) {
        return helpers::same_path(&a.path, &b.path);
    }
    match (&a.save_dir, &b.save_dir) {
        (Some(x), Some(y)) => helpers::same_path(x, y),
        (None, None) => helpers::same_path(&a.path, &b.path),
        _ => false,
    }
}

/// The emulator `path` is (an executable, a `.app` bundle, an AppImage…) and where it saves.
/// `Err(NotAnEmulator)` when it is none Waystone knows. The executable is never run nor read.
pub fn detect_from_executable(path: &Path, config: &WaystoneConfig) -> Result<DetectedSource> {
    detect_from_executable_in(path, &host_env(), config)
}

fn detect_from_executable_in(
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
    log::info!(
        "[detect] executable {path_str}: recognized {} (siblings={})",
        kind.id(),
        siblings.len()
    );
    let mut notes = Vec::new();
    let candidates = executable_candidates(kind, &path_str, &siblings, env);
    for cand in &candidates {
        match propose_existing(cand, env, config) {
            None => {}
            Some(Ok(mut d)) => {
                notes.append(&mut d.notes);
                d.notes = notes;
                return Ok(d);
            }
            Some(Err(e)) => {
                notes.push(format!(
                    "Could not read {}: {}",
                    display(&cand.path),
                    e.root_cause()
                ));
            }
        }
    }
    let exe_dir = exe_dir.to_string_lossy().into_owned();
    Ok(default_proposal(
        kind,
        env,
        candidates.iter().find(|c| c.origin != Origin::Portable),
        (!exe_dir.is_empty()).then_some(exe_dir.as_str()),
        config,
        notes,
    ))
}

/// What `path` holds, from a bounded walk of its names (nothing read).
pub fn detect_folder_layout(path: &Path) -> FolderLayout {
    let shown = path.display();
    log::info!("[detect] folder layout {shown}: start");
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            log::info!("[detect] folder layout {shown}: missing (not a folder)");
            return FolderLayout::Missing;
        }
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            log::info!("[detect] folder layout {shown}: missing ({e})");
            return FolderLayout::Missing;
        }
        Err(e) => {
            log::warn!("[detect] folder layout {shown}: failed (err={e})");
            return FolderLayout::Unreadable {
                error: e.to_string(),
            };
        }
    }
    let listing = match FolderListing::walk(path) {
        Ok(l) => l,
        Err(e) => {
            log::warn!("[detect] folder layout {shown}: failed (err={e})");
            return FolderLayout::Unreadable {
                error: e.to_string(),
            };
        }
    };
    let entries = listing.files.len() + listing.dirs.len();
    match detect_layout(&listing.files, &listing.dirs) {
        Some(g) => {
            let systems = system_names(&g.systems);
            log::info!(
                "[detect] folder layout {shown}: detected adapter={} systems=[{}] beside_roms={} \
                 (entries={entries}, capped={})",
                g.adapter,
                systems.join(","),
                g.saves_beside_roms,
                listing.capped
            );
            FolderLayout::Detected {
                adapter: g.adapter.to_string(),
                systems,
                saves_beside_roms: g.saves_beside_roms,
            }
        }
        None => {
            log::info!(
                "[detect] folder layout {shown}: empty (entries={entries}, capped={})",
                listing.capped
            );
            FolderLayout::Empty
        }
    }
}

/// Most entries a folder-layout walk lists before it stops.
const FOLDER_WALK_MAX_ENTRIES: usize = 20_000;

/// Files and dirs under a folder, relative and `/`-separated, down to [`FOLDER_MAX_DEPTH`].
#[derive(Default)]
struct FolderListing {
    files: Vec<String>,
    dirs: Vec<String>,
    capped: bool,
}

impl FolderListing {
    /// Err only when `root` itself cannot be listed; a nested dir that fails is skipped. Symlinked
    /// dirs are not followed. A dir is opened only when its turn comes, so one handle is open at a
    /// time whatever the number of subdirs. Breadth first: a capped walk still has every shallow
    /// level, where the layout rules look (`_nds/TWiLightMenu`, `nand/user/save`, title dirs).
    fn walk(root: &Path) -> std::io::Result<Self> {
        let mut out = Self::default();
        let mut subdirs = VecDeque::new();
        let mut next = Some((std::fs::read_dir(root)?, String::new(), 1));
        while let Some((rd, prefix, depth)) = next.take() {
            for entry in rd.flatten() {
                if out.files.len() + out.dirs.len() >= FOLDER_WALK_MAX_ENTRIES {
                    out.capped = true;
                    return Ok(out);
                }
                let rel = format!("{prefix}{}", entry.file_name().to_string_lossy());
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    if depth < FOLDER_MAX_DEPTH {
                        subdirs.push_back((entry.path(), format!("{rel}/"), depth + 1));
                    }
                    out.dirs.push(rel);
                } else if kind.is_file() || entry.path().is_file() {
                    out.files.push(rel);
                }
            }
            next = Self::open_next(&mut subdirs);
        }
        Ok(out)
    }

    /// The next of `subdirs` that opens; those that fail are logged and skipped.
    fn open_next(
        subdirs: &mut VecDeque<(PathBuf, String, usize)>,
    ) -> Option<(ReadDir, String, usize)> {
        while let Some((dir, prefix, depth)) = subdirs.pop_front() {
            match std::fs::read_dir(&dir) {
                Ok(rd) => return Some((rd, prefix, depth)),
                Err(e) => log::warn!("[detect] list {} failed, skipped: {e}", dir.display()),
            }
        }
        None
    }
}

/// Names in `dir` (dirs suffixed `/`), plus the entries of its [`SIBLING_SUBDIRS`].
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
        if is_dir && SIBLING_SUBDIRS.contains(&n.as_str()) {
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
    let text = std::fs::read(&path)
        .map_err(anyhow::Error::from)
        .and_then(|bytes| {
            if bytes.starts_with(b"bplist") {
                anyhow::bail!("binary plist");
            }
            Ok(String::from_utf8(bytes)?)
        });
    match text {
        Ok(text) => {
            log::info!("[detect] read {} ({} bytes)", path.display(), text.len());
            Some(text)
        }
        Err(e) => {
            log::info!("[detect] {} ignored: {e}", path.display());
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

/// What `cand` proposes, `None` when nothing is there; a failed read is logged.
fn propose_existing(
    cand: &Candidate,
    env: &HostEnv,
    config: &WaystoneConfig,
) -> Option<Result<DetectedSource>> {
    candidate_exists(cand).then(|| {
        propose(cand, env, config)
            .inspect_err(|e| log::warn!("[detect] read {} failed: {e:#}", cand.path))
    })
}

/// A path as shown to the user: Windows separators on Windows.
fn display(path: &str) -> String {
    if cfg!(windows) {
        path.replace('/', "\\")
    } else {
        path.to_string()
    }
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

/// [`read`] for a file that only adds to a proposal: a failure is logged and gives `None`.
fn read_optional(path: &Path) -> Option<String> {
    read(path)
        .inspect_err(|e| log::warn!("[detect] read {} failed: {e:#}", path.display()))
        .ok()
}

/// The existing folders holding `recent` ROMs, plus `hint`, best first ([`rom_folders`]), and the
/// best one (`""` when none). A `hint` that is a filesystem root or the home dir is ignored: every
/// ROM folder would fold into it, and counting its saves would walk it whole.
fn rom_folder_choice(
    recent: &[String],
    hint: Option<&str>,
    home: Option<&str>,
) -> (String, Vec<String>) {
    let hint = hint.filter(|h| {
        let dir = Path::new(h);
        let broad = dir.parent().is_none()
            || home.is_some_and(|home| helpers::same_path(dir, Path::new(home)));
        if broad {
            log::info!("[detect] rom folder hint {h} ignored: a root or the home dir");
        }
        !broad
    });
    let extra: Vec<String> = hint.map(String::from).into_iter().collect();
    let roms: Vec<String> = rom_folders(recent, &extra)
        .into_iter()
        .filter(|d| Path::new(d).is_dir())
        .collect();
    (roms.first().cloned().unwrap_or_default(), roms)
}

/// `path`: the config file or data dir it was found at.
fn origin_label(kind: EmulatorKind, origin: Origin, path: &str) -> String {
    match origin {
        Origin::Portable => "Portable install next to the app".into(),
        Origin::Config => format!("{}'s settings ({})", kind.label(), file_name(path)),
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

/// The note asking for a ROM folder when none was found in `from` (`path` empty).
fn no_rom_folder_note(path: &str, from: &str) -> Option<String> {
    path.is_empty()
        .then(|| format!("No ROM folder in {from}: choose the folder holding your ROMs."))
}

/// What one emulator's files yield, in core's path form.
struct Found {
    target: TargetInput,
    rom_folders: Vec<String>,
    notes: Vec<String>,
}

fn rom_keyed(name: String, path: String, preset: &str, save_dir: Option<String>) -> TargetInput {
    TargetInput {
        name,
        path,
        adapter: "rom_keyed".into(),
        system: String::new(),
        preset: Some(preset.into()),
        save_dir,
        profile: None,
    }
}

fn mgba_target(name: String, path: String, system: SystemId) -> TargetInput {
    TargetInput {
        name,
        path,
        adapter: "mgba".into(),
        system: system.as_str().into(),
        preset: None,
        save_dir: None,
        profile: None,
    }
}

fn lichii_target(name: String, data_dir: String) -> TargetInput {
    TargetInput {
        name,
        path: data_dir,
        adapter: helpers::LICHII_ADAPTER.into(),
        system: helpers::fixed_system(helpers::LICHII_ADAPTER)
            .unwrap_or_default()
            .into(),
        preset: None,
        save_dir: None,
        profile: None,
    }
}

fn propose(cand: &Candidate, env: &HostEnv, config: &WaystoneConfig) -> Result<DetectedSource> {
    let name = source_name(cand.kind, cand.origin);
    let found = match cand.kind {
        EmulatorKind::RetroArch => propose_retroarch(cand, env, name)?,
        EmulatorKind::Mgba => propose_mgba(cand, env, name)?,
        EmulatorKind::MelonDs => propose_melonds(cand, env, name)?,
        EmulatorKind::Lichii => Found {
            target: lichii_target(name, cand.path.clone()),
            rom_folders: Vec::new(),
            notes: Vec::new(),
        },
    };
    let d = finish(
        cand.kind,
        cand.origin,
        origin_label(cand.kind, cand.origin, &cand.path),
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
        let rd = match std::fs::read_dir(&d) {
            Ok(rd) => rd,
            Err(e) => {
                log::info!("[detect] list playlists in {} failed: {e}", d.display());
                continue;
            }
        };
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lpl")))
            .collect();
        files.sort();
        for text in files.iter().filter_map(|f| read_optional(f)) {
            lists += 1;
            out.extend(lpl_content_paths(&text));
        }
    }
    (lists, out)
}

/// RetroArch's preset needs a save folder, which `savefiles_in_content_dir` makes the ROM folder.
const CONTENT_DIR_NOTE: &str =
    "RetroArch keeps saves next to the ROMs: use your ROM folder as its save folder too.";

fn propose_retroarch(cand: &Candidate, env: &HostEnv, name: String) -> Result<Found> {
    let text = read(Path::new(&cand.path))?;
    let home = env.home.as_deref();
    let exe_dir = cand.exe_dir.as_deref();
    let (def_save, def_playlist) = desktop_default_dirs(&cand.path, env, exe_dir);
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
    let (path, roms) = rom_folder_choice(&content, ra.browser_dir.as_deref(), home);
    log::info!(
        "[detect] retroarch cfg {}: save root {:?}, playlists {} ({lists} read), rom folders {}",
        cand.path,
        ra.layout.root,
        ra.playlist_dir.as_deref().unwrap_or("none"),
        roms.len()
    );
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
        SaveRoot::ContentDir if path.is_empty() => {
            notes.push(CONTENT_DIR_NOTE.to_string());
            None
        }
        SaveRoot::ContentDir => Some(path.clone()),
    };
    notes.extend(no_rom_folder_note(&path, "RetroArch's playlists"));
    Ok(Found {
        target: rom_keyed(name, path, "retroarch", save_dir),
        rom_folders: roms,
        notes,
    })
}

/// The handheld system most of `recent` ROMs belong to (`.gbc` ROMs are Game Boy ones), GBA when
/// none or on a tie.
fn mgba_system(recent: &[String]) -> SystemId {
    let count = |s: SystemId| {
        recent
            .iter()
            .filter(|r| rom_system_for_file(file_name(r)).is_some_and(|rs| rs.system == s))
            .count()
    };
    if count(SystemId::Gb) > count(SystemId::Gba) {
        SystemId::Gb
    } else {
        SystemId::Gba
    }
}

fn propose_mgba(cand: &Candidate, env: &HostEnv, name: String) -> Result<Found> {
    let config_ini = read(Path::new(&cand.path))?;
    let qt_path = Path::new(dir_name(&cand.path)).join(MGBA_QT_INI);
    let qt_ini = qt_path.is_file().then(|| read_optional(&qt_path)).flatten();
    let cfg = parse_mgba_config(&config_ini, qt_ini.as_deref());
    let system = mgba_system(&cfg.recent);
    let mut notes = Vec::new();
    let (path, roms) = match &cfg.savegame_path {
        Some(p) => (p.clone(), Vec::new()),
        None => {
            let choice = rom_folder_choice(
                &cfg.recent,
                cfg.last_directory.as_deref(),
                env.home.as_deref(),
            );
            if choice.0.is_empty() {
                notes
                    .push("mGBA keeps saves next to the ROMs: choose your ROM folder.".to_string());
            }
            choice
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
        target: mgba_target(name, path, system),
        rom_folders: roms,
        notes,
    })
}

fn propose_melonds(cand: &Candidate, env: &HostEnv, name: String) -> Result<Found> {
    let text = read(Path::new(&cand.path))?;
    let cfg = if cand.path.to_ascii_lowercase().ends_with(".ini") {
        parse_melonds_ini(&text)
    } else {
        parse_melonds_toml(&text)
    };
    let (path, roms) = rom_folder_choice(
        &cfg.recent,
        cfg.last_rom_folder.as_deref(),
        env.home.as_deref(),
    );
    log::info!(
        "[detect] melonds config {}: save folder {}, recent {}, rom folders {}",
        cand.path,
        cfg.save_file_path.as_deref().unwrap_or("next to the ROMs"),
        cfg.recent.len(),
        roms.len()
    );
    let notes = no_rom_folder_note(&path, "melonDS's recent games")
        .into_iter()
        .collect();
    Ok(Found {
        target: rom_keyed(name, path, "melonds", cfg.save_file_path),
        rom_folders: roms,
        notes,
    })
}

/// A recognized emulator with nothing at any of its places: where it would save by default.
/// `usual`: the place it would create first (its sandbox's for a Flatpak or Snap launcher).
fn default_proposal(
    kind: EmulatorKind,
    env: &HostEnv,
    usual: Option<&Candidate>,
    exe_dir: Option<&str>,
    config: &WaystoneConfig,
    mut notes: Vec<String>,
) -> DetectedSource {
    let expected = usual.map(|c| c.path.clone()).unwrap_or_default();
    let name = kind.label().to_string();
    let target = match kind {
        EmulatorKind::RetroArch => {
            let (save, _) = desktop_default_dirs(&expected, env, exe_dir);
            rom_keyed(name, String::new(), "retroarch", save)
        }
        EmulatorKind::Mgba => mgba_target(name, String::new(), SystemId::Gba),
        EmulatorKind::MelonDs => rom_keyed(name, String::new(), "melonds", None),
        EmulatorKind::Lichii => lichii_target(name, expected),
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
    finish(
        kind,
        Origin::Default,
        origin_label(kind, Origin::Default, ""),
        None,
        Found {
            target,
            rom_folders: Vec::new(),
            notes,
        },
        config,
    )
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
    let t = target_from_input(found.target.clone(), None);
    let save_count = count_saves(kind, &t);
    let already_added = already_added(&t, &found.rom_folders, config);
    let p = found.target;
    DetectedSource {
        emulator: kind.id().into(),
        emulator_label: kind.label().into(),
        origin: origin.id().into(),
        origin_label,
        config_path: config_path.map(display),
        target: TargetInput {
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
    if !t.path.is_dir() {
        log::info!(
            "[detect] {} saves not counted: no folder at {:?}",
            kind.id(),
            t.path
        );
        return None;
    }
    let counted = if helpers::is_rom_keyed(&t.adapter) {
        helpers::rom_pairings(t).map(|ps| ps.iter().filter(|p| !p.save_paths.is_empty()).count())
    } else if helpers::is_lichii(&t.adapter) {
        lichii_title_count(&t.path)
    } else {
        folder_save_count(t)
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

/// The saves (not save states) a folder adapter finds in `t`, from file names only: an mGBA
/// source on a ROM folder never reads its ROMs.
fn folder_save_count(t: &SyncTarget) -> Result<usize> {
    let adapter = helpers::make_adapter(&t.adapter, helpers::parse_system(&t.system)?)?;
    let files = helpers::rel_listing(&t.path)?
        .into_iter()
        .map(|path| RawFile {
            path,
            content: Vec::new(),
        })
        .collect();
    Ok(adapter
        .normalize(&RawTree { files })
        .iter()
        .filter(|s| s.id.kind != SaveKind::SaveState)
        .count())
}

/// Distinct title ids with a save dir under Lichii's `nand/user/save` (both layouts).
fn lichii_title_count(data_dir: &Path) -> Result<usize> {
    let mut titles = BTreeSet::new();
    for rel in helpers::rel_listing(&data_dir.join(helpers::LICHII_SAVE_ROOT))? {
        let Some((dirs, _)) = rel.rsplit_once('/') else {
            continue;
        };
        for c in dirs.split('/') {
            if is_title_id(c) && c != LICHII_LEGACY_ROOT {
                titles.insert(c.to_ascii_lowercase());
            }
        }
    }
    Ok(titles.len())
}

/// A configured target syncs the same folders already, or `t` on another of the ROM folders the
/// detection offers (the one the user picked; a save dir that is the ROM folder follows it).
fn already_added(t: &SyncTarget, rom_folders: &[String], config: &WaystoneConfig) -> bool {
    let saves_next_to_roms = t.save_dir.as_deref() == Some(t.path.as_path());
    let on_offered_folder = |c: &SyncTarget| {
        rom_folders.iter().any(|f| {
            let path = PathBuf::from(f);
            let save_dir = if saves_next_to_roms {
                Some(path.clone())
            } else {
                t.save_dir.clone()
            };
            same_folders(
                c,
                &SyncTarget {
                    path,
                    save_dir,
                    ..t.clone()
                },
            )
        })
    };
    config
        .targets
        .iter()
        .any(|c| same_folders(c, t) || on_offered_folder(c))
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
        validate_sync_target(&target_from_input(d.target.clone(), None)).unwrap();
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
    fn a_home_or_root_rom_folder_hint_never_swallows_the_rom_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let nds = home.join("roms/nds");
        write(&nds.join("a.nds"), b"rom");
        let cfg = home.join(".config/melonDS/melonDS.toml");
        let env = linux_env(tmp.path());
        let with_hint = |hint: &str| {
            write(
                &cfg,
                format!(
                    "LastROMFolder = \"{hint}\"\nRecentROM = [\"{}\"]\n",
                    s(&nds.join("a.nds"))
                )
                .as_bytes(),
            );
            detect_installed_in(&env, &WaystoneConfig::default())
        };
        for hint in [s(&home), "/".to_string()] {
            let found = with_hint(&hint);
            assert_eq!(found[0].target.path, s(&nds), "{hint}");
            assert_eq!(found[0].rom_folders, vec![s(&nds)], "{hint}");
        }
        let parent = s(&home.join("roms"));
        assert_eq!(
            with_hint(&parent)[0].target.path,
            parent,
            "a narrower hint still gathers its ROM folders"
        );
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

        let other_roms = WaystoneConfig {
            targets: vec![SyncTarget {
                path: tmp.path().join("elsewhere/roms"),
                ..config.targets[0].clone()
            }],
            ..WaystoneConfig::default()
        };
        let found = detect_installed_in(&linux_env(tmp.path()), &other_roms);
        assert!(
            found[0].already_added,
            "the emulator's save dir is synced already, on another ROM folder"
        );
    }

    #[test]
    fn a_source_on_another_offered_rom_folder_is_already_added() {
        let tmp = tempfile::tempdir().unwrap();
        let (gba, nds) = (tmp.path().join("gba"), tmp.path().join("nds"));
        write(&gba.join("a.gba"), b"rom");
        write(&gba.join("b.gba"), b"rom");
        write(&nds.join("c.nds"), b"rom");
        write(
            &tmp.path().join("home/.config/melonDS/melonDS.toml"),
            format!(
                "RecentROM = [\"{}\", \"{}\", \"{}\"]\n",
                s(&gba.join("a.gba")),
                s(&gba.join("b.gba")),
                s(&nds.join("c.nds"))
            )
            .as_bytes(),
        );
        let on_nds = WaystoneConfig {
            targets: vec![SyncTarget {
                preset: Some("melonds".into()),
                ..SyncTarget::plain("DS", &nds, "rom_keyed", "")
            }],
            ..WaystoneConfig::default()
        };
        let found = detect_installed_in(&linux_env(tmp.path()), &on_nds);
        assert_eq!(found[0].target.path, s(&gba));
        assert_eq!(found[0].rom_folders, vec![s(&gba), s(&nds)]);
        assert!(found[0].already_added);

        let elsewhere = WaystoneConfig {
            targets: vec![SyncTarget {
                path: tmp.path().join("other"),
                ..on_nds.targets[0].clone()
            }],
            ..WaystoneConfig::default()
        };
        let found = detect_installed_in(&linux_env(tmp.path()), &elsewhere);
        assert!(!found[0].already_added);
    }

    #[test]
    fn saves_in_the_content_dir_follow_the_offered_rom_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let (gba, nds) = (tmp.path().join("gba"), tmp.path().join("nds"));
        let roms = [gba.join("a.gba"), gba.join("b.gba"), nds.join("c.nds")];
        for rom in &roms {
            write(rom, b"rom");
        }
        let ra = tmp.path().join("home/.config/retroarch");
        write(
            &ra.join("retroarch.cfg"),
            b"savefiles_in_content_dir = \"true\"\n",
        );
        let items: Vec<String> = roms
            .iter()
            .map(|r| format!(r#"{{"path":"{}"}}"#, s(r)))
            .collect();
        write(
            &ra.join("playlists/All.lpl"),
            format!(r#"{{"items":[{}]}}"#, items.join(",")).as_bytes(),
        );
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        assert_eq!(found[0].target.path, s(&gba));
        assert_eq!(found[0].target.save_dir.as_deref(), Some(s(&gba).as_str()));
        assert!(!found[0].already_added);

        let on_nds = WaystoneConfig {
            targets: vec![SyncTarget {
                preset: Some("retroarch".into()),
                save_dir: Some(nds.clone()),
                ..SyncTarget::plain("DS", &nds, "rom_keyed", "")
            }],
            ..WaystoneConfig::default()
        };
        let found = detect_installed_in(&linux_env(tmp.path()), &on_nds);
        assert!(found[0].already_added, "{:?}", found[0]);
    }

    #[test]
    fn saves_in_the_content_dir_without_a_rom_folder_say_where_saves_go() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            &tmp.path().join("home/.config/retroarch/retroarch.cfg"),
            b"savefiles_in_content_dir = \"true\"\n",
        );
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        assert_eq!(found[0].target.path, "");
        assert_eq!(found[0].target.save_dir, None);
        assert!(
            found[0].notes.contains(
                &"RetroArch keeps saves next to the ROMs: use your ROM folder as its save folder too."
                    .to_string()
            ),
            "{:?}",
            found[0].notes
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
    fn an_unreadable_config_falls_back_to_the_default_location_and_says_why() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Emu/RetroArch");
        write(&dir.join("retroarch.exe"), b"");
        write(
            &dir.join("retroarch.cfg"),
            b"savefile_directory = \"\xff\"\n",
        );
        let d = detect_from_executable_in(
            &dir.join("retroarch.exe"),
            &windows_env(tmp.path()),
            &WaystoneConfig::default(),
        )
        .unwrap();
        assert_eq!(d.origin, "default");
        assert_eq!(
            d.notes[0],
            format!(
                "Could not read {}: stream did not contain valid UTF-8",
                s(&dir.join("retroarch.cfg"))
            )
        );
    }

    #[test]
    fn a_flatpak_launcher_with_nothing_saved_proposes_its_sandbox_location() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp
            .path()
            .join("var/lib/flatpak/exports/bin/org.libretro.RetroArch");
        write(&exe, b"");
        let d = detect_from_executable_in(&exe, &linux_env(tmp.path()), &WaystoneConfig::default())
            .unwrap();
        assert_eq!(d.origin, "default");
        assert_eq!(
            d.target.save_dir.as_deref(),
            Some(
                s(&tmp
                    .path()
                    .join("home/.var/app/org.libretro.RetroArch/config/retroarch/saves"))
                .as_str()
            )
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

    #[test]
    fn only_the_config_file_an_install_reads_is_proposed() {
        let tmp = tempfile::tempdir().unwrap();
        let (new, old) = (tmp.path().join("ds"), tmp.path().join("old-ds"));
        std::fs::create_dir_all(&new).unwrap();
        std::fs::create_dir_all(&old).unwrap();
        let cfg = tmp.path().join("home/.config/melonDS");
        write(
            &cfg.join("melonDS.toml"),
            format!("LastROMFolder = \"{}\"\n", s(&new)).as_bytes(),
        );
        write(
            &cfg.join("melonDS.ini"),
            format!("LastROMFolder={}\n", s(&old)).as_bytes(),
        );
        write(
            &tmp.path().join("home/.config/retroarch/retroarch.cfg"),
            b"savefile_directory = \"/xdg-saves\"\n",
        );
        write(
            &tmp.path().join("home/.retroarch.cfg"),
            b"savefile_directory = \"/legacy-saves\"\n",
        );
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        let configs: Vec<&str> = found
            .iter()
            .filter_map(|d| d.config_path.as_deref())
            .collect();
        assert_eq!(
            configs,
            [
                s(&tmp.path().join("home/.config/retroarch/retroarch.cfg")),
                s(&cfg.join("melonDS.toml"))
            ]
        );
        assert_eq!(found[1].target.path, s(&new));
    }

    #[test]
    fn a_legacy_home_cfg_saves_under_the_xdg_retroarch_dir_by_default() {
        let tmp = tempfile::tempdir().unwrap();
        write(&tmp.path().join("home/.retroarch.cfg"), b"");
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        assert_eq!(
            found[0].config_path.as_deref(),
            Some(s(&tmp.path().join("home/.retroarch.cfg")).as_str())
        );
        assert_eq!(
            found[0].target.save_dir.as_deref(),
            Some(s(&tmp.path().join("home/.config/retroarch/saves")).as_str())
        );
    }

    #[test]
    fn two_installs_without_any_folder_are_both_proposed() {
        let tmp = tempfile::tempdir().unwrap();
        write(&tmp.path().join("home/.config/mgba/config.ini"), b"");
        write(
            &tmp.path()
                .join("home/.var/app/io.mgba.mGBA/config/mgba/config.ini"),
            b"",
        );
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        let names: Vec<&str> = found.iter().map(|d| d.target.name.as_str()).collect();
        assert_eq!(names, ["mGBA", "mGBA (Flatpak)"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_second_install_on_the_same_folders_is_proposed_once() {
        let tmp = tempfile::tempdir().unwrap();
        let saves = tmp.path().join("saves");
        std::fs::create_dir_all(&saves).unwrap();
        let link = tmp.path().join("saves-link");
        std::os::unix::fs::symlink(&saves, &link).unwrap();
        write(
            &tmp.path().join("home/.config/mgba/config.ini"),
            format!("[ports.qt]\nsavegamePath={}\n", s(&saves)).as_bytes(),
        );
        write(
            &tmp.path()
                .join("home/.var/app/io.mgba.mGBA/config/mgba/config.ini"),
            format!("[ports.qt]\nsavegamePath={}\n", s(&link)).as_bytes(),
        );
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        let names: Vec<&str> = found.iter().map(|d| d.target.name.as_str()).collect();
        assert_eq!(names, ["mGBA"]);
    }

    #[test]
    fn two_emulators_on_one_rom_folder_are_both_proposed() {
        let tmp = tempfile::tempdir().unwrap();
        let nds = tmp.path().join("roms/nds");
        write(&nds.join("a.nds"), b"rom");
        write(
            &tmp.path().join("home/.config/retroarch/retroarch.cfg"),
            format!(
                "savefile_directory = \":/saves\"\nrgui_browser_directory = \"{}\"\n",
                s(&nds)
            )
            .as_bytes(),
        );
        write(
            &tmp.path().join("home/.config/melonDS/melonDS.toml"),
            format!("LastROMFolder = \"{}\"\n", s(&nds)).as_bytes(),
        );
        let found = detect_installed_in(&linux_env(tmp.path()), &WaystoneConfig::default());
        let proposed: Vec<(&str, &str, Option<&str>)> = found
            .iter()
            .map(|d| {
                let t = &d.target;
                (d.emulator.as_str(), t.path.as_str(), t.save_dir.as_deref())
            })
            .collect();
        let nds = s(&nds);
        assert_eq!(
            proposed,
            [
                ("retroarch", nds.as_str(), None),
                ("melonds", nds.as_str(), None)
            ]
        );
    }

    #[test]
    fn mgba_system_follows_most_recent_roms_and_prefers_gba_on_a_tie() {
        let v = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(mgba_system(&[]), SystemId::Gba);
        assert_eq!(
            mgba_system(&v(&["/r/a.gb", "/r/b.gb", "/r/c.gba"])),
            SystemId::Gb
        );
        assert_eq!(
            mgba_system(&v(&["/r/a.gbc", "/r/b.gbc", "/r/c.gba"])),
            SystemId::Gb
        );
        assert_eq!(mgba_system(&v(&["/r/a.gba", "/r/b.gbc"])), SystemId::Gba);
    }

    fn detected(adapter: &str, systems: &[&str], beside: bool) -> FolderLayout {
        FolderLayout::Detected {
            adapter: adapter.into(),
            systems: systems.iter().map(|s| s.to_string()).collect(),
            saves_beside_roms: beside,
        }
    }

    #[test]
    fn folder_layout_missing_path() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            detect_folder_layout(&tmp.path().join("nope")),
            FolderLayout::Missing
        );
    }

    #[test]
    fn folder_layout_file_path_is_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("x.gba");
        write(&f, b"rom");
        assert_eq!(detect_folder_layout(&f), FolderLayout::Missing);
    }

    #[test]
    fn folder_layout_empty_dir() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(detect_folder_layout(tmp.path()), FolderLayout::Empty);
    }

    #[test]
    fn folder_layout_jksv() {
        let tmp = tempfile::tempdir().unwrap();
        write(&tmp.path().join("Game/main/save.dat"), b"s");
        assert_eq!(
            detect_folder_layout(tmp.path()),
            detected("jksv", &["switch"], false)
        );
    }

    #[test]
    fn folder_layout_lichii_from_empty_save_root() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("nand/user/save")).unwrap();
        assert_eq!(
            detect_folder_layout(tmp.path()),
            detected("lichii", &["switch"], false)
        );
    }

    #[test]
    fn folder_layout_rom_folder_with_save_beside() {
        let tmp = tempfile::tempdir().unwrap();
        write(&tmp.path().join("Game.gba"), b"rom");
        write(&tmp.path().join("Game.sav"), b"sav");
        assert_eq!(
            detect_folder_layout(tmp.path()),
            detected("rom_keyed", &[], true)
        );
    }

    #[test]
    fn folder_layout_ignores_entries_deeper_than_max_depth() {
        let tmp = tempfile::tempdir().unwrap();
        write(&tmp.path().join("a/b/c/d/e/x.gba"), b"rom");
        assert_eq!(detect_folder_layout(tmp.path()), FolderLayout::Empty);
    }

    #[test]
    fn folder_listing_walks_every_subdir() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..300 {
            write(&tmp.path().join(format!("Game {i}/main/save.dat")), b"s");
        }
        let listing = FolderListing::walk(tmp.path()).unwrap();
        assert_eq!(listing.files.len(), 300);
        assert_eq!(listing.dirs.len(), 600);
        assert!(!listing.capped);
    }

    #[test]
    fn folder_listing_lists_shallow_levels_first() {
        let tmp = tempfile::tempdir().unwrap();
        for deep in ["a/b/c", "z/y/x"] {
            std::fs::create_dir_all(tmp.path().join(deep)).unwrap();
        }
        let listing = FolderListing::walk(tmp.path()).unwrap();
        let depths: Vec<usize> = listing.dirs.iter().map(|d| d.split('/').count()).collect();
        assert!(depths.is_sorted(), "{:?}", listing.dirs);
    }

    #[cfg(unix)]
    #[test]
    fn folder_layout_unlistable_folder_is_unreadable() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let locked = tmp.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        // root reads any folder: nothing to check there.
        let listable = std::fs::read_dir(&locked).is_ok();
        let found = detect_folder_layout(&locked);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        if !listable {
            assert!(
                matches!(found, FolderLayout::Unreadable { .. }),
                "{found:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn folder_layout_under_an_unsearchable_folder_is_unreadable() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let locked = tmp.path().join("locked");
        std::fs::create_dir_all(locked.join("saves")).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let searchable = std::fs::metadata(locked.join("saves")).is_ok();
        let found = detect_folder_layout(&locked.join("saves"));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        if !searchable {
            assert!(
                matches!(found, FolderLayout::Unreadable { .. }),
                "{found:?}"
            );
        }
    }
}
