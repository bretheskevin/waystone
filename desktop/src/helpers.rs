use crate::config::SyncTarget;
use anyhow::{Context, Result};
use chrono::Utc;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use waystone_core::adapters::Adapter;
pub use waystone_core::adapters::lichii::{
    ADAPTER_ID as LICHII_ADAPTER, PROFILES_PATH as LICHII_PROFILES_PATH,
    SAVE_ROOT as LICHII_SAVE_ROOT, SIZE_FILE as LICHII_SIZE_FILE,
};
use waystone_core::adapters::lichii::{
    DATA_DIR_NAME as LICHII_XDG_NAME, LichiiAdapter, LichiiProfile, parse_profiles,
};
use waystone_core::adapters::lichii_games::{SCAN_CACHE_REL, installed_base_title_ids};
use waystone_core::adapters::rom_keyed::{RomKeyedAdapter, rom_keyed_to_native_flavored};
use waystone_core::crc32::Crc32;
use waystone_core::emulators::{XDG_DATA_FALLBACK, xdg_dir};
use waystone_core::model::{NormalizedSave, RawFile, RawTree, SystemId};
pub use waystone_core::rom_flavor::EXTERNAL_SAVE_ROOT as EXTERNAL_PREFIX;
use waystone_core::rom_flavor::SaveFlavor;
use waystone_core::rom_id::{ROM_HEADER_LEN, display_name, needs_full_hash, rom_identity};
use waystone_core::rom_pair::{RomPairing, pair_roms_external};
use waystone_core::rom_systems::base_name;
use waystone_core::title_index::is_title_id;

pub fn is_rom_keyed(adapter: &str) -> bool {
    matches!(adapter, "rom_keyed" | "twilight")
}

/// The emulator presets (`presets::PRESETS`) describe ROM-folder layouts: only `rom_keyed` takes one.
pub fn uses_presets(adapter: &str) -> bool {
    adapter == "rom_keyed"
}

pub fn is_lichii(adapter: &str) -> bool {
    adapter == LICHII_ADAPTER
}

/// `s` unless it is empty.
pub fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|v| !v.is_empty())
}

/// The user's home dir as text, the form `waystone_core::emulators` takes paths in.
pub fn home_dir_text() -> Option<String> {
    dirs::home_dir().map(|h| h.to_string_lossy().into_owned())
}

/// `a` and `b` are the same path as given, or resolve to the same existing path.
pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// The one system an adapter syncs, when it is tied to one (Lichii is a Switch emulator).
pub fn fixed_system(adapter: &str) -> Option<&'static str> {
    is_lichii(adapter).then_some("switch")
}

/// Short form of a content hash for logs and listings; the whole hash when it is shorter.
pub fn short_hash(hash: &str) -> &str {
    hash.get(..12).unwrap_or(hash)
}

pub fn parse_system(s: &str) -> Result<SystemId> {
    SystemId::parse(s).ok_or_else(|| anyhow::anyhow!("unknown system: {}", s))
}

pub fn make_adapter(name: &str, system: SystemId) -> Result<Box<dyn Adapter>> {
    match name {
        "jksv" => Ok(Box::new(waystone_core::adapters::jksv::JksvAdapter::new(
            system,
        ))),
        "mgba" => Ok(Box::new(waystone_core::adapters::mgba::MgbaAdapter::new(
            system,
        ))),
        name if is_rom_keyed(name) => {
            anyhow::bail!("[roms] '{name}' is per-ROM; use load_rom_keyed_saves / restore_target")
        }
        LICHII_ADAPTER => {
            anyhow::bail!(
                "[saves] 'lichii' needs its data dir and title map; use load_target_saves"
            )
        }
        "checkpoint" => Ok(Box::new(
            waystone_core::adapters::checkpoint::CheckpointAdapter::new(system),
        )),
        other => anyhow::bail!("unknown adapter: {}", other),
    }
}

#[derive(Debug, Clone)]
pub struct LocalRom {
    pub system: SystemId,
    pub rom_path: PathBuf,
    pub rom_file_name: String,
    pub rom_id: String,
    pub display_name: String,
    pub save_dir: PathBuf,
    pub save_paths: Vec<PathBuf>,
    pub flavor: SaveFlavor,
}

/// Header bytes + identity; streams a full-file CRC32 only when core asks for it.
pub fn rom_identity_of_file(system: SystemId, path: &Path) -> Result<(String, Vec<u8>)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f =
        std::fs::File::open(path).with_context(|| format!("[roms] open {}", path.display()))?;
    let mut header = Vec::with_capacity(ROM_HEADER_LEN);
    (&mut f)
        .take(ROM_HEADER_LEN as u64)
        .read_to_end(&mut header)
        .with_context(|| format!("[roms] read header {}", path.display()))?;
    let crc = if needs_full_hash(system, &header) {
        f.seek(SeekFrom::Start(0))?;
        let mut c = Crc32::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = f
                .read(&mut buf)
                .with_context(|| format!("[roms] hash {}", path.display()))?;
            if n == 0 {
                break;
            }
            c.update(&buf[..n]);
        }
        Some(c.finish())
    } else {
        None
    };
    let id = rom_identity(system, &header, crc)
        .with_context(|| format!("[roms] no identity for {}", path.display()))?;
    Ok((id, header))
}

/// Files of the external save dir at depth 0 and 1, as `@saves/<rel>` (Android CompositeRomFileSource).
fn external_listing(save_dir: &Path) -> Result<Vec<String>> {
    Ok(rel_listing(save_dir)?
        .into_iter()
        .filter(|rel| rel.matches('/').count() <= 1)
        .map(|rel| format!("{EXTERNAL_PREFIX}/{rel}"))
        .collect())
}

/// Every file under `dir`, relative to it with `/` separators.
pub fn rel_listing(dir: &Path) -> Result<Vec<String>> {
    Ok(walkdir(dir)?
        .iter()
        .filter_map(|p| p.strip_prefix(dir).ok())
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .collect())
}

pub fn resolve_rom_rel(root: &Path, save_dir: Option<&Path>, rel: &str) -> PathBuf {
    let external = rel
        .strip_prefix(EXTERNAL_PREFIX)
        .filter(|rest| rest.is_empty() || rest.starts_with('/'));
    match (save_dir, external) {
        (Some(dir), Some(rest)) => dir.join(rest.trim_start_matches('/')),
        _ => root.join(rel),
    }
}

pub fn scan_target_roms(target: &SyncTarget) -> Result<Vec<LocalRom>> {
    scan_target_roms_where(target, |_| true)
}

/// The ROMs of a rom-keyed `target` paired with their saves, by file name only (nothing read).
pub fn rom_pairings(target: &SyncTarget) -> Result<Vec<RomPairing>> {
    let root = target.path.as_path();
    let mut rels = rel_listing(root).with_context(|| format!("[roms] walk {}", root.display()))?;
    if let Some(dir) = target.save_dir.as_deref() {
        rels.extend(
            external_listing(dir)
                .with_context(|| format!("[roms] walk save dir {}", dir.display()))?,
        );
    }
    Ok(pair_roms_external(&rels, target.external_flavor()))
}

/// `scan_target_roms` limited to the systems `keep` accepts (others are neither read nor hashed).
pub fn scan_target_roms_where(
    target: &SyncTarget,
    keep: impl Fn(SystemId) -> bool,
) -> Result<Vec<LocalRom>> {
    let root = target.path.as_path();
    let save_dir = target.save_dir.as_deref();
    let mut roms = Vec::new();
    for pairing in rom_pairings(target)?.into_iter().filter(|p| keep(p.system)) {
        let rom_file_name = base_name(&pairing.rom_path).to_string();
        let rom_path = root.join(&pairing.rom_path);
        let (rom_id, header) = rom_identity_of_file(pairing.system, &rom_path)?;
        roms.push(LocalRom {
            system: pairing.system,
            rom_path,
            display_name: display_name(pairing.system, &header, &rom_file_name),
            rom_file_name,
            rom_id,
            save_dir: resolve_rom_rel(root, save_dir, &pairing.save_dir),
            save_paths: pairing
                .save_paths
                .iter()
                .map(|s| resolve_rom_rel(root, save_dir, s))
                .collect(),
            flavor: pairing.flavor,
        });
    }
    log::info!(
        "[roms] scan {}: {} ROM(s){}",
        root.display(),
        roms.len(),
        save_dir.map_or(String::new(), |d| format!(
            " (external saves {})",
            d.display()
        ))
    );
    Ok(roms)
}

fn load_rom_saves(target: &SyncTarget) -> Result<Vec<NormalizedSave>> {
    let mut saves = Vec::new();
    for rom in scan_target_roms(target)? {
        if rom.save_paths.is_empty() {
            continue;
        }
        let mut files = Vec::new();
        for p in &rom.save_paths {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .with_context(|| format!("[roms] non-UTF-8 save name {}", p.display()))?;
            let content =
                std::fs::read(p).with_context(|| format!("[roms] read save {}", p.display()))?;
            files.push(RawFile {
                path: name.to_string(),
                content,
            });
        }
        let mtime = newest_mtime(rom.save_paths.iter().filter_map(|p| modified(p)));
        let adapter =
            RomKeyedAdapter::new(rom.system, rom.rom_id, rom.display_name, rom.rom_file_name)
                .with_flavor(rom.flavor);
        let mut rom_saves = adapter.normalize(&RawTree { files });
        for s in &mut rom_saves {
            s.mtime = mtime.clone();
        }
        saves.extend(rom_saves);
    }
    Ok(saves)
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Newest of `times` as a head mtime; "" when no time is known.
pub fn newest_mtime(times: impl Iterator<Item = std::time::SystemTime>) -> String {
    times
        .max()
        .map(|t| waystone_sync::orchestration::format_mtime(t.into()))
        .unwrap_or_default()
}

/// Raw files plus each file's modification time (parallel vector).
fn read_source_tree_timed(path: &Path) -> Result<(RawTree, Vec<Option<std::time::SystemTime>>)> {
    let mut files = Vec::new();
    let mut times = Vec::new();
    for entry in walkdir(path)? {
        let rel = entry.strip_prefix(path)?.to_string_lossy().to_string();
        files.push(RawFile {
            path: rel,
            content: std::fs::read(&entry)?,
        });
        times.push(modified(&entry));
    }
    Ok((RawTree { files }, times))
}

/// Folder adapters lose file identity: match each save's files back to raw files by (len, crc32).
/// Falls back to the newest file of the whole tree when nothing matches.
fn stamp_folder_mtimes(
    saves: &mut [NormalizedSave],
    raw: &RawTree,
    times: &[Option<std::time::SystemTime>],
) {
    let key = |c: &[u8]| (c.len(), waystone_core::crc32::crc32(c));
    let raw_keys: Vec<_> = raw.files.iter().map(|f| key(&f.content)).collect();
    let tree_newest = newest_mtime(times.iter().flatten().copied());
    for save in saves {
        let keys: Vec<_> = save.files.iter().map(|(_, c)| key(c)).collect();
        // A key shared by several raw files (e.g. two blank saves) is ambiguous: take its oldest
        // time, so a borrowed mtime can only make newest-wins favour the remote.
        let matched = newest_mtime(keys.iter().filter_map(|k| {
            raw_keys
                .iter()
                .zip(times)
                .filter(|(rk, _)| *rk == k)
                .filter_map(|(_, t)| *t)
                .min()
        }));
        save.mtime = if matched.is_empty() {
            tree_newest.clone()
        } else {
            matched
        };
    }
}

/// Load and normalize the saves of `target` (folder adapters or per-ROM pairing, with save flavor).
///
/// The `Box<dyn Adapter>` is created and dropped inside this function so the
/// returned `Vec<NormalizedSave>` is `Send`. A missing or empty `source`
/// directory normalizes to zero saves, not an error.
pub fn load_target_saves(target: &SyncTarget) -> Result<Vec<NormalizedSave>> {
    if is_rom_keyed(&target.adapter) {
        return load_rom_saves(target);
    }
    if is_lichii(&target.adapter) {
        return load_lichii_saves(target, &lichii_titles(target, &cached_titles()));
    }
    let system = parse_system(&target.system)?;
    let adapter = make_adapter(&target.adapter, system)?;
    let (raw, times) = read_source_tree_timed(&target.path)?;
    let mut saves = adapter.normalize(&raw);
    stamp_folder_mtimes(&mut saves, &raw, &times);
    Ok(saves)
}

/// The save of `target` whose group key is `group_key`.
pub fn find_target_save(target: &SyncTarget, group_key: &str) -> Result<NormalizedSave> {
    load_target_saves(target)?
        .into_iter()
        .find(|s| s.group_key == group_key)
        .ok_or_else(|| anyhow::anyhow!("save '{group_key}' not found in target"))
}

const TITLE_CACHE_FILE: &str = "switch.json";

/// Local copy of the merged Switch title index (`{TID: name}`), refreshed by each run with a
/// session; `None` (logged) when the config dir is unknown.
pub fn title_cache_path() -> Option<PathBuf> {
    crate::config::WaystoneConfig::config_dir()
        .map(|dir| dir.join("titles").join(TITLE_CACHE_FILE))
        .inspect_err(|e| log::warn!("[titles] no title cache path: {e:#}"))
        .ok()
}

/// A missing or unreadable cache is an empty map (logged): syncing then relies on `titles` overrides.
pub fn read_title_cache(path: &Path) -> BTreeMap<String, String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            log::info!("[titles] no title cache at {} yet", path.display());
            return BTreeMap::new();
        }
        Err(e) => {
            log::warn!("[titles] read title cache {} failed: {e}", path.display());
            return BTreeMap::new();
        }
    };
    match serde_json::from_slice::<BTreeMap<String, String>>(&bytes) {
        Ok(map) => {
            log::info!(
                "[titles] title cache {}: {} title(s)",
                path.display(),
                map.len()
            );
            map
        }
        Err(e) => {
            log::warn!("[titles] title cache {} unreadable: {e}", path.display());
            BTreeMap::new()
        }
    }
}

pub fn cached_titles() -> BTreeMap<String, String> {
    title_cache_path()
        .map(|p| read_title_cache(&p))
        .unwrap_or_default()
}

/// Title id -> name for a `lichii` target: the cached index, overridden by the target's `titles`.
/// Keys that are not 16-hex title ids are dropped: they become save dir paths.
pub fn lichii_titles(
    target: &SyncTarget,
    cache: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    cache
        .iter()
        .chain(&target.titles)
        .filter_map(|(tid, name)| {
            if is_title_id(tid) {
                return Some((tid.to_ascii_uppercase(), name.clone()));
            }
            log::warn!(
                "[titles] {}: ignoring invalid title id {tid:?}",
                target.name
            );
            None
        })
        .collect()
}

/// Every used profile slot of the Lichii data dir's `profiles.dat`, in slot order.
pub fn read_lichii_profiles(data_dir: &Path) -> Result<Vec<LichiiProfile>> {
    let path = data_dir.join(LICHII_PROFILES_PATH);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            log::warn!("[saves] lichii: no profiles.dat at {}", path.display());
            anyhow::bail!(
                "[saves] lichii: no profiles.dat at {} -- launch Lichii once",
                path.display()
            );
        }
        Err(e) => {
            log::warn!("[saves] lichii: read {} failed: {e}", path.display());
            return Err(e).with_context(|| format!("[saves] lichii: read {}", path.display()));
        }
    };
    let profiles = parse_profiles(&bytes);
    log::info!(
        "[saves] lichii: {} profile(s) in {}",
        profiles.len(),
        path.display()
    );
    Ok(profiles)
}

/// The profile of `profiles` whose raw uuid hex is `id` (any case).
pub fn find_lichii_profile<'a>(
    profiles: &'a [LichiiProfile],
    id: &str,
) -> Option<&'a LichiiProfile> {
    profiles
        .iter()
        .find(|p| p.raw_id().eq_ignore_ascii_case(id))
}

/// The Lichii profile a target syncs: `profile` (raw uuid hex, any case), or the first used slot
/// of `profiles.dat` when None.
pub fn lichii_profile(data_dir: &Path, profile: Option<&str>) -> Result<LichiiProfile> {
    let profiles = read_lichii_profiles(data_dir)?;
    let picked = match profile {
        None => profiles.first().cloned(),
        Some(id) => {
            let Some(found) = find_lichii_profile(&profiles, id).cloned() else {
                log::warn!("[saves] lichii: profile {id} not in profiles.dat");
                anyhow::bail!("[saves] lichii: profile {id} not in profiles.dat");
            };
            Some(found)
        }
    };
    let Some(picked) = picked else {
        let path = data_dir.join(LICHII_PROFILES_PATH);
        log::warn!("[saves] lichii: no user profile in {}", path.display());
        anyhow::bail!(
            "[saves] lichii: no user profile in {} -- create one in Lichii",
            path.display()
        );
    };
    log::info!(
        "[saves] lichii profile '{}' ({}){}",
        picked.username,
        picked.raw_id(),
        if profile.is_none() {
            " (first slot)"
        } else {
            ""
        }
    );
    Ok(picked)
}

/// The adapter of a `lichii` target (its profile, default the first of `profiles.dat`) with the save tree it read
/// under `SAVE_ROOT` and each file's mtime; a missing save root is an empty tree.
fn make_lichii_adapter(
    target: &SyncTarget,
    titles: &BTreeMap<String, String>,
) -> Result<(LichiiAdapter, RawTree, Vec<Option<std::time::SystemTime>>)> {
    let profile = lichii_profile(&target.path, target.profile.as_deref())?;
    let root = target.path.join(LICHII_SAVE_ROOT);
    let (raw, times) = read_source_tree_timed(&root)
        .inspect_err(|e| log::warn!("[saves] lichii: read {} failed: {e:#}", root.display()))?;
    log::info!(
        "[saves] lichii: {} file(s) under {}",
        raw.files.len(),
        root.display()
    );
    let paths = raw.files.iter().map(|f| f.path.as_str());
    let adapter = LichiiAdapter::new(profile, titles.clone(), paths);
    Ok((adapter, raw, times))
}

/// The saves of a `lichii` target named through `titles` (its `lichii_titles`).
pub fn load_lichii_saves(
    target: &SyncTarget,
    titles: &BTreeMap<String, String>,
) -> Result<Vec<NormalizedSave>> {
    let (adapter, raw, times) = make_lichii_adapter(target, titles)?;
    let mut saves = adapter.normalize(&raw);
    stamp_folder_mtimes(&mut saves, &raw, &times);
    drop_shared_group_keys(&mut saves);
    for tid in adapter.unmapped_title_ids(&raw) {
        log::warn!(
            "[titles] lichii {tid}: no game name known -- run the Switch app once or add it to the target's \"titles\""
        );
    }
    log::info!("[saves] lichii {}: {} save(s)", target.name, saves.len());
    Ok(saves)
}

/// Lichii refuses a game-list cache past this size (`GameListScanCache::Cache::MAX_SIZE`).
const LICHII_SCAN_CACHE_MAX: u64 = 128 * 1024 * 1024;

/// The base title ids of the games in the Lichii data dir's game list, read from Lichii's scan
/// cache, or `None` when no readable cache exists (Lichii writes it while "cache the game list"
/// is on, its default).
pub fn lichii_installed_games(target: &SyncTarget) -> Option<BTreeSet<u64>> {
    let xdg_data_home = || lichii_xdg_dir(std::env::var_os("XDG_DATA_HOME"), XDG_DATA_FALLBACK);
    let xdg_cache = (cfg!(unix) && is_xdg_lichii_data_dir(&target.path, xdg_data_home()))
        .then(|| lichii_xdg_dir(std::env::var_os("XDG_CACHE_HOME"), ".cache"))
        .flatten();
    installed_games_from(&lichii_scan_cache_path(&target.path, xdg_cache))
}

/// Lichii on Linux and macOS keeps its cache in `$XDG_CACHE_HOME/lichii` only when its data dir
/// is `$XDG_DATA_HOME/lichii` (`xdg_data_home`); a portable `user` dir holds its own `cache`.
fn is_xdg_lichii_data_dir(data_dir: &Path, xdg_data_home: Option<PathBuf>) -> bool {
    xdg_data_home.is_some_and(|d| same_path(data_dir, &d.join(LICHII_XDG_NAME)))
}

/// An XDG base dir the way Lichii resolves it on Linux and macOS alike (`GetDataDirectory` in
/// `src/common/fs/path_util.cpp`): the variable's `value` when it is an absolute path, else
/// `~/<fallback>`. `dirs` would give macOS's `~/Library` dirs instead.
fn lichii_xdg_dir(value: Option<std::ffi::OsString>, fallback: &str) -> Option<PathBuf> {
    let home = home_dir_text();
    xdg_dir(
        value.as_deref().and_then(std::ffi::OsStr::to_str),
        home.as_deref(),
        fallback,
    )
    .map(PathBuf::from)
}

/// The scan cache of a Lichii data dir that keeps its own `cache` dir (Windows, a portable `user`
/// dir).
fn lichii_own_scan_cache(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join(SCAN_CACHE_REL)
}

/// Where Lichii keeps the scan cache of the data dir `data_dir`: `$XDG_CACHE_HOME/lichii` when
/// `xdg_cache` is given (an XDG install on Linux or macOS, which never reads a `cache` dir inside
/// its data dir: `src/common/fs/path_util.cpp`), else the data dir's own `cache` dir.
fn lichii_scan_cache_path(data_dir: &Path, xdg_cache: Option<PathBuf>) -> PathBuf {
    xdg_cache.map_or_else(
        || lichii_own_scan_cache(data_dir),
        |c| c.join(LICHII_XDG_NAME).join(SCAN_CACHE_REL),
    )
}

fn installed_games_from(path: &Path) -> Option<BTreeSet<u64>> {
    if !path.is_file() {
        log::warn!(
            "[titles] lichii: no game list cache at {}: open Lichii once with its game list cached",
            path.display()
        );
        return None;
    }
    let read = std::fs::metadata(path)
        .map_err(anyhow::Error::from)
        .and_then(|m| {
            anyhow::ensure!(
                m.len() <= LICHII_SCAN_CACHE_MAX,
                "{} bytes, past Lichii's {LICHII_SCAN_CACHE_MAX}-byte limit",
                m.len()
            );
            Ok(std::fs::read(path)?)
        });
    let bytes = match read {
        Ok(b) => b,
        Err(e) => {
            log::warn!("[titles] lichii: read {} failed: {e:#}", path.display());
            return None;
        }
    };
    match installed_base_title_ids(&bytes) {
        Some(ids) => {
            log::info!(
                "[titles] lichii: {} game(s) in the game list ({})",
                ids.len(),
                path.display()
            );
            Some(ids)
        }
        None => {
            log::warn!(
                "[titles] lichii: {} is not a game list cache this version reads",
                path.display()
            );
            None
        }
    }
}

/// Drops every local save whose group key another one shares: two titles whose names normalize
/// alike (e.g. names without any ASCII letter or digit) would push over each other, and a pull
/// would replace one game's save dir with the other game's save.
fn drop_shared_group_keys(saves: &mut Vec<NormalizedSave>) {
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for s in saves.iter() {
        *count.entry(s.group_key.clone()).or_default() += 1;
    }
    saves.retain(|s| {
        let shared = count[&s.group_key] > 1;
        if shared {
            log::warn!(
                "[titles] lichii {} ('{}'): group key {} is shared by another local title -- not synced",
                s.id.game.title_id.as_deref().unwrap_or_default(),
                s.id.game.display_name,
                s.group_key
            );
        }
        !shared
    });
}

/// Where a `lichii` save lives: its own save dir under `SAVE_ROOT` (layout chosen from what exists).
fn lichii_restore_target(target: &SyncTarget, save: &NormalizedSave) -> Result<RestoreTarget> {
    let Some(tid) = save.id.game.title_id.as_deref() else {
        anyhow::bail!(
            "[saves] lichii: {} has no title id; cannot restore",
            save.group_key
        );
    };
    let profile = lichii_profile(&target.path, target.profile.as_deref())?;
    let root = target.path.join(LICHII_SAVE_ROOT);
    let listing = rel_listing(&root)?;
    let adapter = LichiiAdapter::new(profile, BTreeMap::new(), listing.iter().map(String::as_str));
    let Some(rel) = adapter.save_dir_rel(tid, &save.id.slot) else {
        log::warn!(
            "[saves] lichii: {} has an invalid title id {tid:?} or slot {:?}",
            save.group_key,
            save.id.slot
        );
        anyhow::bail!(
            "[saves] lichii: {} has an invalid title id or slot; cannot restore",
            save.group_key
        );
    };
    let dir = root.join(rel);
    log::info!("[saves] lichii {} -> {}", save.group_key, dir.display());
    Ok(RestoreTarget {
        replace: true,
        ..RestoreTarget::dir(&dir)
    })
}

pub fn walkdir(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut result = Vec::new();
    if dir.is_dir() {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                result.extend(walkdir(&path)?);
            } else {
                result.push(path);
            }
        }
    }
    Ok(result)
}

/// Path-safe form of a group_key for the backups/ directory layout.
/// Single source of truth for writer (snapshot_save_dir) and readers.
pub fn sanitize_group_key(group_key: &str) -> String {
    // Replace `..` before slashes so `../x` → `_/x` → `__x` (2 underscores, not 3).
    group_key.replace("..", "_").replace(['/', '\\'], "_")
}

/// Recursively copy every file under `src_root` into `dst_root`, creating parents.
/// Overwrite-merge: does not delete files already in dst that are not in src.
pub fn copy_tree(src_root: &Path, dst_root: &Path) -> Result<()> {
    for file_path in walkdir(src_root)? {
        let rel = file_path.strip_prefix(src_root)?;
        let dest = dst_root.join(rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&file_path, &dest)?;
    }
    Ok(())
}

/// Recursively copy the current local save tree to a timestamped backup dir.
/// Returns the snapshot path on success. `Ok(None)` when `src` is missing or
/// empty (nothing to back up). `Err` on any fs failure (caller aborts the restore).
pub fn snapshot_save_dir(
    src: &Path,
    backups_root: &Path,
    group_key: &str,
) -> Result<Option<PathBuf>> {
    if !src.is_dir() {
        return Ok(None);
    }
    let files = walkdir(src)?;
    if files.is_empty() {
        return Ok(None);
    }

    let snap_dir = new_snapshot_dir(backups_root, group_key);
    std::fs::create_dir_all(&snap_dir)?;

    copy_tree(src, &snap_dir)?;

    Ok(Some(snap_dir))
}

#[derive(Debug, Clone)]
pub struct RestoreTarget {
    pub dir: PathBuf,
    pub guard_files: Option<Vec<PathBuf>>,
    pub rom_file_name: Option<String>,
    pub flavor: SaveFlavor,
    /// `dir` is one lichii save dir, replaced whole by a restore (stale files would survive an
    /// overwrite-merge); its root `LICHII_SIZE_FILE` is kept.
    pub replace: bool,
}

impl RestoreTarget {
    pub fn dir(path: &Path) -> Self {
        Self {
            dir: path.to_path_buf(),
            guard_files: None,
            rom_file_name: None,
            flavor: SaveFlavor::Native,
            replace: false,
        }
    }
}

/// Where a restore writes: the target root for folder adapters, the matching ROM's save dir for
/// rom_keyed, the title's save dir for lichii.
pub fn restore_target_for(target: &SyncTarget, save: &NormalizedSave) -> Result<RestoreTarget> {
    let group_key = save.group_key.as_str();
    if is_lichii(&target.adapter) {
        return lichii_restore_target(target, save);
    }
    if !is_rom_keyed(&target.adapter) {
        return Ok(RestoreTarget::dir(&target.path));
    }
    let mut parts = group_key.splitn(3, '/');
    let (Some(sys), Some(rom_id), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
        anyhow::bail!("[roms] malformed group key {group_key}");
    };
    let system = parse_system(sys)?;
    let rom = scan_target_roms_where(target, |s| s == system)?
        .into_iter()
        .find(|r| r.rom_id == rom_id)
        .with_context(|| {
            format!(
                "[roms] no local ROM for {group_key} under {}; cannot restore",
                target.path.display()
            )
        })?;
    Ok(RestoreTarget {
        dir: rom.save_dir,
        guard_files: Some(rom.save_paths),
        rom_file_name: Some(rom.rom_file_name),
        flavor: rom.flavor,
        replace: false,
    })
}

fn new_snapshot_dir(backups_root: &Path, group_key: &str) -> PathBuf {
    let ts = Utc::now().format("%Y%m%dT%H%M%S%.3fZ");
    backups_root
        .join(sanitize_group_key(group_key))
        .join(ts.to_string())
}

pub fn snapshot_files(
    files: &[PathBuf],
    backups_root: &Path,
    group_key: &str,
) -> Result<Option<PathBuf>> {
    if files.is_empty() {
        return Ok(None);
    }
    let snap_dir = new_snapshot_dir(backups_root, group_key);
    std::fs::create_dir_all(&snap_dir)?;
    for f in files {
        let name = f
            .file_name()
            .with_context(|| format!("[roms] save path without file name {}", f.display()))?;
        std::fs::copy(f, snap_dir.join(name))
            .with_context(|| format!("[roms] snapshot copy {}", f.display()))?;
    }
    Ok(Some(snap_dir))
}

pub fn snapshot_target(
    target: &RestoreTarget,
    backups_root: &Path,
    group_key: &str,
) -> Result<Option<PathBuf>> {
    match &target.guard_files {
        Some(files) => snapshot_files(files, backups_root, group_key),
        None => snapshot_save_dir(&target.dir, backups_root, group_key),
    }
}

pub fn default_backups_root() -> Result<PathBuf> {
    Ok(crate::config::WaystoneConfig::config_dir()?.join("backups"))
}

pub const SNAPSHOT_KEEP: usize = 10;

/// `YYYYMMDDTHHMMSSZ` (consoles/Android) or `YYYYMMDDTHHMMSS.fffZ` (desktop).
pub fn is_snapshot_ts(name: &str) -> bool {
    let b = name.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    match b.len() {
        16 => digits(0..8) && b[8] == b'T' && digits(9..15) && b[15] == b'Z',
        20 => {
            digits(0..8)
                && b[8] == b'T'
                && digits(9..15)
                && b[15] == b'.'
                && digits(16..19)
                && b[19] == b'Z'
        }
        _ => false,
    }
}

/// Keep the `keep` newest snapshot dirs for `group_key`; non-fatal, returns how many were removed.
pub fn prune_snapshots_in(backups_root: &Path, group_key: &str, keep: usize) -> usize {
    let dir = backups_root.join(sanitize_group_key(group_key));
    let Ok(read) = std::fs::read_dir(&dir) else {
        return 0;
    };
    let mut names: Vec<String> = read
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_snapshot_ts(n))
        .collect();
    names.sort_by(|a, b| b.cmp(a));
    let total = names.len();
    let mut removed = 0;
    for name in names.into_iter().skip(keep) {
        match std::fs::remove_dir_all(dir.join(&name)) {
            Ok(()) => {
                log::info!("[snapshot] pruned {group_key}/{name}");
                removed += 1;
            }
            Err(e) => log::warn!("[snapshot] prune {group_key}/{name} failed ({e}, non-fatal)"),
        }
    }
    if removed > 0 {
        log::info!(
            "[snapshot] pruned {group_key}: kept {} of {total}",
            total - removed
        );
    }
    removed
}

/// Run the safety-backup snapshot before a destructive restore, then prune old ones.
/// Returns the snapshot path, `None` if src was empty/missing or backup is disabled.
pub fn safety_snapshot(
    target: &RestoreTarget,
    group_key: &str,
    safety_backup: bool,
    backups_root: &Path,
) -> Result<Option<PathBuf>> {
    if !safety_backup {
        return Ok(None);
    }
    let snap = snapshot_target(target, backups_root, group_key)
        .with_context(|| format!("safety backup failed for {group_key}; restore aborted"))?;
    if let Some(p) = &snap {
        log::info!("[snapshot] {group_key} -> {}", p.display());
        prune_snapshots_in(backups_root, group_key, SNAPSHOT_KEEP);
    }
    Ok(snap)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotEntry {
    pub timestamp: String,
    pub path: PathBuf,
    pub file_count: usize,
    pub total_bytes: u64,
}

pub fn list_snapshots_in(backups_root: &Path, group_key: &str) -> Result<Vec<SnapshotEntry>> {
    let dir = backups_root.join(sanitize_group_key(group_key));
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    for e in std::fs::read_dir(&dir)? {
        let p = e?.path();
        if !p.is_dir() {
            continue;
        }
        let ts = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if ts.is_empty() {
            continue;
        }
        let files = walkdir(&p)?;
        let total_bytes = files
            .iter()
            .filter_map(|f| std::fs::metadata(f).ok())
            .map(|m| m.len())
            .sum();
        entries.push(SnapshotEntry {
            timestamp: ts,
            path: p,
            file_count: files.len(),
            total_bytes,
        });
    }
    entries.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    Ok(entries)
}

pub fn list_snapshots(group_key: &str) -> Result<Vec<SnapshotEntry>> {
    list_snapshots_in(&default_backups_root()?, group_key)
}

/// Reformat a compact UTC timestamp ("YYYYMMDDTHHMMSS[.fff]Z") as
/// "YYYY-MM-DD HH:MM" for display. Render-only: the compact form is kept for
/// storage and lexicographic sorting. Unknown shapes are returned unchanged.
pub fn human_timestamp(ts: &str) -> String {
    let mut d = ts.strip_suffix('Z').unwrap_or(ts);
    if let Some((head, _)) = d.split_once('.') {
        d = head;
    }
    let b = d.as_bytes();
    // Reject non-ASCII before slicing at fixed byte offsets — a stray multibyte
    // char (e.g. garbage filename from a backup dir listing) would panic on a
    // non-char-boundary slice.
    if b.len() < 15 || b[8] != b'T' || !b[..15].iter().all(|c| c.is_ascii()) {
        return ts.to_string();
    }
    format!(
        "{}-{}-{} {}:{}",
        &d[0..4],
        &d[4..6],
        &d[6..8],
        &d[9..11],
        &d[11..13]
    )
}

pub fn human_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{} B", bytes)
    }
}

pub fn restore_from_snapshot_in(
    backups_root: &Path,
    group_key: &str,
    timestamp: &str,
    target: &RestoreTarget,
    safety_backup: bool,
) -> Result<Option<PathBuf>> {
    let snap_dir = backups_root
        .join(sanitize_group_key(group_key))
        .join(timestamp);
    if !snap_dir.is_dir() {
        anyhow::bail!("snapshot '{}' not found for {}", timestamp, group_key);
    }
    let guard = safety_snapshot(target, group_key, safety_backup, backups_root)?;
    if target.replace {
        clear_lichii_save_dir(&target.dir, group_key)?;
    }
    copy_tree(&snap_dir, &target.dir)?;
    Ok(guard)
}

pub fn restore_from_snapshot(
    group_key: &str,
    timestamp: &str,
    target: &RestoreTarget,
    safety_backup: bool,
) -> Result<Option<PathBuf>> {
    restore_from_snapshot_in(
        &default_backups_root()?,
        group_key,
        timestamp,
        target,
        safety_backup,
    )
}

/// Removes every file of a lichii save dir but the emulator's root `SIZE_FILE`, then empty subdirs.
fn clear_lichii_save_dir(dir: &Path, group_key: &str) -> Result<usize> {
    let cleared = remove_all_but(dir, &dir.join(LICHII_SIZE_FILE)).inspect_err(|e| {
        log::warn!(
            "[saves] lichii clear {} for {group_key} failed: {e:#}",
            dir.display()
        )
    })?;
    log::info!(
        "[saves] lichii cleared {cleared} stale file(s) of {group_key} in {}",
        dir.display()
    );
    Ok(cleared)
}

/// Removes every file under `dir` but `keep`, then the subdirs left empty. A symlink is removed,
/// never followed: the files of a linked dir outside the save dir are never deleted.
fn remove_all_but(dir: &Path, keep: &Path) -> Result<usize> {
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut cleared = 0;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            cleared += remove_all_but(&path, keep)?;
            if std::fs::read_dir(&path)?.next().is_none() {
                std::fs::remove_dir(&path)
                    .with_context(|| format!("[saves] lichii: remove dir {}", path.display()))?;
            }
        } else if path != keep {
            std::fs::remove_file(&path)
                .with_context(|| format!("[saves] lichii: remove {}", path.display()))?;
            cleared += 1;
        }
    }
    Ok(cleared)
}

/// `rel` as a path that stays under the dir it is joined to: a restored blob comes from the
/// server, and an absolute path or a `..` in it would write outside the save dir.
fn contained_rel(rel: &str) -> Result<&Path> {
    use std::path::Component;
    let path = Path::new(rel);
    if path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Ok(path);
    }
    log::warn!("[saves] refusing a restored file outside its save dir: {rel:?}");
    anyhow::bail!("[saves] restored file {rel:?} escapes its save dir");
}

/// Converts restored canonical `files` to the native layout and writes them under `target.dir`.
/// The adapter is constructed internally so no `!Send` adapter crosses async boundaries.
pub fn write_save_files(
    files: &[(String, Vec<u8>)],
    save: &NormalizedSave,
    target: &RestoreTarget,
    adapter_name: &str,
    system_name: &str,
) -> Result<usize> {
    let native: Vec<(String, Vec<u8>)> = match &target.rom_file_name {
        Some(rom_file_name) => {
            let existing: Vec<(String, Vec<u8>)> = target
                .guard_files
                .iter()
                .flatten()
                .filter_map(|p| {
                    let name = p.file_name()?.to_str()?.to_string();
                    Some((name, std::fs::read(p).ok()?))
                })
                .collect();
            let native = rom_keyed_to_native_flavored(
                save.id.system,
                &save.id.slot,
                rom_file_name,
                target.flavor,
                files,
                &existing,
            );
            if native.is_empty() {
                anyhow::bail!(
                    "[roms] blob for {} has no file for slot {}",
                    save.group_key,
                    save.id.slot
                );
            }
            native
        }
        None if is_lichii(adapter_name) => files.to_vec(),
        None => {
            let adapter = make_adapter(adapter_name, parse_system(system_name)?)?;
            let mut restored = save.clone();
            restored.files = files.to_vec();
            adapter
                .to_native(&restored)
                .files
                .into_iter()
                .map(|f| (f.path, f.content))
                .collect()
        }
    };
    let paths = native
        .iter()
        .map(|(rel, _)| Ok(target.dir.join(contained_rel(rel)?)))
        .collect::<Result<Vec<PathBuf>>>()?;
    if target.replace {
        clear_lichii_save_dir(&target.dir, &save.group_key)?;
    }
    for (path, (_, content)) in paths.iter().zip(&native) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, content)
            .with_context(|| format!("[saves] write {}", path.display()))?;
    }
    log::info!(
        "[saves] wrote {} file(s) for {} -> {}",
        native.len(),
        save.group_key,
        target.dir.display()
    );
    Ok(native.len())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use waystone_core::model::{Confidence, GameRef, NormalizedSave, SaveId, SaveKind, SystemId};

    /// Writes the game-list cache of the Lichii data dir `data`, listing the games `ids`.
    pub(crate) fn write_lichii_game_list(data: &Path, ids: &[u64]) {
        let path = lichii_own_scan_cache(data);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, lichii_scan_cache(ids)).unwrap();
    }

    /// A Lichii game-list scan cache (`scan.v1`) with one source whose NAND rows hold `ids`.
    fn lichii_scan_cache(ids: &[u64]) -> Vec<u8> {
        let null = u32::MAX.to_be_bytes();
        let mut b = Vec::new();
        b.extend(0x4c58_474c_u32.to_be_bytes());
        b.extend(6_u32.to_be_bytes());
        b.extend(null.repeat(3)); // context, dependencies, firmware
        b.extend(0_u32.to_be_bytes()); // storage_titles
        b.extend(1_u32.to_be_bytes()); // sources
        b.extend(null); // path
        b.push(0); // deep_scan
        b.extend(0_u64.to_be_bytes()); // directories, files: both empty
        b.extend((ids.len() as u32).to_be_bytes()); // installed_rows
        for id in ids {
            b.extend(null.repeat(8)); // six strings, icon, configuration
            b.extend(id.to_be_bytes());
            b.extend(0_u64.to_be_bytes()); // size
            b.extend([0, 0, 0]); // switch2, loose, can_forward
        }
        b.extend(0_u64.to_be_bytes()); // watch_paths, watch_files
        b
    }

    #[test]
    fn lichii_game_list_is_read_from_the_cache_dir_lichii_uses() {
        let data = tempfile::tempdir().unwrap();
        let xdg = tempfile::tempdir().unwrap();
        let own = lichii_scan_cache_path(data.path(), None);
        let in_xdg = lichii_scan_cache_path(data.path(), Some(xdg.path().to_path_buf()));
        assert_eq!(own, data.path().join("cache/game_list/scan.v1"));
        assert_eq!(in_xdg, xdg.path().join("lichii/game_list/scan.v1"));
        assert_eq!(installed_games_from(&in_xdg), None, "no cache: unknown");

        write_lichii_game_list(data.path(), &[0x0100_0000_0001_0000]);
        assert_eq!(
            installed_games_from(&own),
            Some(BTreeSet::from([0x0100_0000_0001_0000]))
        );
        assert_eq!(
            installed_games_from(&in_xdg),
            None,
            "an XDG install never reads a cache inside its data dir"
        );

        std::fs::create_dir_all(in_xdg.parent().unwrap()).unwrap();
        std::fs::write(&in_xdg, lichii_scan_cache(&[0x0100_0000_0000_C000])).unwrap();
        assert_eq!(
            installed_games_from(&in_xdg),
            Some(BTreeSet::from([0x0100_0000_0000_C000]))
        );

        std::fs::write(&in_xdg, b"not a cache").unwrap();
        assert_eq!(installed_games_from(&in_xdg), None, "unreadable: unknown");
    }

    #[test]
    fn only_lichiis_xdg_data_dir_keeps_its_cache_under_xdg_cache_home() {
        let xdg_data = tempfile::tempdir().unwrap();
        let lichii = xdg_data.path().join("lichii");
        std::fs::create_dir_all(&lichii).unwrap();
        let home = Some(xdg_data.path().to_path_buf());
        assert!(is_xdg_lichii_data_dir(&lichii, home.clone()));
        assert!(
            is_xdg_lichii_data_dir(&xdg_data.path().join("./lichii/"), home.clone()),
            "the same dir spelled another way"
        );
        assert!(
            !is_xdg_lichii_data_dir(xdg_data.path(), home.clone()),
            "a portable dir"
        );
        assert!(!is_xdg_lichii_data_dir(&lichii, None), "no home dir");
        let missing = xdg_data.path().join("gone");
        assert!(
            is_xdg_lichii_data_dir(&missing.join("lichii"), Some(missing)),
            "not created yet: compared as given"
        );
    }

    #[test]
    fn lichii_xdg_dirs_resolve_like_lichii_on_linux_and_macos() {
        let home = dirs::home_dir().unwrap();
        let set = |v: &str| Some(std::ffi::OsString::from(v));
        assert_eq!(
            lichii_xdg_dir(set("/xdg/cache"), ".cache"),
            Some(PathBuf::from("/xdg/cache"))
        );
        assert_eq!(
            lichii_xdg_dir(set("relative"), ".cache"),
            Some(home.join(".cache")),
            "a relative value is ignored"
        );
        assert_eq!(
            lichii_xdg_dir(set(""), ".local/share"),
            Some(home.join(".local/share"))
        );
        assert_eq!(
            lichii_xdg_dir(None, ".local/share"),
            Some(home.join(".local/share"))
        );
    }

    fn load_saves(adapter: &str, system: &str, source: &Path) -> Result<Vec<NormalizedSave>> {
        load_target_saves(&SyncTarget::plain("", source, adapter, system))
    }

    fn restore_target(adapter: &str, dest: &Path, group_key: &str) -> Result<RestoreTarget> {
        let mut save = make_test_save();
        save.group_key = group_key.into();
        restore_target_for(&SyncTarget::plain("", dest, adapter, ""), &save)
    }

    fn restore_save_from_blob(
        zip: &[u8],
        save: &NormalizedSave,
        target: &RestoreTarget,
        adapter: &str,
        system: &str,
    ) -> Result<()> {
        let files = waystone_core::packaging::unzip(zip)?;
        write_save_files(&files, save, target, adapter, system)?;
        Ok(())
    }

    #[test]
    fn human_timestamp_formats_compact_and_millis() {
        assert_eq!(human_timestamp("20260928T124245Z"), "2026-09-28 12:42");
        assert_eq!(human_timestamp("20260907T143100.000Z"), "2026-09-07 14:31");
    }

    #[test]
    fn human_timestamp_passes_through_unknown_shapes() {
        assert_eq!(human_timestamp("garbage"), "garbage");
        assert_eq!(human_timestamp(""), "");
    }

    #[test]
    fn human_timestamp_passes_through_non_ascii() {
        // A multibyte char inside the digit run must not panic on a
        // non-char-boundary slice — return the raw value unchanged.
        let ts = "20260928T12\u{00E9}45Z";
        assert_eq!(human_timestamp(ts), ts);
    }

    fn make_test_save() -> NormalizedSave {
        NormalizedSave {
            id: SaveId {
                source: "jksv".into(),
                system: SystemId::Switch,
                game: GameRef {
                    key: "TEST_GAME".into(),
                    display_name: "Test Game".into(),
                    confidence: Confidence::Strong,
                    title_id: Some("TEST_GAME".into()),
                    serial: None,
                    rom_crc: None,
                },
                slot: "main".into(),
                kind: SaveKind::Native,
            },
            group_key: "switch/TEST_GAME/main".into(),
            portable: true,
            mtime: "2026-01-01T00:00:00Z".into(),
            files: vec![("save.dat".into(), b"original-content".to_vec())],
        }
    }

    #[test]
    fn parse_system_accepts_new_rom_systems() {
        assert_eq!(parse_system("snes").unwrap(), SystemId::Snes);
        assert!(
            parse_system("bogus")
                .unwrap_err()
                .to_string()
                .contains("unknown system")
        );
        assert!(is_rom_keyed("twilight") && is_rom_keyed("rom_keyed") && !is_rom_keyed("mgba"));
    }

    #[test]
    fn only_lichii_is_tied_to_one_system() {
        assert_eq!(fixed_system("lichii"), Some("switch"));
        assert_eq!(fixed_system("jksv"), None);
        assert_eq!(fixed_system("rom_keyed"), None);
    }

    #[test]
    fn short_hash_never_cuts_inside_a_character_or_past_the_end() {
        assert_eq!(short_hash("0123456789abcdef"), "0123456789ab");
        assert_eq!(short_hash("abc"), "abc");
        let multibyte = "aéééééé";
        assert_eq!(
            short_hash(multibyte),
            multibyte,
            "byte 12 falls mid-char: no panic"
        );
    }

    fn nds_rom(code: &[u8; 4], crc16: u16) -> Vec<u8> {
        let mut h = vec![0u8; 0x400];
        h[0x0C..0x10].copy_from_slice(code);
        h[0x15E..0x160].copy_from_slice(&crc16.to_le_bytes());
        h
    }

    fn write(p: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    #[test]
    fn rom_keyed_load_pairs_by_rom_identity() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("roms/nds/Mario.nds"),
            &nds_rom(b"AMCE", 0x1A2B),
        );
        write(&root.path().join("roms/nds/saves/Mario.sav"), b"nds-save");
        write(&root.path().join("roms/gb/Tetris.gb"), b"123456789");
        write(&root.path().join("roms/gb/Tetris.sav"), b"gb-save");
        write(&root.path().join("roms/gb/NoSave.gb"), b"abc");
        let mut saves = load_saves("twilight", "", root.path()).unwrap();
        saves.sort_by(|a, b| a.group_key.cmp(&b.group_key));
        let keys: Vec<_> = saves.iter().map(|s| s.group_key.as_str()).collect();
        assert_eq!(keys, vec!["gb/CBF43926/battery", "nds/AMCE-1A2B/battery"]);
        assert_eq!(
            saves[1].files,
            vec![("battery".to_string(), b"nds-save".to_vec())]
        );
        assert_eq!(saves[0].id.game.display_name, "Tetris");
    }

    #[test]
    fn rom_keyed_load_on_missing_root_is_empty() {
        assert!(
            load_saves("rom_keyed", "", Path::new("/nonexistent_rom_root_42"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn rom_keyed_restore_writes_under_local_rom_name() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("roms/nds/Mario Kart (E).nds"),
            &nds_rom(b"AMCE", 0x1A2B),
        );
        let remote = RomKeyedAdapter::new(SystemId::Nds, "AMCE-1A2B", "MKDS", "mkds.nds")
            .normalize(&RawTree {
                files: vec![RawFile {
                    path: "mkds.sav".into(),
                    content: b"remote".to_vec(),
                }],
            });
        let (_, zip) = waystone_core::packaging::package(&remote[0]);
        let target = restore_target("rom_keyed", root.path(), &remote[0].group_key).unwrap();
        assert!(target.guard_files.as_ref().unwrap().is_empty());
        restore_save_from_blob(&zip, &remote[0], &target, "rom_keyed", "").unwrap();
        assert_eq!(
            std::fs::read(root.path().join("roms/nds/saves/Mario Kart (E).sav")).unwrap(),
            b"remote"
        );
    }

    #[test]
    fn rom_keyed_restore_without_local_rom_errors() {
        let root = tempfile::tempdir().unwrap();
        let err = restore_target("rom_keyed", root.path(), "nds/AMCE-1A2B/battery").unwrap_err();
        assert!(err.to_string().contains("no local ROM"), "got: {err}");
    }

    #[test]
    fn rom_keyed_safety_snapshot_only_copies_that_roms_saves() {
        let root = tempfile::tempdir().unwrap();
        write(&root.path().join("roms/gb/A.gb"), b"aaaa");
        write(&root.path().join("roms/gb/B.gb"), b"bbbb");
        write(&root.path().join("roms/gb/saves/A.sav"), b"a-save");
        write(&root.path().join("roms/gb/saves/B.sav"), b"b-save");
        let key = format!("gb/{:08X}/battery", waystone_core::crc32::crc32(b"aaaa"));
        let target = restore_target("rom_keyed", root.path(), &key).unwrap();
        let backups = tempfile::tempdir().unwrap();
        let snap = snapshot_target(&target, backups.path(), &key)
            .unwrap()
            .unwrap();
        let names: Vec<_> = std::fs::read_dir(&snap)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("A.sav")]);
    }

    #[test]
    fn identical_folder_saves_take_the_oldest_shared_mtime() {
        use std::time::{Duration, UNIX_EPOCH};
        let raw = RawTree {
            files: vec![
                RawFile {
                    path: "a.sav".into(),
                    content: vec![0xFF; 64],
                },
                RawFile {
                    path: "b.sav".into(),
                    content: vec![0xFF; 64],
                },
            ],
        };
        let old = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        let new = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut saves = make_adapter("mgba", parse_system("gba").unwrap())
            .unwrap()
            .normalize(&raw);
        assert_eq!(saves.len(), 2);
        stamp_folder_mtimes(&mut saves, &raw, &[Some(old), Some(new)]);
        let want = newest_mtime(std::iter::once(old));
        assert!(saves.iter().all(|s| s.mtime == want));
    }

    #[test]
    fn load_saves_on_missing_path_returns_empty() {
        let saves = load_saves(
            "jksv",
            "switch",
            Path::new("/nonexistent_xyz_load_saves_99"),
        )
        .unwrap();
        assert!(saves.is_empty());
    }

    #[test]
    fn load_saves_unknown_adapter_returns_error() {
        let tmp = tempfile::tempdir().unwrap();
        let err = load_saves("bogus_adapter", "switch", tmp.path()).unwrap_err();
        assert!(err.to_string().contains("unknown adapter"), "got: {err}");
    }

    #[test]
    fn load_saves_unknown_system_returns_error() {
        let tmp = tempfile::tempdir().unwrap();
        let err = load_saves("jksv", "bogus_system", tmp.path()).unwrap_err();
        assert!(err.to_string().contains("unknown system"), "got: {err}");
    }

    #[test]
    fn restore_save_from_blob_writes_files() {
        let save = make_test_save();
        let (_, zip_bytes) = waystone_core::packaging::package(&save);
        let dest = tempfile::tempdir().unwrap();

        restore_save_from_blob(
            &zip_bytes,
            &save,
            &RestoreTarget::dir(dest.path()),
            "jksv",
            "switch",
        )
        .unwrap();

        // JKSV adapter writes: <Title> - <titleID>/<slot>/<filename>
        // So the file ends up at: dest/Test Game - TEST_GAME/main/save.dat
        // (or similar native layout). Walk the tree and check a .dat file exists.
        let written: Vec<_> = walkdir(dest.path()).unwrap();
        assert!(
            !written.is_empty(),
            "expected at least one file to be written"
        );
        let any_dat = written
            .iter()
            .any(|p| p.extension().is_some_and(|e| e == "dat"));
        assert!(any_dat, "expected a .dat file in restored tree");
    }

    #[test]
    fn snapshot_save_dir_copies_nested_tree() {
        let src = tempfile::tempdir().unwrap();
        let sub = src.path().join("subdir");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(src.path().join("a.sav"), b"aaa").unwrap();
        std::fs::write(sub.join("b.dat"), b"bbb").unwrap();

        let backups = tempfile::tempdir().unwrap();
        let result = snapshot_save_dir(src.path(), backups.path(), "switch/GAME_001/main").unwrap();

        let snap_path = result.expect("should return Some(path)");
        assert!(snap_path.exists());

        let a = std::fs::read(snap_path.join("a.sav")).unwrap();
        assert_eq!(a, b"aaa");
        let b = std::fs::read(snap_path.join("subdir").join("b.dat")).unwrap();
        assert_eq!(b, b"bbb");
    }

    #[test]
    fn snapshot_save_dir_returns_none_on_missing_src() {
        let backups = tempfile::tempdir().unwrap();
        let result = snapshot_save_dir(
            Path::new("/nonexistent_xyz_42"),
            backups.path(),
            "switch/G/s",
        )
        .unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn snapshot_save_dir_returns_none_on_empty_src() {
        let src = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        let result = snapshot_save_dir(src.path(), backups.path(), "switch/G/s").unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn snapshot_save_dir_returns_err_on_unwritable_dest() {
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("save.dat"), b"data").unwrap();

        let result = snapshot_save_dir(
            src.path(),
            Path::new("/nonexistent_root_xyz/backups"),
            "switch/G/s",
        );
        assert!(result.is_err());
    }

    #[test]
    fn sanitize_group_key_replaces_slashes_and_dotdot() {
        assert_eq!(
            sanitize_group_key("switch/GAME_001/main"),
            "switch_GAME_001_main"
        );
        assert_eq!(sanitize_group_key("3ds\\GAME\\slot"), "3ds_GAME_slot");
        assert_eq!(
            sanitize_group_key("../../../etc/passwd"),
            "______etc_passwd"
        );
        assert_eq!(sanitize_group_key("plain_key"), "plain_key");
    }

    #[test]
    fn copy_tree_copies_nested_structure() {
        let src = tempfile::tempdir().unwrap();
        let sub = src.path().join("subdir");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(src.path().join("a.sav"), b"aaa").unwrap();
        std::fs::write(sub.join("b.dat"), b"bbb").unwrap();
        let dst = tempfile::tempdir().unwrap();
        copy_tree(src.path(), dst.path()).unwrap();
        assert_eq!(std::fs::read(dst.path().join("a.sav")).unwrap(), b"aaa");
        assert_eq!(
            std::fs::read(dst.path().join("subdir").join("b.dat")).unwrap(),
            b"bbb"
        );
    }

    #[test]
    fn copy_tree_overwrites_existing_files() {
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("save.dat"), b"new-data").unwrap();
        let dst = tempfile::tempdir().unwrap();
        std::fs::write(dst.path().join("save.dat"), b"old-data").unwrap();
        std::fs::write(dst.path().join("extra.txt"), b"keep-me").unwrap();
        copy_tree(src.path(), dst.path()).unwrap();
        assert_eq!(
            std::fs::read(dst.path().join("save.dat")).unwrap(),
            b"new-data"
        );
        assert_eq!(
            std::fs::read(dst.path().join("extra.txt")).unwrap(),
            b"keep-me"
        );
    }

    #[test]
    fn list_snapshots_in_returns_entries_newest_first() {
        let backups = tempfile::tempdir().unwrap();
        let key_dir = backups.path().join("switch_GAME_001_main");
        let ts1 = key_dir.join("20260901T120000.000Z");
        let ts2 = key_dir.join("20260907T143100.000Z");
        std::fs::create_dir_all(&ts1).unwrap();
        std::fs::write(ts1.join("save.dat"), b"aaa").unwrap();
        std::fs::create_dir_all(&ts2).unwrap();
        std::fs::write(ts2.join("save.dat"), b"bbb").unwrap();
        std::fs::write(ts2.join("extra.sav"), b"cc").unwrap();
        let entries = list_snapshots_in(backups.path(), "switch/GAME_001/main").unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].timestamp, "20260907T143100.000Z");
        assert_eq!(entries[0].file_count, 2);
        assert_eq!(entries[0].total_bytes, 5);
        assert_eq!(entries[1].timestamp, "20260901T120000.000Z");
        assert_eq!(entries[1].file_count, 1);
        assert_eq!(entries[1].total_bytes, 3);
    }

    #[test]
    fn list_snapshots_in_returns_empty_for_missing_dir() {
        let backups = tempfile::tempdir().unwrap();
        let entries = list_snapshots_in(backups.path(), "nonexistent/key").unwrap();
        assert!(entries.is_empty());
    }

    #[test]
    fn list_snapshots_in_returns_empty_for_empty_dir() {
        let backups = tempfile::tempdir().unwrap();
        let key_dir = backups.path().join("switch_GAME_001_main");
        std::fs::create_dir_all(&key_dir).unwrap();
        let entries = list_snapshots_in(backups.path(), "switch/GAME_001/main").unwrap();
        assert!(entries.is_empty());
    }

    #[test]
    fn restore_from_snapshot_in_copies_files_to_dest() {
        let backups = tempfile::tempdir().unwrap();
        let snap_dir = backups
            .path()
            .join("switch_GAME_001_main")
            .join("20260907T143100.000Z");
        std::fs::create_dir_all(&snap_dir).unwrap();
        std::fs::write(snap_dir.join("save.dat"), b"snapshot-data").unwrap();
        let sub = snap_dir.join("subdir");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("extra.sav"), b"extra").unwrap();
        let dest = tempfile::tempdir().unwrap();
        std::fs::write(dest.path().join("old.txt"), b"old").unwrap();
        let result = restore_from_snapshot_in(
            backups.path(),
            "switch/GAME_001/main",
            "20260907T143100.000Z",
            &RestoreTarget::dir(dest.path()),
            true,
        )
        .unwrap();
        assert!(result.is_some());
        assert_eq!(
            std::fs::read(dest.path().join("save.dat")).unwrap(),
            b"snapshot-data"
        );
        assert_eq!(
            std::fs::read(dest.path().join("subdir").join("extra.sav")).unwrap(),
            b"extra"
        );
        assert_eq!(std::fs::read(dest.path().join("old.txt")).unwrap(), b"old");
    }

    #[test]
    fn restore_from_snapshot_in_skips_guard_when_safety_off() {
        let backups = tempfile::tempdir().unwrap();
        let snap_dir = backups
            .path()
            .join("switch_GAME_001_main")
            .join("20260907T143100.000Z");
        std::fs::create_dir_all(&snap_dir).unwrap();
        std::fs::write(snap_dir.join("save.dat"), b"snapshot-data").unwrap();
        let dest = tempfile::tempdir().unwrap();
        std::fs::write(dest.path().join("existing.dat"), b"old").unwrap();
        let result = restore_from_snapshot_in(
            backups.path(),
            "switch/GAME_001/main",
            "20260907T143100.000Z",
            &RestoreTarget::dir(dest.path()),
            false,
        )
        .unwrap();
        assert!(result.is_none());
        assert_eq!(
            std::fs::read(dest.path().join("save.dat")).unwrap(),
            b"snapshot-data"
        );
    }

    #[test]
    fn restore_from_snapshot_in_errors_on_missing_timestamp() {
        let backups = tempfile::tempdir().unwrap();
        let key_dir = backups.path().join("switch_GAME_001_main");
        std::fs::create_dir_all(&key_dir).unwrap();
        let dest = tempfile::tempdir().unwrap();
        let result = restore_from_snapshot_in(
            backups.path(),
            "switch/GAME_001/main",
            "20260101T000000.000Z",
            &RestoreTarget::dir(dest.path()),
            true,
        );
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("not found"));
    }

    fn gba_rom(code: &[u8; 4]) -> Vec<u8> {
        let mut h = vec![0u8; 0xC0];
        h[0xAC..0xB0].copy_from_slice(code);
        h
    }

    #[test]
    fn retroarch_external_saves_pair_and_normalize() {
        let root = tempfile::tempdir().unwrap();
        let saves_dir = tempfile::tempdir().unwrap();
        write(&root.path().join("gba/Zelda.gba"), &gba_rom(b"BZLE"));
        write(&saves_dir.path().join("Zelda.srm"), b"ra-save");
        let target = SyncTarget {
            save_dir: Some(saves_dir.path().to_path_buf()),
            preset: Some("retroarch".into()),
            ..SyncTarget::plain("Roms", root.path(), "rom_keyed", "")
        };
        let saves = load_target_saves(&target).unwrap();
        assert_eq!(saves.len(), 1);
        assert_eq!(saves[0].id.slot, "battery");

        let (_, zip) = waystone_core::packaging::package(&saves[0]);
        std::fs::write(saves_dir.path().join("Zelda.srm"), b"old").unwrap();
        let rt = restore_target_for(&target, &saves[0]).unwrap();
        assert_eq!(rt.flavor, SaveFlavor::RetroArch);
        restore_save_from_blob(&zip, &saves[0], &rt, "rom_keyed", "").unwrap();
        assert_eq!(
            std::fs::read(saves_dir.path().join("Zelda.srm")).unwrap(),
            b"ra-save"
        );
    }

    #[test]
    fn retroarch_restore_without_local_save_writes_srm_in_save_dir() {
        let root = tempfile::tempdir().unwrap();
        let saves_dir = tempfile::tempdir().unwrap();
        write(&root.path().join("gba/Zelda.gba"), &gba_rom(b"BZLE"));
        let target = SyncTarget {
            save_dir: Some(saves_dir.path().to_path_buf()),
            preset: Some("retroarch".into()),
            ..SyncTarget::plain("Roms", root.path(), "rom_keyed", "")
        };
        let rom = scan_target_roms(&target).unwrap().remove(0);
        let key = format!("gba/{}/battery", rom.rom_id);
        let remote = RomKeyedAdapter::new(SystemId::Gba, rom.rom_id, "Zelda", "zelda.gba")
            .normalize(&RawTree {
                files: vec![RawFile {
                    path: "zelda.sav".into(),
                    content: b"remote".to_vec(),
                }],
            });
        let (_, zip) = waystone_core::packaging::package(&remote[0]);
        assert_eq!(remote[0].group_key, key);
        let rt = restore_target_for(&target, &remote[0]).unwrap();
        restore_save_from_blob(&zip, &remote[0], &rt, "rom_keyed", "").unwrap();
        assert_eq!(
            std::fs::read(saves_dir.path().join("Zelda.srm")).unwrap(),
            b"remote"
        );
    }

    #[test]
    fn native_target_unchanged() {
        let root = tempfile::tempdir().unwrap();
        write(&root.path().join("roms/gb/Tetris.gb"), b"123456789");
        write(&root.path().join("roms/gb/Tetris.sav"), b"gb-save");
        let target = SyncTarget::plain("Roms", root.path(), "rom_keyed", "");
        let roms = scan_target_roms(&target).unwrap();
        assert_eq!(roms[0].flavor, SaveFlavor::Native);
        let saves = load_target_saves(&target).unwrap();
        assert_eq!(saves.len(), 1);
        assert_eq!(saves[0].group_key, "gb/CBF43926/battery");
    }

    #[test]
    fn resolve_rom_rel_maps_external_prefix() {
        let (root, dir) = (Path::new("/r"), Path::new("/s"));
        assert_eq!(
            resolve_rom_rel(root, Some(dir), "@saves"),
            PathBuf::from("/s")
        );
        assert_eq!(
            resolve_rom_rel(root, Some(dir), "@saves/a/b.srm"),
            PathBuf::from("/s/a/b.srm")
        );
        assert_eq!(
            resolve_rom_rel(root, None, "x/y.gb"),
            PathBuf::from("/r/x/y.gb")
        );
        assert_eq!(
            resolve_rom_rel(root, Some(dir), "@savesX/y"),
            PathBuf::from("/r/@savesX/y")
        );
    }

    #[test]
    fn snapshot_ts_shapes() {
        assert!(is_snapshot_ts("20260907T143100Z"));
        assert!(is_snapshot_ts("20260907T143100.123Z"));
        for bad in ["notes", "2026", "20260907T143100", "20260907T14310XZ", ""] {
            assert!(!is_snapshot_ts(bad), "{bad}");
        }
    }

    #[test]
    fn prune_keeps_newest_valid_and_ignores_foreign_dirs() {
        let backups = tempfile::tempdir().unwrap();
        let key_dir = backups.path().join("switch_G_main");
        for i in 1..=12 {
            std::fs::create_dir_all(key_dir.join(format!("202601{i:02}T000000.000Z"))).unwrap();
        }
        std::fs::create_dir_all(key_dir.join("notes")).unwrap();
        std::fs::create_dir_all(key_dir.join("2026")).unwrap();
        assert_eq!(prune_snapshots_in(backups.path(), "switch/G/main", 10), 2);
        assert!(!key_dir.join("20260101T000000.000Z").exists());
        assert!(!key_dir.join("20260102T000000.000Z").exists());
        assert!(key_dir.join("20260103T000000.000Z").exists());
        assert!(key_dir.join("notes").exists() && key_dir.join("2026").exists());
    }

    #[test]
    fn prune_with_keep_at_least_count_removes_nothing() {
        let backups = tempfile::tempdir().unwrap();
        let d = backups.path().join("k").join("20260101T000000Z");
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(prune_snapshots_in(backups.path(), "k", 1), 0);
        assert_eq!(prune_snapshots_in(backups.path(), "missing", 1), 0);
        assert!(d.exists());
    }

    #[test]
    fn safety_snapshot_prunes_after_snapshot() {
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("a.sav"), b"a").unwrap();
        let backups = tempfile::tempdir().unwrap();
        let key_dir = backups.path().join("k");
        for i in 1..=10 {
            std::fs::create_dir_all(key_dir.join(format!("202501{i:02}T000000Z"))).unwrap();
        }
        let rt = RestoreTarget::dir(src.path());
        assert!(
            safety_snapshot(&rt, "k", true, backups.path())
                .unwrap()
                .is_some()
        );
        assert_eq!(std::fs::read_dir(&key_dir).unwrap().count(), SNAPSHOT_KEEP);
        assert!(!key_dir.join("20250101T000000Z").exists());
    }

    fn set_mtime(p: &Path, secs: u64) {
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        std::fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    #[test]
    fn folder_save_mtime_is_newest_matching_file_in_console_format() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("A.sav"), b"aaa");
        write(&dir.path().join("B.sav"), b"bbb");
        set_mtime(&dir.path().join("A.sav"), 1_700_000_000);
        set_mtime(&dir.path().join("B.sav"), 1_800_000_000);
        let target = SyncTarget::plain("t", dir.path(), "mgba", "gba");
        let mut saves = load_target_saves(&target).unwrap();
        saves.sort_by(|a, b| a.group_key.cmp(&b.group_key));
        assert_eq!(saves[0].mtime, "2023-11-14T22:13:20Z");
        assert_eq!(saves[1].mtime, "2027-01-15T08:00:00Z");
    }

    #[test]
    fn rom_save_mtime_is_newest_save_file() {
        let root = tempfile::tempdir().unwrap();
        write(&root.path().join("roms/gb/Tetris.gb"), b"123456789");
        write(&root.path().join("roms/gb/Tetris.sav"), b"gb-save");
        set_mtime(&root.path().join("roms/gb/Tetris.sav"), 1_700_000_000);
        let target = SyncTarget::plain("Roms", root.path(), "rom_keyed", "");
        let saves = load_target_saves(&target).unwrap();
        assert_eq!(saves[0].mtime, "2023-11-14T22:13:20Z");
    }

    #[test]
    fn newest_mtime_of_nothing_is_empty() {
        assert_eq!(newest_mtime(std::iter::empty()), "");
    }

    const LICHII_UUID: [u8; 16] = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ];
    pub(crate) const LICHII_LEGACY: &str = "FFEEDDCCBBAA99887766554433221100";
    pub(crate) const SMO: &str = "0100000000010000";
    const ZELDA: &str = "01007EF00011E000";

    pub(crate) fn profiles_dat(users: &[([u8; 16], &str)]) -> Vec<u8> {
        let mut buf = vec![0u8; 0x650];
        for (i, (uuid, name)) in users.iter().enumerate() {
            let base = 0x10 + i * 0xC8;
            buf[base..base + 0x10].copy_from_slice(uuid);
            buf[base + 0x28..base + 0x28 + name.len()].copy_from_slice(name.as_bytes());
        }
        buf
    }

    pub(crate) fn lichii_data_dir() -> tempfile::TempDir {
        let data = tempfile::tempdir().unwrap();
        write(
            &data.path().join(LICHII_PROFILES_PATH),
            &profiles_dat(&[(LICHII_UUID, "kevin"), ([0x42; 16], "guest")]),
        );
        data
    }

    fn lichii_save_dir(data: &Path, rel: &str) -> PathBuf {
        data.join(LICHII_SAVE_ROOT).join(rel)
    }

    pub(crate) fn lichii_target(data: &Path) -> SyncTarget {
        SyncTarget::plain("Lichii", data, LICHII_ADAPTER, "switch")
    }

    fn smo_main_save() -> NormalizedSave {
        waystone_core::adapters::lichii::title_save(SMO, "Super Mario Odyssey", "main", Vec::new())
    }

    fn smo_legacy_dir_with_stale_file(data: &Path) -> PathBuf {
        let dir = lichii_save_dir(data, &format!("0000000000000000/{LICHII_LEGACY}/{SMO}"));
        write(&dir.join("stale/old.bin"), b"stale");
        write(&dir.join(LICHII_SIZE_FILE), b"size");
        dir
    }

    #[test]
    fn lichii_titles_override_the_cache_and_drop_invalid_title_ids() {
        let mut cache = BTreeMap::new();
        cache.insert(SMO.to_ascii_lowercase(), "Cached".to_string());
        cache.insert("../../etc".to_string(), "Escape".to_string());
        let mut target = lichii_target(Path::new("/l"));
        target.titles.insert(SMO.into(), "Override".into());
        target.titles.insert("not-a-title".into(), "Bad".into());
        let titles = lichii_titles(&target, &cache);
        assert_eq!(
            titles,
            BTreeMap::from([(SMO.to_string(), "Override".to_string())])
        );
    }

    #[test]
    fn lichii_snapshot_restore_replaces_the_save_dir() {
        let data = lichii_data_dir();
        let dir = smo_legacy_dir_with_stale_file(data.path());
        let save = smo_main_save();
        let rt = restore_target_for(&lichii_target(data.path()), &save).unwrap();
        let backups = tempfile::tempdir().unwrap();
        let ts = "20260907T143100.000Z";
        let snap = backups
            .path()
            .join(sanitize_group_key(&save.group_key))
            .join(ts);
        write(&snap.join("save.bin"), b"snap");
        write(&snap.join(LICHII_SIZE_FILE), b"snap-size");

        restore_from_snapshot_in(backups.path(), &save.group_key, ts, &rt, false).unwrap();

        assert!(!dir.join("stale").exists());
        assert_eq!(std::fs::read(dir.join("save.bin")).unwrap(), b"snap");
        assert_eq!(
            std::fs::read(dir.join(LICHII_SIZE_FILE)).unwrap(),
            b"snap-size"
        );
    }

    #[test]
    fn lichii_load_maps_first_profile_saves_through_cache_and_overrides() {
        let data = lichii_data_dir();
        let legacy = lichii_save_dir(
            data.path(),
            &format!("0000000000000000/{LICHII_LEGACY}/{SMO}"),
        );
        write(&legacy.join("save.bin"), b"smo");
        write(&legacy.join(LICHII_SIZE_FILE), b"size");
        write(
            &lichii_save_dir(data.path(), &format!("device/{ZELDA}/0/progress.sav")),
            b"zelda",
        );
        write(
            &lichii_save_dir(
                data.path(),
                "0000000000000000/0000000000000000AAAAAAAAAAAAAAAA/0100000000099000/x.bin",
            ),
            b"other-profile",
        );
        write(
            &lichii_save_dir(
                data.path(),
                &format!("0000000000000000/{LICHII_LEGACY}/0100000000099000/u.bin"),
            ),
            b"unmapped",
        );
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = cache_dir.path().join("switch.json");
        std::fs::write(
            &cache,
            format!(r#"{{"{SMO}":"Super Mario Odyssey","{ZELDA}":"Old Name"}}"#),
        )
        .unwrap();
        let mut target = lichii_target(data.path());
        target
            .titles
            .insert(ZELDA.to_ascii_lowercase(), "Zelda BOTW".into());

        let titles = lichii_titles(&target, &read_title_cache(&cache));
        let saves = load_lichii_saves(&target, &titles).unwrap();
        let keys: Vec<&str> = saves.iter().map(|s| s.group_key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["switch/supermarioodyssey/main", "switch/zeldabotw/device"]
        );
        assert_eq!(
            saves[0].files,
            vec![("save.bin".to_string(), b"smo".to_vec())]
        );
        assert!(saves.iter().all(|s| !s.mtime.is_empty()));
    }

    #[test]
    fn lichii_load_skips_titles_sharing_a_group_key() {
        let data = lichii_data_dir();
        let titles = BTreeMap::from([
            (SMO.to_string(), "Super Mario Odyssey".to_string()),
            (ZELDA.to_string(), "ゼルダの伝説".to_string()),
            ("0100000000099000".to_string(), "ポケモン".to_string()),
        ]);
        for tid in titles.keys() {
            write(
                &lichii_save_dir(
                    data.path(),
                    &format!("0000000000000000/{LICHII_LEGACY}/{tid}/save.bin"),
                ),
                tid.as_bytes(),
            );
        }

        let saves = load_lichii_saves(&lichii_target(data.path()), &titles).unwrap();

        let keys: Vec<&str> = saves.iter().map(|s| s.group_key.as_str()).collect();
        assert_eq!(keys, vec!["switch/supermarioodyssey/main"]);
    }

    #[test]
    fn lichii_profile_none_is_the_first_used_slot() {
        let data = lichii_data_dir();
        let p = lichii_profile(data.path(), None).unwrap();
        assert_eq!(p.username, "kevin");
        assert_eq!(p.uuid, LICHII_UUID);
    }

    #[test]
    fn lichii_profile_some_picks_that_profile() {
        let data = lichii_data_dir();
        let id = LichiiProfile {
            uuid: [0x42; 16],
            username: String::new(),
        }
        .raw_id();
        let p = lichii_profile(data.path(), Some(&id)).unwrap();
        assert_eq!(p.username, "guest");
        let upper = id.to_ascii_uppercase();
        assert_eq!(
            lichii_profile(data.path(), Some(&upper)).unwrap().username,
            "guest"
        );
    }

    #[test]
    fn lichii_profile_missing_id_is_an_error() {
        let data = lichii_data_dir();
        let err = lichii_profile(data.path(), Some("deadbeef"))
            .unwrap_err()
            .to_string();
        assert_eq!(err, "[saves] lichii: profile deadbeef not in profiles.dat");
    }

    #[test]
    fn lichii_profiles_lists_every_used_slot() {
        let data = lichii_data_dir();
        let names: Vec<String> = read_lichii_profiles(data.path())
            .unwrap()
            .into_iter()
            .map(|p| p.username)
            .collect();
        assert_eq!(names, vec!["kevin", "guest"]);
    }

    #[test]
    fn lichii_target_with_a_profile_reads_that_profiles_saves() {
        let data = lichii_data_dir();
        let guest = LichiiProfile {
            uuid: [0x42; 16],
            username: "guest".into(),
        };
        write(
            &lichii_save_dir(
                data.path(),
                &format!("0000000000000000/{}/{SMO}/save.bin", guest.legacy_dir()),
            ),
            b"guest",
        );
        let mut titles = BTreeMap::new();
        titles.insert(SMO.to_string(), "Super Mario Odyssey".to_string());
        let first = load_lichii_saves(&lichii_target(data.path()), &titles).unwrap();
        assert!(first.is_empty(), "the first profile has no save");
        let target = SyncTarget {
            profile: Some(guest.raw_id()),
            ..lichii_target(data.path())
        };
        let saves = load_lichii_saves(&target, &titles).unwrap();
        assert_eq!(saves.len(), 1);
    }

    #[test]
    fn lichii_without_profiles_dat_errors() {
        let data = tempfile::tempdir().unwrap();
        let err = load_lichii_saves(&lichii_target(data.path()), &Default::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("[saves] lichii: no profiles.dat at"), "{err}");
        assert!(err.contains("launch Lichii once"), "{err}");
    }

    #[test]
    fn lichii_restore_clears_stale_files_and_keeps_size_file() {
        let data = lichii_data_dir();
        let dir = smo_legacy_dir_with_stale_file(data.path());
        let target = lichii_target(data.path());
        let save = smo_main_save();

        let rt = restore_target_for(&target, &save).unwrap();
        assert_eq!(rt.dir, dir);
        let backups = tempfile::tempdir().unwrap();
        let snap = safety_snapshot(&rt, &save.group_key, true, backups.path())
            .unwrap()
            .unwrap();
        assert_eq!(std::fs::read(snap.join("stale/old.bin")).unwrap(), b"stale");
        let files = vec![("save.bin".to_string(), b"new".to_vec())];
        write_save_files(&files, &save, &rt, LICHII_ADAPTER, "switch").unwrap();

        assert!(!dir.join("stale").exists());
        assert_eq!(std::fs::read(dir.join(LICHII_SIZE_FILE)).unwrap(), b"size");
        assert_eq!(std::fs::read(dir.join("save.bin")).unwrap(), b"new");
    }

    #[test]
    fn lichii_restore_without_title_id_errors() {
        let data = lichii_data_dir();
        let mut save = make_test_save();
        save.id.game.title_id = None;
        assert!(restore_target_for(&lichii_target(data.path()), &save).is_err());
    }

    #[test]
    fn lichii_restore_with_a_path_title_id_errors() {
        let data = lichii_data_dir();
        let mut save = smo_main_save();
        save.id.game.title_id = Some("../../../../etc".into());
        let err = restore_target_for(&lichii_target(data.path()), &save).unwrap_err();
        assert!(err.to_string().contains("invalid title id"), "{err}");
    }

    #[test]
    fn restore_refuses_a_file_escaping_the_save_dir_before_clearing_it() {
        let data = lichii_data_dir();
        let dir = smo_legacy_dir_with_stale_file(data.path());
        let save = smo_main_save();
        let rt = restore_target_for(&lichii_target(data.path()), &save).unwrap();
        let outside = data.path().join("outside.bin");
        for rel in ["../../../../../../outside.bin", outside.to_str().unwrap()] {
            let files = vec![
                ("save.bin".to_string(), b"new".to_vec()),
                (rel.to_string(), b"evil".to_vec()),
            ];
            let err = write_save_files(&files, &save, &rt, LICHII_ADAPTER, "switch").unwrap_err();
            assert!(err.to_string().contains("escapes its save dir"), "{err}");
        }
        assert!(!outside.exists());
        assert_eq!(std::fs::read(dir.join("stale/old.bin")).unwrap(), b"stale");
        assert!(!dir.join("save.bin").exists());
    }

    #[cfg(unix)]
    #[test]
    fn lichii_clear_removes_a_symlink_without_following_it() {
        let data = lichii_data_dir();
        let dir = smo_legacy_dir_with_stale_file(data.path());
        let elsewhere = tempfile::tempdir().unwrap();
        write(&elsewhere.path().join("keep.bin"), b"keep");
        std::os::unix::fs::symlink(elsewhere.path(), dir.join("link")).unwrap();

        clear_lichii_save_dir(&dir, "switch/supermarioodyssey/main").unwrap();

        assert_eq!(
            std::fs::read(elsewhere.path().join("keep.bin")).unwrap(),
            b"keep"
        );
        assert!(std::fs::symlink_metadata(dir.join("link")).is_err());
        assert!(!dir.join("stale").exists());
        assert_eq!(std::fs::read(dir.join(LICHII_SIZE_FILE)).unwrap(), b"size");
    }
}
